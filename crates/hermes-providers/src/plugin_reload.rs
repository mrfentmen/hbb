//! Load `$HERMES_HOME` provider plugins into a home layer, and swap
//! in an updated one whole (#153300).
//!
//! PARITY: `providers/plugin_reload.py` @ a6d60ed (whole module).
//!
//! Each tree is imported from its own frozen copy, under its own
//! module name (base name + fingerprint), into a staging layer, and
//! only a complete import is published: previous registrations stay
//! live until then, and stay live if the new tree fails. Copies live
//! under `<root>/runtime/provider-plugins` for the life of the
//! process; a process taking the setup lock makes an `owned-` root
//! and reclaims dead owned roots, others make `unswept-` roots.
//!
//! Rust divergences (recorded, not hidden): Python's import machinery
//! (`sys.modules`, `_REGISTRATION_TARGET`) has no Rust analog — the
//! import itself is an injected seam ([`Importer`]) reporting whether
//! the module loaded and what the staging layer registered; OS file
//! locks (`pm.filesystem.lock_path/lock_fd`) come from the pm lane as
//! [`LockOps`]. SHA-1 below is a local implementation because the
//! workspace carries no sha1 dependency and none may be added for
//! this port; `tree_fingerprint` must match upstream's digest.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Directories inside a plugin tree that never hold imported code.
/// PARITY: `_SKIP_DIRS`.
pub const SKIP_DIRS: &[&str] = &["__pycache__", ".git", "node_modules", "tests", "evals", ".venv"];
/// Names excluded from snapshots at any depth. PARITY: `_SNAPSHOT_IGNORE`.
pub const SNAPSHOT_IGNORE: &[&str] = &["__pycache__", ".git", "node_modules", ".venv"];
/// PARITY: `_OWNED_PREFIX`.
pub const OWNED_PREFIX: &str = "owned-";
/// PARITY: `_UNSWEPT_PREFIX`.
pub const UNSWEPT_PREFIX: &str = "unswept-";
/// PARITY: `_REAPING_PREFIX`.
pub const REAPING_PREFIX: &str = ".reaping-owned-";
/// PARITY: `_OWNER_LOCK`.
pub const OWNER_LOCK: &str = "owner.lock";
/// PARITY: `_SETUP_LOCK`.
pub const SETUP_LOCK: &str = ".setup.lock";
/// PARITY: `_SETUP_WAIT_SECONDS`.
pub const SETUP_WAIT_SECONDS: f64 = 30.0;
/// PARITY: `_IMPORT_WAIT_SECONDS` — how long a scan waits for another
/// thread's import of the same tree.
pub const IMPORT_WAIT_SECONDS: f64 = 10.0;
/// `PROVIDER_PLUGIN_SNAPSHOT_PARTS` (`hermes_cli/home_data_layout.py:16`).
pub const PROVIDER_PLUGIN_SNAPSHOT_PARTS: &[&str] = &["runtime", "provider-plugins"];

// ---------------------------------------------------------------- SHA-1

/// Minimal SHA-1 (FIPS 180-1), hex-encoded. Local because upstream's
/// fingerprint is `hashlib.sha1(...)[:12]` and the workspace has no
/// sha1 crate available to this crate without a new dependency.
pub fn sha1_hex(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let (mut a, mut b, mut c, mut d, mut e) = (h[0], h[1], h[2], h[3], h[4]);
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let tmp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = tmp;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    h.iter().map(|x| format!("{x:08x}")).collect()
}

// ------------------------------------------------------------ fingerprint

fn walk_sorted(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> = match fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
        Err(_) => return,
    };
    entries.sort();
    for entry in entries {
        let name = entry.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if entry.is_dir() {
            if !SKIP_DIRS.contains(&name) {
                walk_sorted(&entry, out);
            }
        } else {
            out.push(entry);
        }
    }
}

/// Digest of the plugin's Python files and manifest
/// (`path:size:mtime_ns` lines): moves whenever an update rewrites
/// them. PARITY: `tree_fingerprint` — first 12 hex chars of SHA-1
/// over the newline-joined entries (no trailing newline).
pub fn tree_fingerprint(plugin_dir: &Path) -> String {
    let mut files = Vec::new();
    walk_sorted(plugin_dir, &mut files);
    // Upstream walks with sorted dirs/files per level (os.walk +
    // in-place sorts), which yields depth-first level order — the
    // ordering walk_sorted reproduces. Relative paths keep the OS
    // separator, as upstream's os.path.relpath does.
    let mut entries: Vec<String> = Vec::new();
    for path in files {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if name.ends_with(".py") || name == "plugin.yaml" || name == "plugin.yml" {
            let Ok(meta) = fs::metadata(&path) else { continue };
            let mtime_ns = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| (d.as_nanos() as i128))
                .unwrap_or(0);
            let rel = path.strip_prefix(plugin_dir).unwrap_or(&path).to_string_lossy();
            entries.push(format!("{rel}:{}:{mtime_ns}", meta.len()));
        }
    }
    sha1_hex(entries.join("\n").as_bytes())[..12].to_string()
}

