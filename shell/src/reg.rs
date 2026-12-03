//! `DllRegisterServer` / `DllUnregisterServer` (SPEC §7), per-user, no admin.
//!
//! Order of operations:
//!   1. `HKCU\Software\Classes\CLSID\{CLSID}\InprocServer32` (COM, always works).
//!   2. SPEC §7 step 2: `ITfInputProcessorProfiles::Register` +
//!      `AddLanguageProfile` + `EnableLanguageProfile`; if that is refused
//!      (E_FAIL without administrator rights on this machine) fall back to
//!      `ITfInputProcessorProfileMgr::RegisterProfile`.
//!   3. Always ensure the per-user TSF profile keys exist
//!      (`HKCU\Software\Microsoft\CTF\TIP\{CLSID}\LanguageProfile\0x00000804\{PROFILE}`
//!      with `Enable=1`) — this is the layout TSF itself reads and it needs no
//!      elevation.
//!   4. `ITfCategoryMgr::RegisterCategory` (best effort, warning only).

use windows::core::{Error, HRESULT, Interface, Result};
use windows::Win32::Foundation::{E_FAIL, ERROR_SUCCESS, S_OK};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE,
    KEY_WRITE, REG_DWORD, REG_OPTION_NON_VOLATILE, REG_SZ,
};
use windows::Win32::UI::TextServices::{
    ITfCategoryMgr, ITfInputProcessorProfileMgr, ITfInputProcessorProfiles, CLSID_TF_CategoryMgr,
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD,
};

use crate::util::{install_root, pcwstr, to_wide, wide};
use crate::{dlog, CLSID_MOSA_IME, DISPLAY_NAME, GUID_PROFILE, LANG_ZH_CN};

const CTF_TIP_KEY: &str = "Software\\Microsoft\\CTF\\TIP";

fn clsid_key() -> String {
    format!("Software\\Classes\\CLSID\\{{{:?}}}\\InprocServer32", CLSID_MOSA_IME)
}

fn ctf_tip_key() -> String {
    format!("{CTF_TIP_KEY}\\{{{:?}}}", CLSID_MOSA_IME)
}

fn ctf_profile_key() -> String {
    format!(
        "{}\\LanguageProfile\\0x{:08X}\\{{{:?}}}",
        ctf_tip_key(),
        LANG_ZH_CN as u32,
        GUID_PROFILE
    )
}

fn win32_err(rc: windows::Win32::Foundation::WIN32_ERROR) -> Error {
    // HRESULT_FROM_WIN32
    Error::from_hresult(HRESULT((0x8007_0000u32 | (rc.0 & 0x0000_FFFF)) as i32))
}

fn open_key_root(root: HKEY, sub: &str) -> Result<HKEY> {
    let sub_w = wide(sub);
    let mut key = HKEY::default();
    let rc = unsafe {
        RegCreateKeyExW(
            root,
            pcwstr(&sub_w),
            None,
            windows::core::PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            None,
            &mut key,
            None,
        )
    };
    if rc != ERROR_SUCCESS {
        return Err(win32_err(rc));
    }
    Ok(key)
}

fn open_key(sub: &str) -> Result<HKEY> {
    open_key_root(HKEY_CURRENT_USER, sub)
}

fn set_value(key: HKEY, name: &str, data: &[u8], ty: windows::Win32::System::Registry::REG_VALUE_TYPE) -> Result<()> {
    let name_w = wide(name);
    let name_ptr = if name.is_empty() {
        windows::core::PCWSTR::null()
    } else {
        pcwstr(&name_w)
    };
    let rc = unsafe { RegSetValueExW(key, name_ptr, None, ty, Some(data)) };
    if rc != ERROR_SUCCESS {
        return Err(win32_err(rc));
    }
    Ok(())
}

fn set_string(key: HKEY, name: &str, value: &str) -> Result<()> {
    let value_w = wide(value);
    let bytes = unsafe {
        std::slice::from_raw_parts(value_w.as_ptr() as *const u8, value_w.len() * 2)
    };
    set_value(key, name, bytes, REG_SZ)
}

fn set_dword(key: HKEY, name: &str, value: u32) -> Result<()> {
    set_value(key, name, &value.to_le_bytes(), REG_DWORD)
}

