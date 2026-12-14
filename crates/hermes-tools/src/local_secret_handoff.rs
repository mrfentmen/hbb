//! Secret exports a local shell carries between commands in memory, never in
//! the snapshot file.
//!
//! PARITY: `terminal_backends/local_secret_handoff.py` @ a6d60ed (193 lines)
//! and `tests/terminal_backends/test_snapshot_secret_handoff.py:44-97`.
//! The dump writes `NAME=<declare -p NAME>\0` records to an inherited pipe and
//! puts only `__hermes_sgen=<generation>` on the snapshot's first line. Before
//! the next command, the backend opens the snapshot it will source and sends
//! that file plus that one generation's declarations through two inherited
//! fds, so no secret rides process env or disk.
//!
//! Divergences at seams the Python module imports rather than defines:
//! - `profile_secret_names()` reads only the active home's `.env`: this crate
//!   has no `agent.secret_scope` multiplex scope or external-source registry.
//!   Names the session ever held are accumulated in [`SecretHandoff::names`],
//!   and the caller supplies the combined set to the dump.
//! - Owned `File`/`OwnedFd` replace raw ints, and failures return
//!   `io::Result` instead of an fd of `-1`.
//! - The Rust terminal tool is one-shot and has no persistent snapshot to
//!   source; this module exposes the real handoff API for that backend rather
//!   than inventing a caller. No fd, pipe, or declaration is faked here.

use std::collections::{BTreeSet, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::fs::File;
use std::io::{self, Read};
use std::os::fd::{AsRawFd, FromRawFd, IntoRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::{self, JoinHandle};
use std::time::{SystemTime, UNIX_EPOCH};

use indexmap::IndexMap;

/// One dump's ceiling: a runaway export must not grow the host without bound.
pub const MAX_HANDOFF_BYTES: usize = 16 * 1024 * 1024;
/// Unpublished dumps kept per snapshot file besides the one it names.
pub const PENDING_KEPT: usize = 8;

const GEN_PREFIX: &[u8] = b"__hermes_sgen=";
const DEV_NULL: &str = "/dev/null";
const INLINE_PIPE_BYTES: usize = 4096;
const READ_CHUNK_BYTES: usize = 65_536;
const HEAD_BYTES: usize = 64;

/// Upstream `_SHELL_ENV_NAME_RE`: `^[A-Za-z_][A-Za-z0-9_]*$`.
pub fn is_shell_env_name(name: &str) -> bool {
    let mut chars = name.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// `.env` keys defined by the active home, valid shell names only. `.env` is
/// secrets-only, so PORTAL_CLIENT_SECRET needs no naming convention.
pub fn profile_secret_names() -> Vec<String> {
    dotenv_names(&hermes_constants::get_env_path())
}

fn dotenv_names(path: &Path) -> Vec<String> {
    let Ok(raw) = fs::read(path) else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&raw);
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut names = BTreeSet::new();
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || !line.contains('=') {
            continue;
        }
        let assignment = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, _)) = assignment.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if is_shell_env_name(key) {
            names.insert(key.to_owned());
        }
    }
    names.into_iter().collect()
}

/// Upstream `_parse_records`: `NAME=<declaration>\0` records closed by one
/// empty record. `None` when the dump never closed them, so a cut-off record
/// never plants a partial value. Declaration bytes stay lossless (Python's
/// `surrogateescape` round-trip); an undecodable name cannot match the shell
/// name regex and is skipped, exactly as upstream.
pub fn parse_records(data: &[u8]) -> Option<IndexMap<String, Vec<u8>>> {
    let body = if data.starts_with(b"\0") {
        &data[..0]
    } else {
        let end = data
            .windows(2)
            .position(|pair| pair == b"\0\0".as_slice())?;
        &data[..end]
    };
    let mut decls = IndexMap::new();
    if body.is_empty() {
        return Some(decls);
    }
    for record in body.split(|byte| *byte == b'\0') {
        let Some(eq) = record.iter().position(|byte| *byte == b'=') else {
            continue;
        };
        let Ok(name) = std::str::from_utf8(&record[..eq]) else {
            continue;
        };
        if is_shell_env_name(name) {
            decls.insert(name.to_owned(), record[eq + 1..].to_vec());
        }
    }
    Some(decls)
}