/// Versioned module name for one tree. PARITY: `f"{base}_{fingerprint}"`.
pub fn module_name(base_name: &str, fingerprint: &str) -> String {
    format!("{base_name}_{fingerprint}")
}

// --------------------------------------------------------------- snapshot

static SUFFIX_COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_suffix() -> String {
    let n = SUFFIX_COUNTER.fetch_add(1, Ordering::Relaxed);
    let t = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{t:x}{n:x}")
}

fn copy_tree_ignore(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let name = entry.file_name();
        if SNAPSHOT_IGNORE.iter().any(|ig| name == *ig) {
            continue;
        }
        let target = dst.join(&name);
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            copy_tree_ignore(&path, &target)?;
        } else {
            fs::copy(&path, &target)?;
        }
    }
    Ok(())
}

/// A frozen copy of `plugin_dir` for `module_name`, named like the
/// original, published by one rename so a concurrent scan never
/// imports a half-written copy. PARITY: `_snapshot` (the process-wide
/// root here is explicit, matching the global-`_snapshot_root` shape).
pub fn snapshot(root: &Path, plugin_dir: &Path, module: &str) -> std::io::Result<PathBuf> {
    let dir_name = plugin_dir
        .file_name()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "plugin dir has no name"))?;
    let target = root.join(module).join(dir_name);
    if target.is_dir() {
        return Ok(target);
    }
    let parent = target.parent().expect("module dir");
    fs::create_dir_all(parent)?;
    let private = parent.join(format!(".copy-{}", unique_suffix()));
    let staged = private.join(dir_name);
    let result = copy_tree_ignore(plugin_dir, &staged).and_then(|()| {
        // Another scan may publish first; upstream tolerates that.
        if target.is_dir() {
            Ok(())
        } else {
            fs::rename(&staged, &target)
        }
    });
    let _ = fs::remove_dir_all(&private);
    match result {
        Ok(()) => Ok(target),
        Err(e) => {
            if target.is_dir() {
                Ok(target)
            } else {
                Err(e)
            }
        }
    }
}

// ------------------------------------------------------------------- locks

/// OS-lock seam (`pm.filesystem.lock_path` / `lock_fd` / `unlock_fd`).
/// `lock_path` returns `None` on timeout, `Err(PermissionDenied)` for
/// another user's lock file; a held lock is an opaque handle closed
/// on drop semantics by the caller via `close`.
pub trait LockOps {
    fn lock_path(&self, path: &Path, timeout_secs: f64) -> Result<Option<i32>, std::io::Error>;
    fn unlock_and_close(&self, fd: i32);
    fn close(&self, fd: i32);
}

/// Whether `root` has an owner lock file nobody holds. A root without
/// one is not provably ours and is left alone. PARITY: `_owner_gone`.
pub fn owner_gone(ops: &dyn LockOps, root: &Path) -> bool {
    let lock_file = root.join(OWNER_LOCK);
    if !lock_file.exists() {
        return false;
    }
    match ops.lock_path(&lock_file, 0.0) {
        Ok(Some(fd)) => {
            ops.unlock_and_close(fd);
            true
        }
        _ => false,
    }
}

/// Rename dead owned roots (and leftover reaping claims) to fresh
/// claim names; the caller deletes them after releasing the setup
/// lock. Symlinks and non-dirs are never touched; entries that error
/// are skipped (another user's: not ours to judge).
/// PARITY: `_claim_dead_roots`.
pub fn claim_dead_roots(parent: &Path, ops: &dyn LockOps) -> Vec<PathBuf> {
    let mut claimed = Vec::new();
    let Ok(rd) = fs::read_dir(parent) else { return claimed };
    for entry in rd.filter_map(|e| e.ok()) {
        let path = entry.path();
        let Ok(meta) = fs::symlink_metadata(&path) else { continue };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().to_string();
        let leftover = name.starts_with(REAPING_PREFIX);
        let dead_owned = name.starts_with(OWNED_PREFIX) && owner_gone(ops, &path);
        if leftover || dead_owned {
            let claim = parent.join(format!("{REAPING_PREFIX}{}", unique_suffix()));
            if fs::rename(&path, &claim).is_ok() {
                claimed.push(claim);
            }
        }
    }
    claimed
}

