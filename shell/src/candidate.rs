//! Owned candidate window: layered-free plain GDI popup, 9 rows, `1.`-`9.`
//! prefixes, current row highlighted, follow caret, clamped to the monitor work
//! area, never takes focus, click commits.

use std::sync::Arc;
use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CreateFontW, CreateSolidBrush, DeleteObject, EndPaint, FillRect, FrameRect,
    GetDC, GetMonitorInfoW, GetStockObject, GetTextExtentPoint32W, HFONT, HGDIOBJ, InvalidateRect,
    MonitorFromRect, ReleaseDC, SelectObject, SetBkMode, SetTextColor, TextOutW, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_GUI_FONT, FF_DONTCARE, FW_NORMAL, MONITORINFO,
    MONITOR_DEFAULTTONEAREST, OUT_DEFAULT_PRECIS, TRANSPARENT,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, GetWindowLongPtrW, LoadCursorW,
    RegisterClassW, SetWindowLongPtrW, SetWindowPos, ShowWindow, CREATESTRUCTW, CS_HREDRAW,
    CS_VREDRAW, GWLP_USERDATA, HWND_TOPMOST, IDC_ARROW, MA_NOACTIVATE, SWP_NOACTIVATE, SW_HIDE,
    SW_SHOWNOACTIVATE, WM_ERASEBKGND, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_NCCREATE, WM_NCDESTROY,
    WM_PAINT, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::session::{Shared, ViewState, PAGE_SIZE};
use crate::util::{module_handle, pcwstr, wide};

const CLASS_NAME: &str = "MosaImeCandidateWindow";
const WM_MOSA_REFRESH: u32 = WM_APP + 1;
const ROW_H: i32 = 24;
const PAD_TOP: i32 = 3;

struct WinCtx {
    shared: Arc<Shared>,
    font: HFONT,
}

pub struct CandidateWindow {
    pub hwnd: HWND,
}

