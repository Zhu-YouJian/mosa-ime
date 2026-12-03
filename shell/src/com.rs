//! TSF text service object, sinks and key handling (SPEC §6) plus the test hooks.

use std::cell::RefCell;
use std::sync::Arc;
use windows::core::{implement, Error, Interface, Ref, Result, BOOL};
use windows::Win32::Foundation::{E_FAIL, FALSE, LPARAM, S_OK, WPARAM};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState;
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext,
    ITfInputProcessorProfiles, ITfKeyEventSink, ITfKeyEventSink_Impl, ITfKeystrokeMgr, ITfSource,
    ITfTextInputProcessor, ITfTextInputProcessor_Impl, ITfThreadMgr, ITfThreadMgrEventSink,
    ITfThreadMgrEventSink_Impl, CLSID_TF_InputProcessorProfiles, CLSID_TF_ThreadMgr,
};
use windows::core::HRESULT;

use crate::candidate::CandidateWindow;
use crate::edit::{self, EditOp};
use crate::engine::Engine;
use crate::session::{Candidate, KeyState, Shared, PAGE_SIZE};
use crate::{dlog, CLSID_MOSA_IME, GUID_PROFILE, LANG_ZH_CN};

// ---------------------------------------------------------------------------
// Text service object
// ---------------------------------------------------------------------------

#[implement(
    ITfTextInputProcessor,
    ITfThreadMgrEventSink,
    ITfKeyEventSink,
    ITfCompositionSink,
    Agile = false
)]
pub struct MosaIme {
    shared: Arc<Shared>,
}

impl MosaIme {
    pub fn create(shared: Arc<Shared>) -> IUnknownHolder {
        crate::track_add();
        let holder = IUnknownHolder::new(MosaIme {
            shared: Arc::clone(&shared),
        });
        // Remember our own identity so Activate can advise the *same* COM object
        // as the TSF sinks (TSF expects sink identity == TIP identity).
        shared
            .self_pointer
            .0
            .store(holder.unknown().as_raw() as usize, std::sync::atomic::Ordering::SeqCst);
        holder
    }
}

pub struct IUnknownHolder {
    inner: windows::core::IUnknown,
}

impl IUnknownHolder {
    fn new(service: MosaIme) -> Self {
        let inner: windows::core::IUnknown = windows::core::ComObject::new(service).into_interface();
        Self { inner }
    }

    pub fn unknown(&self) -> &windows::core::IUnknown {
        &self.inner
    }
}

impl Drop for MosaIme {
    fn drop(&mut self) {
        crate::track_remove();
    }
}
impl ITfTextInputProcessor_Impl for MosaIme_Impl {
    fn Activate(&self, ptim: Ref<'_, ITfThreadMgr>, tid: u32) -> Result<()> {
        dlog!("Activate tid={tid}");
        let tm = ptim.ok()?.clone();
        match activate(&self.shared, &tm, tid) {
            Ok(()) => Ok(()),
            Err(e) => {
                dlog!("Activate failed hr=0x{:08X} {e:?}", e.code().0 as u32);
                Err(e)
            }
        }
    }

    fn Deactivate(&self) -> Result<()> {
        dlog!("Deactivate");
        deactivate(&self.shared);
        Ok(())
    }
}


fn self_unknown(shared: &Shared) -> Result<windows::core::IUnknown> {
    use std::sync::atomic::Ordering;
    let raw = shared.self_pointer.0.load(Ordering::SeqCst) as *mut core::ffi::c_void;
    if raw.is_null() {
        return Err(Error::from_hresult(E_FAIL));
    }
    let borrowed = unsafe { <windows::core::IUnknown as Interface>::from_raw_borrowed(&raw) };
    match borrowed {
        Some(unknown) => Ok(unknown.clone()),
        None => Err(Error::from_hresult(E_FAIL)),
    }
}

/// Composition sink for `ITfContextComposition::StartComposition`: the TIP
/// object itself, recovered from the identity recorded at creation time.
pub fn composition_sink(shared: &Shared) -> Result<ITfCompositionSink> {
    self_unknown(shared)?.cast()
}

