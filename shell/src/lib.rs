//! 魔沙输入法 (Mosa IME) — Windows TSF text service.
//!
//! Exports the classic COM in-proc server entry points plus two automation
//! hooks (`MosaActivateForTest` / `MosaDeactivateForTest`).  Registration is
//! per-user (HKCU) and needs no administrator rights.

#![allow(non_snake_case, clippy::missing_safety_doc)]

mod candidate;
mod com;
mod edit;
mod engine;
mod log;
mod reg;
mod session;
mod util;

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use windows::core::{implement, Error, GUID, HRESULT, Interface, Ref, BOOL};
use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, S_FALSE, S_OK,
};
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::Com::IClassFactory_Impl;
use windows::Win32::UI::TextServices::{ITfTextInputProcessor, ITfThreadMgr};

use crate::com::MosaIme;
use crate::session::Shared;
use crate::util::install_root;

pub const CLSID_MOSA_IME: GUID = GUID::from_u128(0x7C3E2A10_9B4D_4F6E_8A21_5D0C9E7B3F41);
pub const GUID_PROFILE: GUID = GUID::from_u128(0xA1B2C3D4_E5F6_4A7B_9C8D_0E1F2A3B4C5D);
pub const LANG_ZH_CN: u16 = 0x0804;
pub const DISPLAY_NAME: &str = "魔沙输入法";
pub const ENGLISH_NAME: &str = "Mosa IME";

static LIVE_OBJECTS: AtomicUsize = AtomicUsize::new(0);
static LOCK_COUNT: AtomicU32 = AtomicU32::new(0);

pub fn track_add() {
    LIVE_OBJECTS.fetch_add(1, Ordering::SeqCst);
}

pub fn track_remove() {
    LIVE_OBJECTS.fetch_sub(1, Ordering::SeqCst);
}

#[implement(IClassFactory)]
struct ClassFactory;

impl IClassFactory_Impl for ClassFactory_Impl {
    fn CreateInstance(
        &self,
        punkouter: Ref<'_, windows::core::IUnknown>,
        riid: *const GUID,
        ppv: *mut *mut core::ffi::c_void,
    ) -> windows::core::Result<()> {
        if ppv.is_null() || riid.is_null() {
            return Err(Error::from_hresult(E_POINTER));
        }
        unsafe { *ppv = std::ptr::null_mut() };
        if !punkouter.is_null() {
            return Err(Error::from_hresult(CLASS_E_NOAGGREGATION));
        }
        let root = install_root();
        let shared = Shared::new(root);
        let holder = MosaIme::create(shared);
        let hr = unsafe { holder.unknown().query(riid, ppv) };
        if hr.is_err() {
            crate::dlog!("CreateInstance: QI failed 0x{:08X}", hr.0 as u32);
        }
        hr.ok()
    }

    fn LockServer(&self, flock: BOOL) -> windows::core::Result<()> {
        if flock.as_bool() {
            LOCK_COUNT.fetch_add(1, Ordering::SeqCst);
        } else {
            let _ = LOCK_COUNT.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |v| {
                Some(v.saturating_sub(1))
            });
        }
        Ok(())
    }
}

#[no_mangle]
pub extern "system" fn DllGetClassObject(
    rclsid: *const GUID,
    riid: *const GUID,
    ppv: *mut *mut core::ffi::c_void,
) -> HRESULT {
    if ppv.is_null() {
        return E_POINTER;
    }
    unsafe { *ppv = std::ptr::null_mut() };
    if rclsid.is_null() || riid.is_null() {
        return E_POINTER;
    }
    if unsafe { *rclsid } != CLSID_MOSA_IME {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let factory: IClassFactory = ClassFactory.into();
    unsafe { factory.query(riid, ppv) }
}

#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    if LIVE_OBJECTS.load(Ordering::SeqCst) == 0 && LOCK_COUNT.load(Ordering::SeqCst) == 0 {
        S_OK
    } else {
        S_FALSE
    }
}

#[no_mangle]
pub extern "system" fn DllRegisterServer() -> HRESULT {
    crate::log::write("DllRegisterServer called");
    reg::register()
}

#[no_mangle]
pub extern "system" fn DllUnregisterServer() -> HRESULT {
    crate::log::write("DllUnregisterServer called");
    reg::unregister()
}

/// Automation hook: create `ITfThreadMgr` on the current thread, activate this
/// profile (SPEC §7).
#[no_mangle]
pub extern "system" fn MosaActivateForTest() -> HRESULT {
    com::activate_for_test()
}

/// Automation hook: reverse of [`MosaActivateForTest`].
#[no_mangle]
pub extern "system" fn MosaDeactivateForTest() -> HRESULT {
    com::deactivate_for_test()
}

#[allow(dead_code)]
fn _assert_imports(_a: Option<ITfTextInputProcessor>, _b: Option<ITfThreadMgr>) {}
