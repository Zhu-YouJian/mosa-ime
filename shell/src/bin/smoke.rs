//! Smoke test for the Mosa IME text service.
//!
//! Modes:
//!   smoke            CoCreateInstance(CLSID_MosaIme) + QueryInterface the four
//!                    TSF interfaces (SPEC §7 self-test).
//!   smoke --activate Additionally create a real `ITfThreadMgr` on this thread,
//!                    call `ITfTextInputProcessor::Activate/Deactivate` on the
//!                    service and verify object refcounting through
//!                    `DllCanUnloadNow`.

use windows::core::{GUID, Interface};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::TextServices::{
    ITfCompositionSink, ITfKeyEventSink, ITfTextInputProcessor, ITfThreadMgr, ITfThreadMgrEventSink,
    CLSID_TF_ThreadMgr,
};

const CLSID_MOSA_IME: GUID = GUID::from_u128(0x7C3E2A10_9B4D_4F6E_8A21_5D0C9E7B3F41);

fn main() {
    let activate_mode = std::env::args().any(|a| a == "--activate");
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    println!("mosa_ime smoke test (x64){}", if activate_mode { " [--activate]" } else { "" });

    let service: ITfTextInputProcessor = match unsafe {
        CoCreateInstance(
            &CLSID_MOSA_IME,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    } {
        Ok(service) => {
            println!("CoCreateInstance(CLSID_MosaIme) : OK");
            service
        }
        Err(e) => {
            println!(
                "CoCreateInstance(CLSID_MosaIme) : FAILED hr=0x{:08X} ({e})",
                e.code().0 as u32
            );
            std::process::exit(1);
        }
    };

    let mut failed = 0;
    report("ITfTextInputProcessor", service.cast::<ITfTextInputProcessor>(), &mut failed);
    report("ITfThreadMgrEventSink", service.cast::<ITfThreadMgrEventSink>(), &mut failed);
    report("ITfKeyEventSink", service.cast::<ITfKeyEventSink>(), &mut failed);
    report("ITfCompositionSink", service.cast::<ITfCompositionSink>(), &mut failed);

    if failed == 0 && activate_mode {
        failed += run_activation_probe(service) as i32;
    }

    if failed == 0 {
        println!("smoke: OK");
    } else {
        println!("smoke: FAILED ({failed} check(s))");
        std::process::exit(2);
    }
}

/// Drive the real TSF activation path (`ITfThreadMgr` + sink advising).
fn run_activation_probe(service: ITfTextInputProcessor) -> u32 {
    let mut failures = 0u32;
    let thread_mgr: ITfThreadMgr = match unsafe {
        CoCreateInstance(
            &CLSID_TF_ThreadMgr,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    } {
        Ok(tm) => {
            println!("CoCreateInstance(CLSID_TF_ThreadMgr) : OK");
            tm
        }
        Err(e) => {
            println!(
                "CoCreateInstance(CLSID_TF_ThreadMgr) : FAILED hr=0x{:08X} ({e})",
                e.code().0 as u32
            );
            return 1;
        }
    };
    let tid = match unsafe { thread_mgr.Activate() } {
        Ok(tid) => {
            println!("ITfThreadMgr::Activate : OK (tid={tid})");
            tid
        }
        Err(e) => {
            println!("ITfThreadMgr::Activate : FAILED hr=0x{:08X}", e.code().0 as u32);
            return 1;
        }
    };
    // Mimic a real TSF host: give the thread manager a focused document so
    // that foreground key-sink advising is accepted.
    if let Ok(dim) = unsafe { thread_mgr.CreateDocumentMgr() } {
        match unsafe { thread_mgr.SetFocus(&dim) } {
            Ok(()) => println!("ITfThreadMgr::SetFocus(empty doc mgr) : OK"),
            Err(e) => println!("ITfThreadMgr::SetFocus : hr=0x{:08X}", e.code().0 as u32),
        }
    }
    match unsafe { service.Activate(&thread_mgr, tid) } {
        Ok(()) => println!("ITfTextInputProcessor::Activate : OK (sinks advised, window created)"),
        Err(e) => {
            println!(
                "ITfTextInputProcessor::Activate : FAILED hr=0x{:08X} ({e})",
                e.code().0 as u32
            );
            failures += 1;
        }
    }
    report_can_unload("while activated", true);
    match unsafe { service.Deactivate() } {
        Ok(()) => println!("ITfTextInputProcessor::Deactivate : OK"),
        Err(e) => {
            println!(
                "ITfTextInputProcessor::Deactivate : FAILED hr=0x{:08X} ({e})",
                e.code().0 as u32
            );
            failures += 1;
        }
    }
    let _ = unsafe { thread_mgr.Deactivate() };
    drop(service);
    println!("service released");
    report_can_unload("after release", false);
    failures
}

/// `DllCanUnloadNow` is exported by the same module that COM loaded.
fn report_can_unload(label: &str, expect_busy: bool) {
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    let Ok(module) = (unsafe { GetModuleHandleW(windows::core::w!("mosa_ime.dll")) }) else {
        println!("DllCanUnloadNow({label}): mosa_ime.dll not loaded");
        return;
    };
    let proc = unsafe { GetProcAddress(module, windows::core::s!("DllCanUnloadNow")) };
    let Some(proc) = proc else {
        println!("DllCanUnloadNow: not found");
        return;
    };
    type CanUnloadFn = unsafe extern "system" fn() -> windows::core::HRESULT;
    let f: CanUnloadFn = unsafe { std::mem::transmute(proc) };
    let hr = unsafe { f() };
    let busy = hr.0 != 0;
    println!(
        "DllCanUnloadNow({label}) = 0x{:08X} ({})",
        hr.0 as u32,
        if busy { "S_FALSE (objects alive)" } else { "S_OK" }
    );
    if busy != expect_busy {
        println!("  WARNING: expected {}", if expect_busy { "S_FALSE" } else { "S_OK" });
    }
}

fn report<T>(name: &str, result: windows::core::Result<T>, failed: &mut i32) {
    match result {
        Ok(_) => println!("QueryInterface {name} : OK"),
        Err(e) => {
            *failed += 1;
            println!(
                "QueryInterface {name} : FAILED hr=0x{:08X} ({e})",
                e.code().0 as u32
            );
        }
    }
}