/// A forked child inherits the release hook and shares the flock: its
/// exit must neither delete the parent's live copy nor drop the lock.
/// PARITY: `_release_root`.
pub fn release_root(root: &Path, ops: &dyn LockOps, owner_fd: Option<i32>, creator_pid: u32, current_pid: u32) {
    if current_pid != creator_pid {
        return;
    }
    if let Some(fd) = owner_fd {
        ops.close(fd);
    }
    let _ = fs::remove_dir_all(root);
}

/// Outcome of root creation: the root plus the held owner lock fd
/// (None for unswept roots) and whether the setup lock was held.
#[derive(Debug)]
pub struct NewRoot {
    pub root: PathBuf,
    pub owner_fd: Option<i32>,
    pub owned: bool,
}

/// This process's snapshot root: `owned-` with its owner lock held
/// until exit (dead roots claimed under the setup lock), or `unswept-`
/// when the setup lock is unavailable (timeout or another user's
/// lock file) — no sweep matches that name. PARITY: `_new_root`,
/// minus atexit registration (the caller registers `release_root`;
/// a Rust process has no atexit, so the fd/root pair is the contract).
pub fn new_root(
    ops: &dyn LockOps,
    parent: &Path,
    warn: &dyn Fn(String),
) -> Result<NewRoot, String> {
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let setup = ops.lock_path(&parent.join(SETUP_LOCK), SETUP_WAIT_SECONDS);
    let setup_fd = match setup {
        Ok(fd) => fd,
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => None,
        Err(e) => return Err(format!("setup lock failed: {e}")),
    };
    let Some(setup_fd) = setup_fd else {
        warn(format!(
            "Could not take {}; this process's provider plugin snapshots will not be reclaimed if it \
             crashes, and it reclaims no others",
            parent.join(SETUP_LOCK).display()
        ));
        let root = parent.join(format!("{UNSWEPT_PREFIX}{}", unique_suffix()));
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        return Ok(NewRoot { root, owner_fd: None, owned: false });
    };
    let result = (|| {
        let claimed = claim_dead_roots(parent, ops);
        let root = parent.join(format!("{OWNED_PREFIX}{}", unique_suffix()));
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let owner_fd = match ops.lock_path(&root.join(OWNER_LOCK), 0.0) {
            Ok(Some(fd)) => fd,
            Ok(None) => {
                let _ = fs::remove_dir_all(&root);
                return Err(format!("{} is held by another process", root.join(OWNER_LOCK).display()));
            }
            Err(e) => {
                let _ = fs::remove_dir_all(&root);
                return Err(e.to_string());
            }
        };
        for claim in &claimed {
            let _ = fs::remove_dir_all(claim);
        }
        Ok(NewRoot { root, owner_fd: Some(owner_fd), owned: true })
    })();
    ops.close(setup_fd);
    result
}

// ------------------------------------------------------------------- layer

/// One home layer's registrations. Values are profile records (the
/// registry lane's `ProviderProfile` at the call site; generic here
/// so the publish rules port without inventing a profile type).
/// PARITY: `providers._HomeLayer` fields used by `_publish`.
#[derive(Debug, Default)]
pub struct Layer<V> {
    pub registry: HashMap<String, V>,
    pub owner: HashMap<String, String>,
    pub aliases: HashMap<String, String>,
    /// plugin dir name -> import error text.
    pub errors: HashMap<String, String>,
    pub hosted: HashSet<String>,
    /// base name -> (fingerprint, module_name).
    pub trees: HashMap<String, (String, String)>,
    pub generation: u64,
}

/// What an import produced: whether the module loaded, the staging
/// layer it registered into, and a stage-failure error
/// (`"OSError: ..."` upstream records `f"{type(exc).__name__}: {exc}"`).
pub struct ImportOutcome<V> {
    pub loaded: bool,
    pub hosted_module: bool,
    pub staging: Layer<V>,
    pub stage_error: Option<String>,
}

/// The import seam (upstream: `_import_user_module` into a staging
/// `_REGISTRATION_TARGET`). `Err` = the frozen copy itself failed.
pub trait Importer<V> {
    fn import_tree(
        &self,
        plugin_dir: &Path,
        source: &str,
        module_name: &str,
        code_dir: &Path,
    ) -> Result<ImportOutcome<V>, String>;
    /// Whether `module_name` is currently loaded (upstream `sys.modules`).
    fn is_loaded(&self, module_name: &str) -> bool;
    /// Drop a failed import's half-loaded submodules (cleanup).
    fn drop_partial(&self, module_name: &str);
}