fn activate(shared: &Arc<Shared>, thread_mgr: &ITfThreadMgr, tid: u32) -> Result<()> {
    // All sinks are advised with the TIP object itself (same COM identity).
    let identity = self_unknown(shared)?;
    let source: ITfSource = thread_mgr.cast()?;
    let mgr_sink: ITfThreadMgrEventSink = identity.cast()?;
    let cookie = unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &mgr_sink)? };
    let keystroke_mgr: ITfKeystrokeMgr = thread_mgr.cast()?;
    let key_sink: ITfKeyEventSink = identity.cast()?;
    let mut key_advised = false;
    match unsafe { keystroke_mgr.AdviseKeyEventSink(tid, &key_sink, true) } {
        Ok(()) => key_advised = true,
        Err(e) => dlog!("AdviseKeyEventSink failed {e:?}"),
    }
    let window = CandidateWindow::create(Arc::clone(shared));
    {
        let mut ui = shared.lock_ui();
        ui.thread_mgr = Some(thread_mgr.clone());
        ui.client_id = tid;
        ui.source = Some(source);
        ui.sink_cookie = cookie;
        ui.key_advised = key_advised;
        ui.window = window;
    }
    shared.engine.start_connect();
    dlog!("Activate ok (key sink advised={key_advised})");
    Ok(())
}
fn deactivate(shared: &Arc<Shared>) {
    let (source, cookie, thread_mgr, tid, key_advised, window) = {
        let mut ui = shared.lock_ui();
        (
            ui.source.take(),
            ui.sink_cookie,
            ui.thread_mgr.take(),
            ui.client_id,
            ui.key_advised,
            ui.window.take(),
        )
    };
    if let Some(source) = source {
        let _ = unsafe { source.UnadviseSink(cookie) };
    }
    if key_advised {
        if let Some(tm) = &thread_mgr {
            if let Ok(ksm) = tm.cast::<ITfKeystrokeMgr>() {
                let _ = unsafe { ksm.UnadviseKeyEventSink(tid) };
            }
        }
    }
    edit::cancel_immediate(shared);
    if let Some(window) = window {
        window.hide();
        window.destroy();
    }
    {
        let mut ui = shared.lock_ui();
        ui.source = None;
        ui.thread_mgr = None;
        ui.context = None;
        ui.key_advised = false;
        ui.client_id = 0;
    }
}

// Mirror implementations on the service object so QI succeeds for all four TSF
// interfaces (the advised sinks are the `Sinks` object above).
impl ITfThreadMgrEventSink_Impl for MosaIme_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Ref<'_, windows::Win32::UI::TextServices::ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }
    fn OnUninitDocumentMgr(&self, _pdim: Ref<'_, windows::Win32::UI::TextServices::ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }
    fn OnSetFocus(
        &self,
        pdimfocus: Ref<'_, windows::Win32::UI::TextServices::ITfDocumentMgr>,
        _pdimprevfocus: Ref<'_, windows::Win32::UI::TextServices::ITfDocumentMgr>,
    ) -> Result<()> {
        if pdimfocus.is_null() {
            focus_lost(&self.shared);
        }
        Ok(())
    }
    fn OnPushContext(&self, _pic: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }
    fn OnPopContext(&self, _pic: Ref<'_, ITfContext>) -> Result<()> {
        Ok(())
    }
}

impl ITfKeyEventSink_Impl for MosaIme_Impl {
    fn OnSetFocus(&self, fforeground: BOOL) -> Result<()> {
        if !fforeground.as_bool() {
            focus_lost(&self.shared);
        }
        Ok(())
    }
    fn OnTestKeyDown(&self, pic: Ref<'_, ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(BOOL(test_key(&self.shared, pic.cloned(), wparam.0 as u32) as i32))
    }
    fn OnTestKeyUp(&self, _pic: Ref<'_, ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(FALSE)
    }
    fn OnKeyDown(&self, pic: Ref<'_, ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(BOOL(key_down(&self.shared, pic.cloned(), wparam.0 as u32) as i32))
    }
    fn OnKeyUp(&self, _pic: Ref<'_, ITfContext>, _wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        Ok(FALSE)
    }
    fn OnPreservedKey(&self, _pic: Ref<'_, ITfContext>, _rguid: *const windows::core::GUID) -> Result<BOOL> {
        Ok(FALSE)
    }
}

