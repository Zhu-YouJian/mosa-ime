//! TCP client for the Tenth engine process (SPEC §4).
//!
//! Design: the UI thread never blocks waiting for the engine to come up.  A
//! background thread performs connect / spawn / retry for at most 5s; queries
//! return an empty candidate list until a connection exists.

use std::io::{BufRead, BufReader, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const DEFAULT_PORT: u16 = 39391;
const QUERY_TIMEOUT: Duration = Duration::from_millis(500);
const CONNECT_RETRY_WINDOW: Duration = Duration::from_secs(5);

pub struct Engine {
    port: u16,
    pub root: PathBuf,
    conn: Mutex<Conn>,
    reconnecting: AtomicBool,
    spawned: AtomicBool,
}

struct Conn {
    reader: Option<BufReader<TcpStream>>,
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
            conn: Mutex::new(Conn { reader: None }),
            reconnecting: AtomicBool::new(false),
            spawned: AtomicBool::new(false),
        })
    }

    pub fn is_ready(&self) -> bool {
        self.lock().reader.is_some()
    }

    fn lock(&self) -> MutexGuard<'_, Conn> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Kick off (once) the background connect/spawn/retry loop.
    pub fn start_connect(self: &Arc<Self>) {
        if self.is_ready() {
            return;
        }
        self.ensure_async();
    }

    fn ensure_async(self: &Arc<Self>) {
        if self
            .reconnecting
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        let me = Arc::clone(self);
        let _ = std::thread::Builder::new()
            .name("mosa-engine-connect".into())
            .spawn(move || me.connect_loop());
    }

    #[allow(unused_assignments)]
    fn connect_loop(&self) {
        let addr: SocketAddr = ([127, 0, 0, 1], self.port).into();
        let deadline = Instant::now() + CONNECT_RETRY_WINDOW;
        let mut spawn_attempted = false;
        let mut last_err = String::new();
        loop {
            match TcpStream::connect_timeout(&addr, Duration::from_millis(300)) {
                Ok(stream) => {
                    if let Err(e) = tune(&stream) {
                        last_err = format!("tune: {e}");
                    }
                    self.lock().reader = Some(BufReader::new(stream));
                    log_debug(&format!("engine: connected to {addr}"));
                    break;
                }
                Err(e) => {
                    last_err = e.to_string();
                    if !spawn_attempted {
                        spawn_attempted = true;
                        if self.spawned.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                            spawn_engine(&self.root, self.port);
                        }
                    }
                    if Instant::now() >= deadline {
                        log_debug(&format!(
                            "engine: unavailable after {}s ({last_err}); candidates will be empty",
                            CONNECT_RETRY_WINDOW.as_secs()
                        ));
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
            }
        }
        self.reconnecting.store(false, Ordering::SeqCst);
    }

    /// `Q\t<pinyin>\t<limit>`; empty vec on any failure (engine not running,
    /// timeout, protocol error).  Never blocks when disconnected.
    pub fn query(self: &Arc<Self>, pinyin: &str, limit: usize) -> Vec<(String, i64)> {
        let started = Instant::now();
        let mut conn = self.lock();
        let Some(reader) = conn.reader.as_mut() else {
            return Vec::new();
        };
        let req = format!("Q\t{pinyin}\t{limit}\n");
        if let Err(e) = reader.get_mut().write_all(req.as_bytes()).and_then(|_| reader.get_mut().flush()) {
            log_debug(&format!("engine: write failed: {e}"));
            conn.reader = None;
            drop(conn);
            self.ensure_async();
            return Vec::new();
        }
        let result = read_candidates(reader, limit);
        match result {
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
                conn.reader = None;
                drop(conn);
                self.ensure_async();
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
                let mut conn = me.lock();
                let Some(reader) = conn.reader.as_mut() else {
                    return;
                };
                let req = format!("S\t{word}\n");
                if let Err(e) = reader.get_mut().write_all(req.as_bytes()) {
                    log_debug(&format!("engine: select write failed: {e}"));
                    conn.reader = None;
                    return;
                }
                if let Err(e) = read_line(reader) {
                    log_debug(&format!("engine: select read failed: {e}"));
                    conn.reader = None;
                }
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