fn with_key<T>(sub: &str, f: impl FnOnce(HKEY) -> Result<T>) -> Result<T> {
    let key = open_key(sub)?;
    let result = f(key);
    let _ = unsafe { RegCloseKey(key) };
    result
}

fn write_inproc_server(dll: &str) -> Result<()> {
    with_key(&clsid_key(), |key| {
        set_string(key, "", dll)?;
        set_string(key, "ThreadingModel", "Apartment")
    })
}

/// Machine-wide CLSID registration (needs admin).  Best effort: when the
/// installer runs elevated every user on the machine can load the TIP.
fn write_inproc_server_machine(dll: &str) -> Result<()> {
    let key = open_key_root(HKEY_LOCAL_MACHINE, &clsid_key())?;
    let result = (|| {
        set_string(key, "", dll)?;
        set_string(key, "ThreadingModel", "Apartment")
    })();
    let _ = unsafe { RegCloseKey(key) };
    result
}

// ---------------------------------------------------------------------------
// TSF profile registration
// ---------------------------------------------------------------------------

fn profiles_object() -> Result<ITfInputProcessorProfiles> {
    unsafe {
        CoCreateInstance(
            &CLSID_TF_InputProcessorProfiles,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
}

/// SPEC §7 step 2 (legacy API).  `Register` is machine-wide (HKLM) and normally
/// needs administrator rights, so its failure is only a warning; the profile
/// calls below are the per-user part.
fn register_profile_legacy() -> Result<()> {
    let profiles = profiles_object()?;
    match unsafe { profiles.Register(&CLSID_MOSA_IME) } {
        Ok(()) => dlog!("profiles.Register ok"),
        Err(e) => {
            dlog!("profiles.Register failed 0x{:08X}", e.code().0 as u32);
            eprintln!(
                "mosa_ime: warning: ITfInputProcessorProfiles::Register (machine-wide, needs admin) failed: 0x{:08X}",
                e.code().0 as u32
            );
        }
    }
    let mut desc = to_wide(DISPLAY_NAME);
    desc.push(0); // TSF may read the description as a NUL-terminated string
    let desc_len = desc.len() - 1;
    let icon = [0u16]; // empty path, but a valid NUL so TSF never reads wild memory
    match unsafe {
        profiles.AddLanguageProfile(
            &CLSID_MOSA_IME,
            LANG_ZH_CN,
            &GUID_PROFILE,
            &desc[..desc_len],
            &icon[..0],
            0,
        )
    } {
        Ok(()) => dlog!("profiles.AddLanguageProfile ok"),
        Err(e) => {
            dlog!("profiles.AddLanguageProfile failed 0x{:08X}", e.code().0 as u32);
            return Err(e);
        }
    }
    match unsafe { profiles.EnableLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE, true) } {
        Ok(()) => dlog!("profiles.EnableLanguageProfile ok"),
        Err(e) => {
            dlog!("profiles.EnableLanguageProfile failed 0x{:08X}", e.code().0 as u32);
            return Err(e);
        }
    }
    Ok(())
}

/// Per-user fallback via `ITfInputProcessorProfileMgr` (same coclass, QI'd).
fn register_profile_modern() -> Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::HKL;

    let mgr: ITfInputProcessorProfileMgr = profiles_object()?.cast()?;
    let mut desc = to_wide(DISPLAY_NAME);
    desc.push(0);
    let desc_len = desc.len() - 1;
    let icon = [0u16];
    unsafe {
        mgr.RegisterProfile(
            &CLSID_MOSA_IME,
            LANG_ZH_CN,
            &GUID_PROFILE,
            &desc[..desc_len],
            &icon[..0],
            0,
            HKL::default(),
            0,
            true,
            0,
        )?;
    }
    dlog!("ITfInputProcessorProfileMgr::RegisterProfile ok");
    Ok(())
}