impl ITfCompositionSink_Impl for MosaIme_Impl {
    fn OnCompositionTerminated(&self, _ecwrite: u32, _pcomposition: Ref<'_, ITfComposition>) -> Result<()> {
        composition_terminated(&self.shared);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Key handling
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum KeyAction {
    Letter(char),
    Backspace,
    Space,
    Enter,
    Esc,
    Up,
    Down,
    PageUp,
    PageDown,
    Digit(usize),
}

fn classify(vk: u32) -> Option<KeyAction> {
    Some(match vk {
        0x41..=0x5A => KeyAction::Letter((b'a' + (vk - 0x41) as u8) as char),
        0xDE => KeyAction::Letter('\''), // VK_OEM_7 (US layout)
        0x08 => KeyAction::Backspace,
        0x20 => KeyAction::Space,
        0x0D => KeyAction::Enter,
        0x1B => KeyAction::Esc,
        0x26 => KeyAction::Up,
        0x28 => KeyAction::Down,
        0x21 => KeyAction::PageUp,
        0x22 => KeyAction::PageDown,
        0x31..=0x39 => KeyAction::Digit((vk - 0x30) as usize),
        _ => return None,
    })
}

/// Ctrl/Alt must reach the host application untouched.
fn modifiers_block() -> bool {
    unsafe { GetKeyState(0x11) < 0 || GetKeyState(0x12) < 0 }
}

fn test_key(shared: &Arc<Shared>, _context: Option<ITfContext>, vk: u32) -> bool {
    if modifiers_block() {
        return false;
    }
    match classify(vk) {
        Some(KeyAction::Letter(_)) => true,
        Some(_) => shared.lock_ui().keys.active,
        None => false,
    }
}

#[allow(unused_assignments)]
fn key_down(shared: &Arc<Shared>, context: Option<ITfContext>, vk: u32) -> bool {
    if modifiers_block() {
        return false;
    }
    let Some(action) = classify(vk) else {
        return false;
    };
    let mut ui = shared.lock_ui();
    if ui.context.is_none() && context.is_none() {
        return false;
    }
    if let Some(ctx) = context {
        ui.context = Some(ctx);
    }
    let active = ui.keys.active;
    if !active && !matches!(action, KeyAction::Letter(_)) {
        return false;
    }
    dlog!(
        "OnKeyDown vk=0x{vk:02X} active={active} raw={:?}",
        ui.keys.raw
    );

    let mut op: Option<EditOp> = None;
    match action {
        KeyAction::Letter(ch) => {
            if !active {
                ui.keys.reset();
                ui.keys.active = true;
            }
            ui.keys.raw.push(ch);
            refresh(&shared.engine, &mut ui.keys);
            let text = ui.keys.display();
            op = Some(if active {
                EditOp::SetText { text }
            } else {
                EditOp::Start { text }
            });
        }
        KeyAction::Backspace => {
            ui.keys.raw.pop();
            if ui.keys.raw.is_empty() {
                op = Some(EditOp::Cancel);
            } else {
                refresh(&shared.engine, &mut ui.keys);
                op = Some(EditOp::SetText {
                    text: ui.keys.display(),
                });
            }
        }
        KeyAction::Space => {
            let text = commit_text(&ui.keys);
            op = Some(EditOp::Commit { text });
        }
        KeyAction::Enter => {
            let text = match ui.keys.candidates.first() {
                Some(c) => c.word.clone(),
                None => ui.keys.display(),
            };
            op = Some(EditOp::Commit { text });
        }
        KeyAction::Digit(n) => {
            let index = ui.keys.page_start() + n - 1;
            let text = match ui.keys.candidates.get(index) {
                Some(c) => c.word.clone(),
                None => ui.keys.display(),
            };
            ui.keys.selected = index;
            op = Some(EditOp::Commit { text });
        }
        KeyAction::Esc => op = Some(EditOp::Cancel),
        KeyAction::Up => {
            if !ui.keys.candidates.is_empty() {
                ui.keys.selected = ui.keys.selected.saturating_sub(1);
                ui.keys.page = ui.keys.selected / PAGE_SIZE;
            }
            op = Some(EditOp::SetText {
                text: ui.keys.display(),
            });
        }
        KeyAction::Down => {
            if !ui.keys.candidates.is_empty() {
                ui.keys.selected =
                    (ui.keys.selected + 1).min(ui.keys.candidates.len() - 1);
                ui.keys.page = ui.keys.selected / PAGE_SIZE;
            }
            op = Some(EditOp::SetText {
                text: ui.keys.display(),
            });
        }
        KeyAction::PageUp => {
            if ui.keys.page > 0 {
                ui.keys.page -= 1;
                ui.keys.selected = ui.keys.page * PAGE_SIZE;
            }
            op = Some(EditOp::SetText {
                text: ui.keys.display(),
            });
        }
        KeyAction::PageDown => {
            let pages = ui.keys.candidates.len().div_ceil(PAGE_SIZE);
            if ui.keys.page + 1 < pages {
                ui.keys.page += 1;
                ui.keys.selected = ui.keys.page * PAGE_SIZE;
            }
            op = Some(EditOp::SetText {
                text: ui.keys.display(),
            });
        }
    }
    drop(ui);

    if let Some(op) = op {
        match edit::apply(shared, op, true) {
            Ok(()) => {}
            Err(e) => {
                dlog!("edit apply failed hr=0x{:08X} {e:?}", e.code().0 as u32);
                edit::cancel_immediate(shared);
            }
        }
    }
    true
}

fn commit_text(keys: &KeyState) -> String {
    match keys.current() {
        Some(c) => c.word.clone(),
        None => keys.display(),
    }
}

fn refresh(engine: &Arc<Engine>, keys: &mut KeyState) {
    keys.candidates = if keys.raw.is_empty() {
        Vec::new()
    } else {
        engine
            .query(&keys.raw, PAGE_SIZE)
            .into_iter()
            .map(|(word, score)| Candidate { word, score })
            .collect()
    };
    keys.selected = 0;
    keys.page = 0;
    keys.normalize();
}

fn composition_terminated(shared: &Arc<Shared>) {
    dlog!("composition terminated externally");
    if let Ok(mut ui) = shared.ui.try_lock() {
        ui.comp = None;
        ui.keys.reset();
        if let Some(window) = ui.window.as_ref() {
            window.hide();
        }
    }
}

fn focus_lost(shared: &Arc<Shared>) {
    edit::cancel_immediate(shared);
}

// ---------------------------------------------------------------------------
// Test hooks (SPEC §7): activate / deactivate this profile on the current thread
// ---------------------------------------------------------------------------

thread_local! {
    static TEST_THREAD: RefCell<Option<(ITfThreadMgr, u32)>> = const { RefCell::new(None) };
}

/// Create `ITfThreadMgr` on the current thread, activate it and switch this
/// thread to the Mosa IME profile (SPEC §7 test hook).
pub fn activate_for_test() -> HRESULT {
    dlog!("MosaActivateForTest");
    // RPC_E_CHANGED_MODE is fine: COM is already initialised on this thread.
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let result: Result<()> = (|| {
        let thread_mgr: ITfThreadMgr = unsafe {
            CoCreateInstance(
                &CLSID_TF_ThreadMgr,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )?
        };
        let tid = unsafe { thread_mgr.Activate()? };
        dlog!("test: thread manager activated tid={tid}");

        let profiles: ITfInputProcessorProfiles = unsafe {
            CoCreateInstance(
                &CLSID_TF_InputProcessorProfiles,
                None::<&windows::core::IUnknown>,
                CLSCTX_INPROC_SERVER,
            )?
        };
        match unsafe { profiles.EnableLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE, true) } {
            Ok(()) => dlog!("test: EnableLanguageProfile ok"),
            Err(e) => dlog!("test: EnableLanguageProfile hr=0x{:08X}", e.code().0 as u32),
        }
        // Diagnostics: is the profile visible to TSF at all?
        match unsafe {
            profiles.GetLanguageProfileDescription(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE)
        } {
            Ok(_desc) => dlog!("test: GetLanguageProfileDescription ok"),
            Err(e) => dlog!(
                "test: GetLanguageProfileDescription hr=0x{:08X}",
                e.code().0 as u32
            ),
        }
        match unsafe { profiles.IsEnabledLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE) } {
            Ok(enabled) => dlog!("test: IsEnabledLanguageProfile={}", enabled.as_bool()),
            Err(e) => dlog!(
                "test: IsEnabledLanguageProfile hr=0x{:08X}",
                e.code().0 as u32
            ),
        }
        use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
        use windows::Win32::UI::TextServices::{
            ITfInputProcessorProfileMgr, TF_PROFILETYPE_INPUTPROCESSOR,
        };
        let mut activated = false;
        let mut last_hr = E_FAIL;
        match unsafe { profiles.ActivateLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE) } {
            Ok(()) => {
                dlog!("test: ActivateLanguageProfile ok");
                activated = true;
            }
            Err(e) => {
                last_hr = e.code();
                dlog!("test: ActivateLanguageProfile hr=0x{:08X}", e.code().0 as u32);
            }
        }
        if !activated {
            if let Ok(mgr) = profiles.cast::<ITfInputProcessorProfileMgr>() {
                for flags in [0u32, 4u32] {
                    match unsafe {
                        mgr.ActivateProfile(
                            TF_PROFILETYPE_INPUTPROCESSOR,
                            LANG_ZH_CN,
                            &CLSID_MOSA_IME,
                            &GUID_PROFILE,
                            HKL::default(),
                            flags,
                        )
                    } {
                        Ok(()) => {
                            dlog!("test: ProfileMgr::ActivateProfile(flags={flags}) ok");
                            activated = true;
                            break;
                        }
                        Err(e) => {
                            last_hr = e.code();
                            dlog!(
                                "test: ProfileMgr::ActivateProfile(flags={flags}) hr=0x{:08X}",
                                e.code().0 as u32
                            );
                        }
                    }
                }
            }
        }
        TEST_THREAD.with(|slot| *slot.borrow_mut() = Some((thread_mgr, tid)));
        if activated {
            Ok(())
        } else {
            Err(Error::from_hresult(last_hr))
        }
    })();
    match result {
        Ok(()) => {
            dlog!("MosaActivateForTest ok");
            S_OK
        }
        Err(e) => {
            dlog!("MosaActivateForTest failed hr=0x{:08X}", e.code().0 as u32);
            eprintln!("MosaActivateForTest failed: 0x{:08X}", e.code().0 as u32);
            e.code()
        }
    }
}