struct InFlight {
    table: Mutex<HashMap<String, u64>>, // module_name -> importer thread id
    done: Condvar,
}

/// Swap `base_name`'s registrations in `layer` for `staging`'s.
/// Lookups take no lock upstream, so a kept name is overwritten in
/// place and the alias table replaced whole: a reader sees the old
/// entry or the new one, never neither. A first import keeps
/// last-writer-wins; a reload never takes a name another plugin owns.
/// PARITY: `_publish`.
pub fn publish<V: Clone>(
    layer: &mut Layer<V>,
    base_name: &str,
    staging: &Layer<V>,
    fingerprint: &str,
    module_name: &str,
    replacing: bool,
) {
    let previous: HashSet<String> = layer
        .owner
        .iter()
        .filter(|(_, owner)| owner.as_str() == base_name)
        .map(|(name, _)| name.clone())
        .collect();
    for (name, profile) in &staging.registry {
        if replacing && layer.owner.get(name).map(|o| o.as_str()).unwrap_or(base_name) != base_name {
            continue;
        }
        layer.registry.insert(name.clone(), profile.clone());
        layer.owner.insert(name.clone(), base_name.to_string());
    }
    let mut aliases: HashMap<String, String> = layer
        .aliases
        .iter()
        .filter(|(_, target)| !previous.contains(target))
        .map(|(a, t)| (a.clone(), t.clone()))
        .collect();
    for (alias, target) in &staging.aliases {
        if layer.owner.get(target).map(|o| o.as_str()) == Some(base_name) {
            aliases.insert(alias.clone(), target.clone());
        }
    }
    layer.aliases = aliases;
    for name in previous.difference(&staging.registry.keys().cloned().collect()) {
        layer.registry.remove(name);
        layer.owner.remove(name);
    }
    if let Some((_, live_module)) = layer.trees.get(base_name) {
        layer.hosted.remove(live_module);
    }
    layer.hosted.extend(staging.hosted.iter().cloned());
    layer.trees.insert(base_name.to_string(), (fingerprint.to_string(), module_name.to_string()));
    layer.generation += 1;
}

/// Import state: the in-flight table + completed-import cache.
/// PARITY: `_in_flight` / `_completed` globals.
pub struct ReloadState<V> {
    in_flight: InFlight,
    completed: Mutex<HashMap<String, (String, Layer<V>)>>, // module -> (loaded token, staging)
}

impl<V> Default for ReloadState<V> {
    fn default() -> Self {
        Self {
            in_flight: InFlight { table: Mutex::new(HashMap::new()), done: Condvar::new() },
            completed: Mutex::new(HashMap::new()),
        }
    }
}

/// Outcome of [`import_into_layer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportVerdict {
    /// Exact tree already live in the layer.
    AlreadyLive,
    /// Another thread is importing it (waited, or timed out), or this
    /// thread re-entered its own import: publish nothing.
    InFlightElsewhere,
    Published,
    /// Import failed; previous version keeps serving. Error recorded.
    Failed,
}

pub fn current_thread_id() -> u64 {
    // ThreadId is opaque; derive a stable u64 via its debug form is
    // fragile — use a thread-local counter instead.
    thread_local! {
        static ID: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        static NEXT: AtomicU64 = const { AtomicU64::new(1) };
    }
    ID.with(|id| {
        if id.get() == 0 {
            id.set(NEXT.with(|n| n.fetch_add(1, Ordering::Relaxed)));
        }
        id.get()
    })
}

