//! Small Win32 helpers: UTF-16 conversion, module path and install root.

use std::path::{Path, PathBuf};
use windows::core::PCWSTR;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::System::LibraryLoader::{
    GetModuleFileNameW, GetModuleHandleExW, GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS,
    GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
};

pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

/// NUL-terminated wide string.
pub fn to_wide_z(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn wide(s: &str) -> Vec<u16> {
    to_wide_z(s)
}

pub fn pcwstr(s: &[u16]) -> PCWSTR {
    PCWSTR(s.as_ptr())
}

/// HMODULE of this DLL (used as the window-class instance).
pub fn module_handle() -> Option<HMODULE> {
    let addr = dll_path as *const () as *const u16;
    let mut module = HMODULE::default();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(addr),
            &mut module,
        )
        .ok()?;
    }
    Some(module)
}

pub fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|c| *c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..end])
}

/// Absolute path of this DLL.
pub fn dll_path() -> Option<PathBuf> {
    let addr = dll_path as *const () as *const u16;
    let mut module = HMODULE::default();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            PCWSTR(addr),
            &mut module,
        )
        .ok()?;
    }
    let mut buf = vec![0u16; 2048];
    let n = unsafe { GetModuleFileNameW(Some(module), &mut buf) } as usize;
    if n == 0 {
        return None;
    }
    buf.truncate(n);
    Some(PathBuf::from(from_wide(&buf)))
}

/// Install root: `MOSA_ROOT` if set, otherwise the DLL's own directory
/// (`%LOCALAPPDATA%\MosaIME\mosa_ime.dll` lives next to `runtime\` and
/// `engine\`).  Development copies the DLL to `dist\` and sets `MOSA_ROOT`.
pub fn install_root() -> PathBuf {
    if let Some(v) = std::env::var_os("MOSA_ROOT") {
        if !v.is_empty() {
            return PathBuf::from(v);
        }
    }
    let Some(dll) = dll_path() else {
        return std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    };
    dll.parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."))
}