/// Direct registry write of the per-user TSF profile (same layout TSF uses).
/// Needed because both profile APIs return E_FAIL for a non-elevated,
/// per-user-only COM registration on this Windows build.
fn write_ctf_profile(dll: &str) -> Result<()> {
    with_key(&ctf_profile_key(), |key| {
        set_string(key, "Description", DISPLAY_NAME)?;
        set_string(key, "IconFile", dll)?;
        set_dword(key, "IconIndex", 0)?;
        set_dword(key, "Enable", 1)?;
        Ok(())
    })?;
    with_key(&ctf_tip_key(), |key| set_string(key, "Enable", "1"))?;
    // The entry Win+Space actually reads: the per-user language input list.
    with_key(&user_profile_key(), |key| {
        set_dword(key, &user_profile_entry(), 1)
    })?;
    let category = format!("{:?}", GUID_TFCAT_TIP_KEYBOARD);
    let clsid = format!("{:?}", CLSID_MOSA_IME);
    with_key(
        &format!("{}\\Category\\Category\\{{{category}}}\\{{{clsid}}}", ctf_tip_key()),
        |_| Ok(()),
    )?;
    with_key(
        &format!("{}\\Category\\Item\\{{{clsid}}}\\{{{category}}}", ctf_tip_key()),
        |_| Ok(()),
    )?;
    dlog!("per-user CTF profile keys written");
    Ok(())
}

/// The language-list entry that makes the IME show up in Win+Space.
fn user_profile_key() -> String {
    "Control Panel\\International\\User Profile\\zh-Hans-CN".to_string()
}

/// `0804:{CLSID}{PROFILE}` — same shape as the entries Windows writes for
/// Microsoft Pinyin / Sogou.
fn user_profile_entry() -> String {
    format!("0804:{{{:?}}}{{{:?}}}", CLSID_MOSA_IME, GUID_PROFILE)
}

fn remove_user_profile_entry() {
    let sub = wide(&user_profile_key());
    let mut key = HKEY::default();
    let rc = unsafe {
        RegOpenKeyExW(HKEY_CURRENT_USER, pcwstr(&sub), None, KEY_WRITE, &mut key)
    };
    if rc == ERROR_SUCCESS {
        let name = wide(&user_profile_entry());
        let _ = unsafe { RegDeleteValueW(key, pcwstr(&name)) };
        let _ = unsafe { RegCloseKey(key) };
    }
}

fn register_category() -> Result<()> {
    let categories: ITfCategoryMgr = unsafe {
        CoCreateInstance(
            &CLSID_TF_CategoryMgr,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )?
    };
    unsafe { categories.RegisterCategory(&CLSID_MOSA_IME, &GUID_TFCAT_TIP_KEYBOARD, &CLSID_MOSA_IME)? };
    Ok(())
}

// ---------------------------------------------------------------------------
// Entry points
// ---------------------------------------------------------------------------