/// Import `plugin_dir` into `layer` unless that exact tree is already
/// live there; an updated tree replaces the live one only once it
/// imported completely. One thread imports a given tree; a second
/// thread waits (bounded, no lock held while plugin code runs).
/// PARITY: `import_into_layer` + `_import_and_publish`.
///
/// `snapshot_root` materializes the frozen copy (upstream `_snapshot`);
/// `warn`/`info` receive upstream's log lines verbatim.
pub fn import_into_layer<V: Clone>(
    state: &ReloadState<V>,
    layer: &mut Layer<V>,
    importer: &dyn Importer<V>,
    snapshot_root: &Path,
    plugin_dir: &Path,
    source: &str,
    base_name: &str,
    warn: &dyn Fn(String),
    info: &dyn Fn(String),
) -> ImportVerdict {
    let fingerprint = tree_fingerprint(plugin_dir);
    let module = module_name(base_name, &fingerprint);
    let plugin_name = plugin_dir.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
    let live = layer.trees.get(base_name).cloned();
    if let Some((live_fp, _)) = &live {
        if *live_fp == fingerprint {
            return ImportVerdict::AlreadyLive;
        }
    }
    let me = current_thread_id();
    enum Claim {
        Ours,
        Theirs(u64),
    }
    let claim = {
        let mut table = state.in_flight.table.lock().unwrap();
        match table.get(&module) {
            Some(importer_id) => Claim::Theirs(*importer_id),
            None => {
                table.insert(module.clone(), me);
                Claim::Ours
            }
        }
    };
    if let Claim::Theirs(importer_id) = claim {
        if importer_id != me {
            let deadline = std::time::Instant::now() + Duration::from_secs_f64(IMPORT_WAIT_SECONDS);
            let mut table = state.in_flight.table.lock().unwrap();
            while table.contains_key(&module) && std::time::Instant::now() < deadline {
                let remaining = deadline - std::time::Instant::now();
                let (guard, _) = state.in_flight.done.wait_timeout(table, remaining).unwrap();
                table = guard;
            }
            if table.contains_key(&module) {
                warn(format!(
                    "Provider plugin {plugin_name} is still importing on another thread after {IMPORT_WAIT_SECONDS}s; \
                     continuing without it for this lookup"
                ));
            }
        }
        return ImportVerdict::InFlightElsewhere;
    }
    let verdict = import_and_publish(
        state, layer, importer, snapshot_root, plugin_dir, source, base_name, &module, &fingerprint, live.is_some(), &plugin_name, warn, info,
    );
    {
        let mut table = state.in_flight.table.lock().unwrap();
        table.remove(&module);
    }
    state.in_flight.done.notify_all();
    verdict
}

#[allow(clippy::too_many_arguments)]
fn import_and_publish<V: Clone>(
    state: &ReloadState<V>,
    layer: &mut Layer<V>,
    importer: &dyn Importer<V>,
    snapshot_root: &Path,
    plugin_dir: &Path,
    source: &str,
    base_name: &str,
    module: &str,
    fingerprint: &str,
    replacing: bool,
    plugin_name: &str,
    warn: &dyn Fn(String),
    info: &dyn Fn(String),
) -> ImportVerdict {
    // Replay a completed import of this exact tree (A, then B, then
    // A's bytes restored): importing again would register nothing.
    let cached = {
        let completed = state.completed.lock().unwrap();
        completed.get(module).and_then(|(token, staging)| {
            if importer.is_loaded(module) && token == module {
                Some(staging.clone_shallow())
            } else {
                None
            }
        })
    };
    if let Some(staging) = cached {
        publish(layer, base_name, &staging, fingerprint, module, replacing);
        layer.errors.remove(plugin_name);
        return ImportVerdict::Published;
    }
    let code_dir = match snapshot(snapshot_root, plugin_dir, module) {
        Ok(dir) => dir,
        Err(e) => {
            let msg = format!("OSError: {e}");
            warn(format!("Could not stage provider plugin {plugin_name}: {msg}"));
            layer.errors.insert(plugin_name.to_string(), msg);
            return ImportVerdict::Failed;
        }
    };
    let outcome = match importer.import_tree(plugin_dir, source, module, &code_dir) {
        Ok(o) => o,
        Err(e) => {
            warn(format!("Could not stage provider plugin {plugin_name}: {e}"));
            layer.errors.insert(plugin_name.to_string(), e);
            return ImportVerdict::Failed;
        }
    };
    if outcome.loaded || outcome.hosted_module {
        if outcome.loaded {
            let mut completed = state.completed.lock().unwrap();
            completed.insert(module.to_string(), (module.to_string(), outcome.staging.clone_shallow()));
        }
        if let Some(stage_error) = &outcome.stage_error {
            // Upstream: a staged OSError logs a warning but a loaded
            // module still publishes; the staging error is not kept.
            warn(format!("Could not stage provider plugin {plugin_name}: {stage_error}"));
        }
        publish(layer, base_name, &outcome.staging, fingerprint, module, replacing);
        layer.errors.remove(plugin_name);
        if replacing {
            info(format!("Provider plugin {plugin_name} changed on disk; new sessions use the updated version"));
        }
        return ImportVerdict::Published;
    }
    // A failed import leaves the previous version serving; drop what
    // it half-loaded so a retry is clean.
    importer.drop_partial(module);
    if let Some(error) = outcome.staging.errors.get(plugin_name).cloned().or(outcome.stage_error.clone()) {
        layer.errors.insert(plugin_name.to_string(), error);
    }
    ImportVerdict::Failed
}