pub fn deactivate_for_test() -> HRESULT {
    dlog!("MosaDeactivateForTest");
    let entry = TEST_THREAD.with(|slot| slot.borrow_mut().take());
    let Some((thread_mgr, _tid)) = entry else {
        return E_FAIL;
    };
    if let Ok(profiles) = unsafe {
        CoCreateInstance::<_, ITfInputProcessorProfiles>(
            &CLSID_TF_InputProcessorProfiles,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    } {
        use windows::Win32::UI::Input::KeyboardAndMouse::HKL;
        use windows::Win32::UI::TextServices::{ITfInputProcessorProfileMgr, TF_PROFILETYPE_INPUTPROCESSOR};
        let _ = unsafe {
            profiles.EnableLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE, false)
        };
        if let Ok(mgr) = profiles.cast::<ITfInputProcessorProfileMgr>() {
            let _ = unsafe {
                mgr.DeactivateProfile(
                    TF_PROFILETYPE_INPUTPROCESSOR,
                    LANG_ZH_CN,
                    &CLSID_MOSA_IME,
                    &GUID_PROFILE,
                    HKL::default(),
                    0,
                )
            };
        }
    }
    let hr = unsafe { thread_mgr.Deactivate() };
    dlog!("MosaDeactivateForTest done");
    match hr {
        Ok(()) => S_OK,
        Err(e) => e.code(),
    }
}