pub fn register() -> HRESULT {
    dlog!("DllRegisterServer start");
    let dll = match crate::util::dll_path() {
        Some(p) => p,
        None => {
            eprintln!("mosa_ime: DllRegisterServer: cannot resolve DLL path");
            return E_FAIL;
        }
    };
    let dll_str = dll.to_string_lossy().to_string();
    dlog!("DllRegisterServer dll={dll_str} root={}", install_root().display());

    // 1. COM in-proc server (HKCU, no admin).
    if let Err(e) = write_inproc_server(&dll_str) {
        crate::log::write_hresult("DllRegisterServer InprocServer32", e.code());
        eprintln!(
            "mosa_ime: DllRegisterServer failed writing HKCU CLSID InprocServer32: 0x{:08X} {e}",
            e.code().0 as u32
        );
        return e.code();
    }
    crate::log::write_hresult("DllRegisterServer InprocServer32", S_OK);

    // 1b. Machine-wide CLSID (best effort; only succeeds when elevated).
    match write_inproc_server_machine(&dll_str) {
        Ok(()) => dlog!("DllRegisterServer HKLM InprocServer32 ok"),
        Err(e) => dlog!(
            "DllRegisterServer HKLM InprocServer32 skipped 0x{:08X}",
            e.code().0 as u32
        ),
    }

    // 2. TSF profile: SPEC API first, modern API as fallback.
    match register_profile_legacy() {
        Ok(()) => dlog!("profile registration via ITfInputProcessorProfiles ok"),
        Err(e) => {
            dlog!("legacy profile registration failed 0x{:08X}", e.code().0 as u32);
            match register_profile_modern() {
                Ok(()) => dlog!("profile registration via ITfInputProcessorProfileMgr ok"),
                Err(e2) => {
                    dlog!(
                        "modern profile registration failed 0x{:08X} (continuing with registry fallback)",
                        e2.code().0 as u32
                    );
                    eprintln!(
                        "mosa_ime: warning: TSF profile APIs failed (0x{:08X}/0x{:08X}); writing HKCU CTF keys directly",
                        e.code().0 as u32,
                        e2.code().0 as u32
                    );
                }
            }
        }
    }

    // 3. Per-user profile keys (idempotent; also covers the case where the APIs
    //    above are unavailable).  Best effort: the final write at the end wins.
    match write_ctf_profile(&dll_str) {
        Ok(()) => crate::log::write_hresult("DllRegisterServer CTF profile", S_OK),
        Err(e) => {
            crate::log::write_hresult("DllRegisterServer CTF profile", e.code());
            eprintln!(
                "mosa_ime: warning: failed writing HKCU CTF profile keys: 0x{:08X} {e}",
                e.code().0 as u32
            );
        }
    }

    // 4. Category (best effort; profile registration is what matters).
    match register_category() {
        Ok(()) => dlog!("DllRegisterServer RegisterCategory ok"),
        Err(e) => {
            dlog!(
                "DllRegisterServer RegisterCategory failed 0x{:08X} (ignored)",
                e.code().0 as u32
            );
            eprintln!(
                "mosa_ime: warning: ITfCategoryMgr::RegisterCategory failed: 0x{:08X} {e}",
                e.code().0 as u32
            );
        }
    }

    if profiles_object().is_ok() {
        // Enabling is best effort: the Enable value above already does it.
        if let Ok(profiles) = profiles_object() {
            let _ = unsafe {
                profiles.EnableLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE, true)
            };
        }
    }

    // 5. Final per-user keys.  A failed EnableLanguageProfile/RegisterCategory
    //    call above can leave Enable=0, which hides the IME from Win+Space, so
    //    the direct write has to be the last thing that touches these keys.
    match write_ctf_profile(&dll_str) {
        Ok(()) => dlog!("final per-user CTF keys ok (Enable=1)"),
        Err(e) => dlog!("final per-user CTF keys failed 0x{:08X}", e.code().0 as u32),
    }

    dlog!("DllRegisterServer ok");
    S_OK
}

pub fn unregister() -> HRESULT {
    dlog!("DllUnregisterServer start");
    let mut first_error: Option<HRESULT> = None;

    if let Ok(profiles) = profiles_object() {
        let _ = unsafe { profiles.EnableLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE, false) };
        let _ = unsafe { profiles.RemoveLanguageProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE) };
        let _ = unsafe { profiles.Unregister(&CLSID_MOSA_IME) };
        if let Ok(mgr) = profiles.cast::<ITfInputProcessorProfileMgr>() {
            let _ = unsafe { mgr.UnregisterProfile(&CLSID_MOSA_IME, LANG_ZH_CN, &GUID_PROFILE, 0) };
        }
    }
    remove_user_profile_entry();

    if let Ok(categories) = unsafe {
        CoCreateInstance::<_, ITfCategoryMgr>(
            &CLSID_TF_CategoryMgr,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    } {
        let _ = unsafe {
            categories.UnregisterCategory(&CLSID_MOSA_IME, &GUID_TFCAT_TIP_KEYBOARD, &CLSID_MOSA_IME)
        };
    }

    for sub in [
        format!("Software\\Classes\\CLSID\\{{{:?}}}", CLSID_MOSA_IME),
        ctf_tip_key(),
    ] {
        let sub_w = wide(&sub);
        let rc = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, pcwstr(&sub_w)) };
        if rc != ERROR_SUCCESS && rc.0 != 2 {
            // ERROR_FILE_NOT_FOUND (2) simply means "was not registered".
            dlog!("RegDeleteTreeW({sub}) failed {}", rc.0);
            first_error = Some(win32_err(rc).code());
        }
    }
    dlog!("DllUnregisterServer done");
    first_error.unwrap_or(S_OK)
}