impl<V: Clone> Layer<V> {
    fn clone_shallow(&self) -> Layer<V> {
        Layer {
            registry: self.registry.clone(),
            owner: self.owner.clone(),
            aliases: self.aliases.clone(),
            errors: self.errors.clone(),
            hosted: self.hosted.clone(),
            trees: self.trees.clone(),
            generation: self.generation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmpdir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hbb-plugin-reload-{tag}-{}", unique_suffix()));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn sha1_known_vectors() {
        // FIPS 180-1 examples.
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1fa1fbbd66c02e1"
        );
        assert_eq!(sha1_hex(&vec![b'a'; 1_000_000]), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }

    #[test]
    fn fingerprint_shape_and_sensitivity() {
        let base = tmpdir("fp");
        let plugin = base.join("plug");
        fs::create_dir_all(plugin.join("sub")).unwrap();
        fs::write(plugin.join("mod.py"), "x = 1\n").unwrap();
        fs::write(plugin.join("plugin.yaml"), "name: p\n").unwrap();
        fs::write(plugin.join("notes.txt"), "ignored\n").unwrap();
        fs::create_dir_all(plugin.join("tests")).unwrap();
        fs::write(plugin.join("tests").join("test_x.py"), "skip\n").unwrap();
        fs::create_dir_all(plugin.join("__pycache__")).unwrap();
        fs::write(plugin.join("__pycache__").join("mod.cpython.py"), "skip\n").unwrap();
        let fp1 = tree_fingerprint(&plugin);
        assert_eq!(fp1.len(), 12);
        assert!(fp1.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(fp1, tree_fingerprint(&plugin));
        // Manifest-only change moves it; ignored files do not.
        fs::write(plugin.join("notes.txt"), "changed\n").unwrap();
        fs::write(plugin.join("tests").join("test_x.py"), "changed\n").unwrap();
        assert_eq!(fp1, tree_fingerprint(&plugin));
        fs::write(plugin.join("plugin.yaml"), "name: q\n").unwrap();
        assert_ne!(fp1, tree_fingerprint(&plugin));
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn snapshot_copies_once_and_ignores_caches() {
        let base = tmpdir("snap");
        let plugin = base.join("plug");
        fs::create_dir_all(plugin.join("__pycache__")).unwrap();
        fs::write(plugin.join("a.py"), "1").unwrap();
        fs::write(plugin.join("__pycache__").join("a.pyc"), "x").unwrap();
        let root = base.join("root");
        let first = snapshot(&root, &plugin, "plug_deadbeef").unwrap();
        assert!(first.join("a.py").exists());
        assert!(!first.join("__pycache__").exists());
        fs::write(plugin.join("a.py"), "2").unwrap();
        let second = snapshot(&root, &plugin, "plug_deadbeef").unwrap();
        assert_eq!(first, second);
        assert_eq!(fs::read_to_string(second.join("a.py")).unwrap(), "1"); // frozen
        let _ = fs::remove_dir_all(&base);
    }

    struct FakeLocks {
        held: Mutex<HashSet<PathBuf>>,
        fail_setup_permission: bool,
    }

    impl LockOps for FakeLocks {
        fn lock_path(&self, path: &Path, _timeout: f64) -> Result<Option<i32>, std::io::Error> {
            if path.ends_with(SETUP_LOCK) && self.fail_setup_permission {
                return Err(std::io::Error::from(std::io::ErrorKind::PermissionDenied));
            }
            let mut held = self.held.lock().unwrap();
            if held.contains(path) {
                return Ok(None);
            }
            held.insert(path.to_path_buf());
            Ok(Some(1))
        }
        fn unlock_and_close(&self, _fd: i32) {}
        fn close(&self, _fd: i32) {}
    }

    #[test]
    fn dead_owned_roots_claimed_everything_else_kept() {
        // PARITY: test_dead_owned_roots_are_reclaimed_and_everything_else_is_kept
        let base = tmpdir("claim");
        let parent = base.join("parent");
        fs::create_dir_all(&parent).unwrap();
        let dead = parent.join("owned-dead");
        let live = parent.join("owned-live");
        let kept: Vec<PathBuf> = ["hermes-provider-plugins-older", "unswept-x", ".reaping-mine", "notes", "owned-important"]
            .iter()
            .map(|n| parent.join(n))
            .collect();
        for dir in std::iter::once(&dead).chain(std::iter::once(&live)).chain(kept.iter()) {
            fs::create_dir_all(dir.join("pkg")).unwrap();
        }
        // dead + kept(except last) get lock files; live is held.
        fs::write(dead.join(OWNER_LOCK), "").unwrap();
        for k in &kept[..4] {
            fs::write(k.join(OWNER_LOCK), "").unwrap();
        }
        fs::write(live.join(OWNER_LOCK), "").unwrap();
        let ops = FakeLocks { held: Mutex::new(HashSet::from([live.join(OWNER_LOCK)])), fail_setup_permission: false };
        let new = new_root(&ops, &parent, &|_| {}).unwrap();
        assert!(new.owned);
        assert_eq!(new.root.parent(), Some(parent.as_path()));
        assert!(!dead.exists());
        assert!(live.is_dir());
        // ".reaping-mine" does not start with ".reaping-owned-": a lookalike claim, kept.
        assert!(parent.join(".reaping-mine").is_dir());
        assert!(parent.join("notes").is_dir());
        assert!(parent.join("owned-important").is_dir());
        assert!(new.root.is_dir());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn leftover_reaping_claims_finished() {
        // PARITY: test_a_sweeper_that_died_mid_delete_has_its_claims_finished
        let base = tmpdir("reap");
        let parent = base.join("parent");
        let leftover = parent.join(format!("{REAPING_PREFIX}gone"));
        fs::create_dir_all(leftover.join("pkg")).unwrap();
        let ops = FakeLocks { held: Mutex::new(HashSet::new()), fail_setup_permission: false };
        let _new = new_root(&ops, &parent, &|_| {}).unwrap();
        assert!(!leftover.exists());
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn without_setup_lock_root_is_unswept_and_no_sweep_matches() {
        // PARITY: test_without_the_setup_lock_the_root_is_one_no_sweep_matches
        let base = tmpdir("unswept");
        let parent = base.join("parent");
        let stray = parent.join("owned-dead");
        fs::create_dir_all(stray.join("pkg")).unwrap();
        fs::write(stray.join(OWNER_LOCK), "").unwrap();
        let ops = FakeLocks { held: Mutex::new(HashSet::new()), fail_setup_permission: true };
        let root = new_root(&ops, &parent, &|_| {}).unwrap();
        assert!(!root.owned);
        assert!(root.root.file_name().unwrap().to_string_lossy().starts_with(UNSWEPT_PREFIX));
        assert!(stray.is_dir()); // reclaimed nothing without the lock
        // Release removes it (normal exit), forked child must not.
        release_root(&root.root, &ops, None, 42, 43);
        assert!(root.root.is_dir());
        release_root(&root.root, &ops, None, 42, 42);
        assert!(!root.root.exists());
        let _ = fs::remove_dir_all(&base);
    }

    fn layer_with(pairs: &[(&str, &str, &str)]) -> Layer<String> {
        // (profile name, owner base, alias target)
        let mut layer = Layer::default();
        for (name, owner, _) in pairs {
            layer.registry.insert(name.to_string(), name.to_string());
            layer.owner.insert(name.to_string(), owner.to_string());
        }
        layer
    }

    #[test]
    fn publish_reload_never_takes_another_plugins_name() {
        // PARITY: _publish replacing semantics.
        let mut layer = layer_with(&[("mine", "plug", ""), ("mine2", "plug", ""), ("theirs", "other", "")]);
        layer.aliases.insert("old-alias".to_string(), "mine".to_string());
        layer.aliases.insert("dead-alias".to_string(), "mine2".to_string());
        layer.trees.insert("plug".to_string(), ("oldfp".to_string(), "plug_oldfp".to_string()));
        layer.hosted.insert("plug_oldfp".to_string());

        let mut staging = Layer::default();
        staging.registry.insert("mine".to_string(), "mine".to_string());
        staging.registry.insert("theirs".to_string(), "theirs".to_string()); // must be skipped on reload
        staging.aliases.insert("new-alias".to_string(), "mine".to_string());
        staging.hosted.insert("plug_newfp".to_string());

        publish(&mut layer, "plug", &staging, "newfp", "plug_newfp", true);
        assert!(layer.registry.contains_key("mine"));
        assert_eq!(layer.owner.get("theirs").map(|s| s.as_str()), Some("other"));
        assert!(!layer.registry.contains_key("mine2")); // dropped by new release
        assert!(!layer.owner.contains_key("mine2"));
        assert_eq!(layer.aliases.get("new-alias").map(|s| s.as_str()), Some("mine"));
        assert!(!layer.aliases.contains_key("dead-alias")); // target in previous -> dropped with it
        assert!(!layer.aliases.contains_key("old-alias")); // target in previous -> dropped too
        assert!(layer.hosted.contains("plug_newfp") && !layer.hosted.contains("plug_oldfp"));
        assert_eq!(layer.trees.get("plug"), Some(&("newfp".to_string(), "plug_newfp".to_string())));
        assert_eq!(layer.generation, 1);
    }

    #[test]
    fn publish_first_import_is_last_writer_wins() {
        let mut layer = layer_with(&[("shared", "other", "")]);
        let mut staging = Layer::default();
        staging.registry.insert("shared".to_string(), "shared".to_string());
        publish(&mut layer, "plug", &staging, "fp", "plug_fp", false);
        assert_eq!(layer.owner.get("shared").map(|s| s.as_str()), Some("plug"));
    }

    struct FakeImporter {
        loaded_modules: Mutex<HashMap<String, bool>>,
        fail: bool,
        staging: Layer<String>,
    }

    impl Importer<String> for FakeImporter {
        fn import_tree(&self, _dir: &Path, _source: &str, module: &str, _code: &Path) -> Result<ImportOutcome<String>, String> {
            if self.fail {
                let mut staging = Layer::default();
                staging.errors.insert("plug".to_string(), "Boom: broken".to_string());
                return Ok(ImportOutcome { loaded: false, hosted_module: false, staging, stage_error: None });
            }
            self.loaded_modules.lock().unwrap().insert(module.to_string(), true);
            Ok(ImportOutcome { loaded: true, hosted_module: false, staging: self.staging.clone_shallow(), stage_error: None })
        }
        fn is_loaded(&self, module: &str) -> bool {
            self.loaded_modules.lock().unwrap().get(module).copied().unwrap_or(false)
        }
        fn drop_partial(&self, module: &str) {
            self.loaded_modules.lock().unwrap().remove(module);
        }
    }

    fn plugin_fixture() -> (PathBuf, PathBuf) {
        let base = tmpdir("import");
        let plugin = base.join("plug");
        fs::create_dir_all(&plugin).unwrap();
        fs::write(plugin.join("mod.py"), "x=1\n").unwrap();
        (base, plugin)
    }

    #[test]
    fn import_publishes_then_skips_same_tree() {
        let (base, plugin) = plugin_fixture();
        let root = base.join("root");
        let mut staging = Layer::default();
        staging.registry.insert("p1".to_string(), "p1".to_string());
        staging.owner.insert("p1".to_string(), "plug".to_string());
        let importer = FakeImporter { loaded_modules: Mutex::new(HashMap::new()), fail: false, staging };
        let state: ReloadState<String> = ReloadState::default();
        let mut layer = Layer::default();
        let verdict = import_into_layer(&state, &mut layer, &importer, &root, &plugin, "user", "plug", &|_| {}, &|_| {});
        assert_eq!(verdict, ImportVerdict::Published);
        assert!(layer.registry.contains_key("p1"));
        assert!(root.join(module_name("plug", &tree_fingerprint(&plugin))).join("plug").join("mod.py").exists());
        // Same tree again: already live.
        let verdict = import_into_layer(&state, &mut layer, &importer, &root, &plugin, "user", "plug", &|_| {}, &|_| {});
        assert_eq!(verdict, ImportVerdict::AlreadyLive);
        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn failed_import_keeps_previous_version_serving() {
        // PARITY: _import_and_publish failure path.
        let (base, plugin) = plugin_fixture();
        let root = base.join("root");
        let mut layer = layer_with(&[("p1", "plug", "")]);
        layer.trees.insert("plug".to_string(), ("oldfp".to_string(), "plug_oldfp".to_string()));
        let importer = FakeImporter { loaded_modules: Mutex::new(HashMap::new()), fail: true, staging: Layer::default() };
        let state: ReloadState<String> = ReloadState::default();
        let verdict = import_into_layer(&state, &mut layer, &importer, &root, &plugin, "user", "plug", &|_| {}, &|_| {});
        assert_eq!(verdict, ImportVerdict::Failed);
        assert!(layer.registry.contains_key("p1")); // previous still live
        assert_eq!(layer.errors.get("plug").map(|s| s.as_str()), Some("Boom: broken"));
        assert_eq!(layer.trees.get("plug").map(|(fp, _)| fp.as_str()), Some("oldfp"));
        let _ = fs::remove_dir_all(&base);
    }
}