fn ascii_replace(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| {
            if byte.is_ascii() {
                *byte as char
            } else {
                '\u{fffd}'
            }
        })
        .collect()
}

/// Upstream `_named_generation`: the generation on the open snapshot's first
/// line. `pread` leaves the shared offset at zero for the shell sourcing it.
pub fn named_generation(fd: RawFd) -> String {
    let mut head = [0u8; HEAD_BYTES];
    let read = unsafe { libc::pread(fd, head.as_mut_ptr().cast(), head.len(), 0) };
    if read <= 0 {
        return String::new();
    }
    let head = &head[..read as usize];
    if !head.starts_with(GEN_PREFIX) {
        return String::new();
    }
    let generation = &head[GEN_PREFIX.len()..];
    ascii_replace(generation.split(|byte| *byte == b'\n').next().unwrap_or(generation))
}

fn file_generation(path: &Path) -> String {
    let Ok(file) = File::open(path) else {
        return String::new();
    };
    named_generation(file.as_raw_fd())
}

fn pipe() -> io::Result<(OwnedFd, OwnedFd)> {
    let mut fds: [RawFd; 2] = [0; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        unsafe { OwnedFd::from_raw_fd(fds[0]) },
        unsafe { OwnedFd::from_raw_fd(fds[1]) },
    ))
}

fn write_all_fd(fd: RawFd, mut data: &[u8]) -> io::Result<()> {
    while !data.is_empty() {
        let written = unsafe { libc::write(fd, data.as_ptr().cast(), data.len()) };
        if written < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return Err(err);
        }
        if written == 0 {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "pipe write stalled"));
        }
        data = &data[written as usize..];
    }
    Ok(())
}

/// A pipe read end yielding `data` then EOF. Small sets are fed inline; a set
/// larger than the pipe buffer gets a writer thread so the spawn never blocks.
pub fn pipe_with(data: &[u8]) -> io::Result<OwnedFd> {
    let (read_fd, write_fd) = pipe()?;
    if data.len() <= INLINE_PIPE_BYTES {
        write_all_fd(write_fd.as_raw_fd(), data)?;
        return Ok(read_fd);
    }
    let raw_write = write_fd.as_raw_fd();
    let owned = data.to_vec();
    match thread::Builder::new()
        .name("hermes-secret-restore".to_owned())
        .spawn(move || {
            let _ = write_all_fd(raw_write, &owned);
            unsafe { libc::close(raw_write) };
        }) {
        Ok(_) => {}
        Err(err) => return Err(err),
    }
    // The thread owns the close now; the `OwnedFd` must not close it early.
    let _ = write_fd.into_raw_fd();
    Ok(read_fd)
}

