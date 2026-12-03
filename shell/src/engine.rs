//! TCP client for the Tenth engine process (SPEC §4).
//!
//! The engine serves one connection at a time, so the shell must never hold an
//! idle connection: each query opens a short-lived connection, sends one
//! request, reads the reply and closes.  This also makes multiple host
//! processes (every TSF-aware app loads the DLL) share one engine safely.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 39391;
const CONNECT_TIMEOUT: Duration = Duration::from_millis(150);
const QUERY_TIMEOUT: Duration = Duration::from_millis(500);

pub struct Engine {
    port: u16,
    pub root: PathBuf,
    spawning: AtomicBool,
}

impl Engine {
    pub fn new(root: PathBuf) -> Arc<Self> {
        let port = std::env::var("MOSA_PORT")
            .ok()
            .and_then(|s| s.trim().parse::<u16>().ok())
            .unwrap_or(DEFAULT_PORT);
        log_debug(&format!(
            "engine: port={} root={} dict={}",
            port,
            root.display(),
            dict_path(&root).display()
        ));
        Arc::new(Self {
            port,
            root,
            spawning: AtomicBool::new(false),
        })
    }

    fn addr(&self) -> SocketAddr {
        ([127, 0, 0, 1], self.port).into()
    }

    /// Called from `Activate`: pre-spawn the engine if nothing is listening.
    /// Never blocks the TSF callback.
    pub fn start_connect(self: &Arc<Self>) {
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("mosa-engine-probe".into())
            .spawn(move || {
                let addr = me.addr();
                if TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT).is_err() {
                    me.ensure_spawn();
                }
            });
    }

    fn ensure_spawn(self: &Arc<Self>) {
        if self.spawning.swap(true, Ordering::SeqCst) {
            return;
        }
        let root = self.root.clone();
        let port = self.port;
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("mosa-engine-spawn".into())
            .spawn(move || {
                spawn_engine(&root, port);
                // Give the child a moment to bind before the next query tries
                // to spawn a second copy.
                std::thread::sleep(Duration::from_millis(400));
                me.spawning.store(false, Ordering::SeqCst);
            });
    }

    /// `Q\t<pinyin>\t<limit>` on a fresh connection; empty on any failure.
    pub fn query(self: &Arc<Self>, pinyin: &str, limit: usize) -> Vec<(String, i64)> {
        let started = Instant::now();
        let addr = self.addr();
        let stream = match TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) {
            Ok(s) => s,
            Err(e) => {
                log_debug(&format!("engine: connect failed: {e}"));
                self.ensure_spawn();
                return Vec::new();
            }
        };
        if let Err(e) = tune(&stream) {
            log_debug(&format!("engine: tune failed: {e}"));
            return Vec::new();
        }
        let mut reader = BufReader::new(stream);
        let req = format!("Q\t{pinyin}\t{limit}\n");
        if let Err(e) = reader.get_mut().write_all(req.as_bytes()) {
            log_debug(&format!("engine: write failed: {e}"));
            return Vec::new();
        }
        match read_candidates(&mut reader, limit) {
            Ok(cands) => {
                log_debug(&format!(
                    "engine: Q {pinyin} -> {} candidates in {}ms",
                    cands.len(),
                    started.elapsed().as_millis()
                ));
                cands
            }
            Err(e) => {
                log_debug(&format!("engine: query {pinyin} failed: {e}"));
                Vec::new()
            }
        }
    }

    /// `S\t<word>` fire-and-forget on a helper thread (never blocks the UI).
    pub fn select(self: &Arc<Self>, word: &str) {
        let word = word.to_string();
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("mosa-engine-select".into())
            .spawn(move || {
                let addr = me.addr();
                let Ok(stream) = TcpStream::connect_timeout(&addr, CONNECT_TIMEOUT) else {
                    return;
                };
                let _ = tune(&stream);
                let mut reader = BufReader::new(stream);
                let req = format!("S\t{word}\n");
                if let Err(e) = reader.get_mut().write_all(req.as_bytes()) {
                    log_debug(&format!("engine: select write failed: {e}"));
                    return;
                }
                let _ = read_line(&mut reader);
            });
    }
}

fn tune(stream: &TcpStream) -> std::io::Result<()> {
    stream.set_nodelay(true)?;
    stream.set_read_timeout(Some(QUERY_TIMEOUT))?;
    stream.set_write_timeout(Some(QUERY_TIMEOUT))?;
    Ok(())
}

fn read_line(reader: &mut BufReader<TcpStream>) -> std::io::Result<String> {
    let mut line = String::new();
    let n = reader.read_line(&mut line)?;
    if n == 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::UnexpectedEof,
            "engine closed connection",
        ));
    }
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

fn read_candidates(reader: &mut BufReader<TcpStream>, limit: usize) -> std::io::Result<Vec<(String, i64)>> {
    let header = read_line(reader)?;
    let mut fields = header.split('\t');
    if fields.next() != Some("R") {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("bad response header: {header:?}"),
        ));
    }
    let count: usize = fields
        .next()
        .and_then(|s| s.trim().parse().ok())
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "bad candidate count"))?;
    let mut out = Vec::with_capacity(count.min(limit));
    for _ in 0..count {
        let line = read_line(reader)?;
        let mut f = line.split('\t');
        let tag = f.next();
        let word = f.next().unwrap_or("");
        let score = f.next().and_then(|s| s.trim().parse::<i64>().ok()).unwrap_or(0);
        if tag != Some("C") || word.is_empty() {
            log_debug(&format!("engine: skipping malformed candidate line {line:?}"));
            continue;
        }
        if out.len() >= limit {
            continue;
        }
        out.push((word.to_string(), score));
    }
    Ok(out)
}

pub fn dict_path(root: &Path) -> PathBuf {
    match std::env::var("MOSA_DICT") {
        Ok(v) if !v.trim().is_empty() => {
            let p = PathBuf::from(v);
            if p.is_absolute() {
                p
            } else {
                root.join(p)
            }
        }
        _ => root.join("engine").join("dict.tsv"),
    }
}

fn spawn_engine(root: &Path, port: u16) {
    let exe = root.join("runtime").join("tenth.exe");
    let script = root.join("engine").join("engine.th");
    if !exe.exists() {
        log_debug(&format!("engine: {} missing, not spawning", exe.display()));
        return;
    }
    let mut cmd = Command::new(&exe);
    cmd.arg("run")
        .arg(&script)
        .current_dir(root)
        .env("MOSA_PORT", port.to_string())
        .env("MOSA_DICT", dict_path(root))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    match cmd.spawn() {
        Ok(child) => log_debug(&format!(
            "engine: spawned {} run {} (pid {})",
            exe.display(),
            script.display(),
            child.id()
        )),
        Err(e) => log_debug(&format!("engine: spawn failed: {e}")),
    }
}

fn log_debug(msg: &str) {
    crate::log::write(msg);
}