impl CandidateWindow {
    /// Create the (hidden) popup on the calling thread.
    pub fn create(shared: Arc<Shared>) -> Option<Self> {
        register_class();
        let ctx = Box::new(WinCtx {
            shared,
            font: HFONT::default(),
        });
        let ctx_raw = Box::into_raw(ctx);
        let hinstance = HINSTANCE(module_handle().unwrap_or_default().0);
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
                pcwstr(&wide(CLASS_NAME)),
                pcwstr(&wide("")),
                WS_POPUP,
                0,
                0,
                200,
                200,
                None,
                None,
                Some(hinstance),
                Some(ctx_raw as *const core::ffi::c_void),
            )
        };
        match hwnd {
            Ok(hwnd) => {
                // Font is created lazily at paint time; store null for now.
                Some(Self { hwnd })
            }
            Err(e) => {
                crate::dlog!("candidate: CreateWindowExW failed: {e}");
                unsafe {
                    drop(Box::from_raw(ctx_raw));
                }
                None
            }
        }
    }

    /// Refresh content from shared state and repaint.
    pub fn refresh(&self, shared: &Shared) {
        let view = shared.lock_view();
        let rows = view.candidates.len().min(PAGE_SIZE) as i32;
        drop(view);
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, true);
            if rows == 0 {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
        }
    }

    /// Show/position below `anchor` (screen coords), clamped to the work area.
    pub fn show_at(&self, shared: &Shared, anchor: RECT) {
        let view = shared.lock_view();
        if view.candidates.is_empty() {
            drop(view);
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
            return;
        }
        let (w, h) = measure(&self.hwnd, &view);
        let page_items = {
            let start = view.page * PAGE_SIZE;
            view.candidates.len().saturating_sub(start).min(PAGE_SIZE)
        };
        let h = if page_items == 0 { h } else { page_items as i32 * ROW_H + 6 };
        drop(view);

        let monitor = unsafe { MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST) };
        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if unsafe { GetMonitorInfoW(monitor, &mut mi) }.as_bool() {
            mi.rcWork
        } else {
            RECT {
                left: 0,
                top: 0,
                right: 1920,
                bottom: 1080,
            }
        };

        let mut x = anchor.left;
        let mut y = anchor.bottom + 2;
        if y + h > work.bottom {
            y = anchor.top - h - 2;
        }
        if x + w > work.right {
            x = work.right - w;
        }
        if x < work.left {
            x = work.left;
        }
        if y < work.top {
            y = work.top;
        }
        if y + h > work.bottom {
            y = (work.bottom - h).max(work.top);
        }

        unsafe {
            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn hide(&self) {
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }

    pub fn destroy(&self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }

    pub fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

fn measure(hwnd: &HWND, view: &ViewState) -> (i32, i32) {
    let rows = view
        .candidates
        .len()
        .saturating_sub(view.page * PAGE_SIZE)
        .min(PAGE_SIZE) as i32;
    let h = rows.max(1) * ROW_H + 6;
    let mut maxw = 70;
    unsafe {
        let screen = GetDC(Some(*hwnd));
        if !screen.is_invalid() {
            let font = create_font();
            let old = SelectObject(screen, HGDIOBJ(font.0));
            let start = view.page * PAGE_SIZE;
            for cand in view.candidates.iter().skip(start).take(PAGE_SIZE) {
                let text = format!("9. {}", cand.word);
                let mut size = Default::default();
                if GetTextExtentPoint32W(screen, &wide(&text), &mut size).as_bool() {
                    maxw = maxw.max(size.cx + 28);
                }
            }
            SelectObject(screen, old);
            let _ = DeleteObject(HGDIOBJ(font.0));
            ReleaseDC(Some(*hwnd), screen);
        }
    }
    (maxw.min(600), h)
}

fn create_font() -> HFONT {
    let face = wide("Microsoft YaHei UI");
    unsafe {
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            FF_DONTCARE.0 as u32,
            pcwstr(&face),
        );
        if font.is_invalid() {
            HFONT(GetStockObject(DEFAULT_GUI_FONT).0)
        } else {
            font
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCREATE => {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, cs.lpCreateParams as isize);
            }
            LRESULT(1)
        }
        WM_NCDESTROY => {
            let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WinCtx;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            }
            if !ptr.is_null() {
                let ctx = unsafe { Box::from_raw(ptr) };
                unsafe {
                    if !ctx.font.is_invalid() {
                        let _ = DeleteObject(HGDIOBJ(ctx.font.0));
                    }
                }
                drop(ctx);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => LRESULT(1),
        WM_MOSA_REFRESH => {
            unsafe {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_PAINT => {
            unsafe { paint(hwnd) };
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            unsafe { on_click(hwnd, lparam) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

unsafe fn ctx_of(hwnd: HWND) -> Option<*const WinCtx> {
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WinCtx;
    if ptr.is_null() {
        None
    } else {
        Some(ptr)
    }
}

unsafe fn paint(hwnd: HWND) {
    let Some(ctx_ptr) = (unsafe { ctx_of(hwnd) }) else {
        return;
    };
    let ctx = unsafe { &*ctx_ptr };
    let shared = &ctx.shared;
    let view = shared.lock_view();

    let mut ps = Default::default();
    let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
    if hdc.is_invalid() {
        return;
    }
    let mut rc = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut rc) };

    let bg = unsafe { CreateSolidBrush(COLORREF(0x00FF_FFFF)) };
    unsafe {
        FillRect(hdc, &rc, bg);
        let _ = DeleteObject(HGDIOBJ(bg.0));
        SetBkMode(hdc, TRANSPARENT);
    }

    let font = if ctx.font.is_invalid() {
        create_font()
    } else {
        ctx.font
    };
    let old_font = unsafe { SelectObject(hdc, HGDIOBJ(font.0)) };

    let start = view.page * PAGE_SIZE;
    for (row, cand) in view.candidates.iter().skip(start).take(PAGE_SIZE).enumerate() {
        let top = PAD_TOP + row as i32 * ROW_H;
        let row_rc = RECT {
            left: 2,
            top,
            right: rc.right - 2,
            bottom: top + ROW_H,
        };
        let selected = start + row == view.selected;
        if selected {
            let hl = unsafe { CreateSolidBrush(COLORREF(0x00D7_7800)) };
            unsafe {
                FillRect(hdc, &row_rc, hl);
                let _ = DeleteObject(HGDIOBJ(hl.0));
                SetTextColor(hdc, COLORREF(0x00FF_FFFF));
            }
        } else {
            unsafe {
                SetTextColor(hdc, COLORREF(0x0020_2020));
            }
        }
        let idx = format!("{}.", row + 1);
        let mut size = Default::default();
        let idx_w = unsafe {
            let _ = GetTextExtentPoint32W(hdc, &wide(&idx), &mut size);
            size.cx
        };
        unsafe {
            let _ = TextOutW(hdc, 8, top + 4, &wide(&idx));
            let _ = TextOutW(hdc, 10 + idx_w.max(14), top + 4, &wide(&cand.word));
        }
    }

    // 1px border
    let border = unsafe { CreateSolidBrush(COLORREF(0x00C8_C8C8)) };
    unsafe {
        FrameRect(hdc, &rc, border);
        let _ = DeleteObject(HGDIOBJ(border.0));
        SelectObject(hdc, old_font);
    }
    let _ = unsafe { EndPaint(hwnd, &ps) };
}

unsafe fn on_click(hwnd: HWND, lparam: LPARAM) {
    let Some(ctx_ptr) = (unsafe { ctx_of(hwnd) }) else {
        return;
    };
    let ctx = unsafe { &*ctx_ptr };
    let x = (lparam.0 & 0xFFFF) as i16 as i32;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
    let row = (y - PAD_TOP) / ROW_H;
    if row < 0 || row as usize >= PAGE_SIZE || x < 0 {
        return;
    }
    let word = {
        let view = ctx.shared.lock_view();
        let idx = view.page * PAGE_SIZE + row as usize;
        view.candidates.get(idx).map(|c| c.word.clone())
    };
    if let Some(word) = word {
        crate::dlog!("candidate: click row={row} word={word}");
        crate::edit::commit_word(&ctx.shared, &word);
    }
}

fn register_class() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(wndproc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: HINSTANCE(module_handle().unwrap_or_default().0),
            hIcon: Default::default(),
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
            hbrBackground: Default::default(),
            lpszMenuName: PCWSTR::null(),
            lpszClassName: pcwstr(&wide(CLASS_NAME)),
        };
        let _ = &mut wc;
        let atom = unsafe { RegisterClassW(&wc) };
        if atom == 0 {
            crate::dlog!("candidate: RegisterClassW failed");
        }
    });
}