fn set_inheritable(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
    if flags < 0 {
        return Err(io::Error::last_os_error());
    }
    if unsafe { libc::fcntl(fd, libc::F_SETFD, flags & !libc::FD_CLOEXEC) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

struct HandoffState {
    by_snapshot: IndexMap<PathBuf, IndexMap<String, IndexMap<String, Vec<u8>>>>,
    names: HashSet<String>,
}

fn lock(state: &Mutex<HandoffState>) -> MutexGuard<'_, HandoffState> {
    state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Per environment: snapshot path -> its dumps' secret declarations, by
/// generation id.
#[derive(Clone)]
pub struct SecretHandoff {
    state: Arc<Mutex<HandoffState>>,
}

impl Default for SecretHandoff {
    fn default() -> Self {
        Self::new()
    }
}

impl SecretHandoff {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(HandoffState {
                by_snapshot: IndexMap::new(),
                names: HashSet::new(),
            })),
        }
    }

    /// 32 hex characters, like `uuid.uuid4().hex`.
    pub fn new_generation() -> String {
        let mut bytes = [0u8; 16];
        let from_urandom = File::open("/dev/urandom")
            .and_then(|mut file| file.read_exact(&mut bytes))
            .is_ok();
        if !from_urandom {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|duration| duration.as_nanos() as u64)
                .unwrap_or(0);
            let pid = u64::from(std::process::id());
            for (index, byte) in bytes.iter_mut().enumerate() {
                let mixed = nanos
                    ^ pid.rotate_left((index % 8) as u32)
                    ^ (index as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                *byte = mixed.to_le_bytes()[0];
            }
        }
        let mut generation = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            write!(generation, "{byte:02x}").expect("hex into String cannot fail");
        }
        generation
    }

    /// Open the snapshot the next command sources (the first that exists, in
    /// wrapper order) and a pipe carrying only that dump's declarations. Both
    /// come from one open file, so a newer publish cannot slip between them.
    /// No file: `/dev/null` and an empty pipe.
    pub fn open_source<P: AsRef<Path>>(
        &self,
        snapshot_paths: &[P],
        skip: &HashSet<String>,
    ) -> io::Result<(File, OwnedFd)> {
        let mut source = None;
        let mut script = Vec::new();
        for path in snapshot_paths {
            let file = match File::open(path.as_ref()) {
                Ok(file) => file,
                Err(_) => continue,
            };
            let generation = named_generation(file.as_raw_fd());
            if !generation.is_empty() {
                let state = lock(&self.state);
                if let Some(decls) = state
                    .by_snapshot
                    .get(path.as_ref())
                    .and_then(|generations| generations.get(&generation))
                {
                    for (name, decl) in decls {
                        if !skip.contains(name) {
                            script.extend_from_slice(decl);
                            script.push(b'\n');
                        }
                    }
                }
            }
            source = Some(file);
            break;
        }
        let source = match source {
            Some(file) => file,
            None => File::open(DEV_NULL)?,
        };
        Ok((source, pipe_with(&script)?))
    }

    /// Open the channel for one spawn: the inheritable write fd for the child
    /// and a running reader that stores what arrives as `generation` of
    /// `snapshot_path`. The reader must run while the child does: a pipe holds
    /// only ~64 KB before the writer blocks.
    pub fn start_reader(
        &self,
        snapshot_path: PathBuf,
        generation: String,
    ) -> io::Result<(OwnedFd, JoinHandle<()>)> {
        let (read_fd, write_fd) = pipe()?;
        set_inheritable(write_fd.as_raw_fd())?;
        let state = Arc::clone(&self.state);
        let reader = thread::Builder::new()
            .name("hermes-secret-handoff".to_owned())
            .spawn(move || collect(state, read_fd, snapshot_path, generation))?;
        Ok((write_fd, reader))
    }

    /// Every name a dump ever handed off: it stays a secret for the
    /// environment's lifetime, even after it is unset and leaves `.env`.
    pub fn names(&self) -> HashSet<String> {
        lock(&self.state).names.clone()
    }

    pub fn forget(&self) {
        let mut state = lock(&self.state);
        state.by_snapshot.clear();
        state.names.clear();
    }
}

fn collect(
    state: Arc<Mutex<HandoffState>>,
    read_fd: OwnedFd,
    snapshot_path: PathBuf,
    generation: String,
) {
    let fd = read_fd.as_raw_fd();
    let mut data = Vec::new();
    let mut chunk = [0u8; READ_CHUNK_BYTES];
    loop {
        if data.len() > MAX_HANDOFF_BYTES
            || data.as_slice() == b"\0".as_slice()
            || data.ends_with(b"\0\0")
        {
            break;
        }
        let read = unsafe { libc::read(fd, chunk.as_mut_ptr().cast(), chunk.len()) };
        if read < 0 {
            let err = io::Error::last_os_error();
            if err.kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if read == 0 {
            break;
        }
        data.extend_from_slice(&chunk[..read as usize]);
    }
    drop(read_fd);
    let Some(decls) = parse_records(&data) else {
        return;
    };
    let mut state = lock(&state);
    state.names.extend(decls.keys().cloned());
    let kept = state.by_snapshot.entry(snapshot_path.clone()).or_default();
    kept.insert(generation, decls);
    // Eviction never drops the generation the file on disk names, so a failed
    // publish cannot push out the dump the next command needs.
    if kept.len() > PENDING_KEPT + 1 {
        let published = file_generation(&snapshot_path);
        let excess = kept.len() - PENDING_KEPT - 1;
        let old: Vec<String> = kept
            .keys()
            .filter(|name| name.as_str() != published.as_str())
            .take(excess)
            .cloned()
            .collect();
        for generation in old {
            kept.shift_remove(&generation);
        }
    }
}
