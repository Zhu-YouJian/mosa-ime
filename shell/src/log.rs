//! Optional file logging (`MOSA_DEBUG=1` -> `%LOCALAPPDATA%\MosaIME\mosa.log`).
//!
//! Never touches stdout (the DLL is loaded into arbitrary host apps) and never
//! lets a logging failure affect IME behaviour.

use std::fs::OpenOptions;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;
use std::time::{SystemTime, UNIX_EPOCH};

const UNKNOWN: u8 = 0;
const DISABLED: u8 = 1;
const ENABLED: u8 = 2;

static STATE: AtomicU8 = AtomicU8::new(UNKNOWN);
static LOG_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

fn enabled() -> bool {
    match STATE.load(Ordering::Relaxed) {
        ENABLED => true,
        DISABLED => false,
        _ => {
            let on = std::env::var("MOSA_DEBUG")
                .map(|v| {
                    let v = v.trim();
                    !v.is_empty() && v != "0" && !v.eq_ignore_ascii_case("false")
                })
                .unwrap_or(false);
            STATE.store(if on { ENABLED } else { DISABLED }, Ordering::Relaxed);
            on
        }
    }
}

fn path() -> Option<&'static PathBuf> {
    LOG_PATH
        .get_or_init(|| {
            let base = std::env::var_os("LOCALAPPDATA")?;
            let dir = PathBuf::from(base).join("MosaIME");
            if let Err(e) = std::fs::create_dir_all(&dir) {
                eprintln!("mosa_ime: cannot create log dir {}: {e}", dir.display());
                return None;
            }
            Some(dir.join("mosa.log"))
        })
        .as_ref()
}

/// Append one line.  Errors are swallowed (debug logging must never break IME).
pub fn write(msg: &str) {
    if !enabled() {
        return;
    }
    let Some(path) = path() else { return };
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "[{ts}] thread={:?} {msg}", std::thread::current().id());
    }
}

pub fn write_hresult(step: &str, hr: windows::core::HRESULT) {
    write(&format!("{step}: hr=0x{:08X} ({hr:?})", hr.0 as u32));
}

#[macro_export]
macro_rules! dlog {
    ($($arg:tt)*) => {
        $crate::log::write(&format!($($arg)*))
    };
}
