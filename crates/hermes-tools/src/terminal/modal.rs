//! Rust port of `terminal_backends.modal` @ a6d60ed (444 LOC).
//!
//! Ported behavior: profile-aware snapshot store with cross-process locking,
//! namespaced-over-legacy restore choice, direct-snapshot store/delete,
//! Modal image-spec resolution data, byte-exact stdin chunking, and the quoted
//! remote commands used by file sync.
//!
//! Documented blockers (not stubbed): Modal SDK client/sandbox lifecycle,
//! routed-token client cache and its in-flight flights, async worker loop,
//! `_ThreadedProcessHandle` execution, snapshot/terminate RPCs, and file-sync
//! tar/base64 transfer orchestration.
//!
//! checks deferred to CI — agent execution disabled (RULES §0.1).

use hermes_constants::get_hermes_home;
use serde_json::{json, Map, Value};
use std::collections::BTreeSet;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::io::AsRawFd;

/// Modal cold starts are slow (PARITY: `_snapshot_timeout`).
pub const SNAPSHOT_TIMEOUT: u64 = 60;
/// SDK stdin chunk cap, kept below its 2 MB limit (PARITY: `_STDIN_CHUNK_SIZE`).
pub const STDIN_CHUNK_SIZE: usize = 1024 * 1024;

const PIP_REPAIR: &str = "RUN rm -rf /usr/local/lib/python*/site-packages/pip* 2>/dev/null; \
python -m ensurepip --upgrade --default-pip 2>/dev/null || true";
const PYTHON_SETUP: &str = "RUN apt-get update -qq && apt-get install -y -qq python3 python3-venv \
> /dev/null 2>&1 || true";

/// Resolved image data. The SDK object itself is a caller-side blocker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolvedImage {
    Snapshot(String),
    Registry {
        spec: String,
        setup_commands: Vec<String>,
    },
}

/// PARITY: `_snapshot_store` — resolved per call, never import-time pinned.
pub fn snapshot_store() -> PathBuf {
    get_hermes_home().join("modal_snapshots.json")
}

fn lock_path(store: &Path) -> PathBuf {
    let name = store
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    store.with_file_name(format!("{name}.lock"))
}

/// PARITY: `read_json_or_empty` — missing, BOM-prefixed, malformed, or
/// non-object files degrade to an empty map.
fn read_json_object(path: &Path) -> Map<String, Value> {
    let Ok(raw) = fs::read(path) else {
        return Map::new();
    };
    let text = String::from_utf8_lossy(&raw).into_owned();
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Object(map)) => map,
        _ => Map::new(),
    }
}

fn save_json_object(path: &Path, data: &Map<String, Value>) -> io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)?;
    let bytes = serde_json::to_vec_pretty(data).map_err(io::Error::other)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(())
}

/// PARITY: `_update_json_store` — locked read-modify-write, skipped when the
/// update changes nothing. An unusable lock degrades to an unlocked write.
pub fn update_snapshots(update: impl FnOnce(&mut Map<String, Value>)) {
    let store = snapshot_store();
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(lock_path(&store))
        .ok();
    #[cfg(unix)]
    if let Some(file) = &lock {
        // A failed flock degrades to the unlocked path, like upstream.
        unsafe {
            libc::flock(file.as_raw_fd(), libc::LOCK_EX);
        }
    }
    #[cfg(not(unix))]
    let _ = &lock;
    let mut data = read_json_object(&store);
    let before = data.clone();
    update(&mut data);
    if data != before {
        let _ = save_json_object(&store, &data);
    }
}

fn snapshot_value(data: &Map<String, Value>, key: &str) -> Option<String> {
    data.get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

/// PARITY: `_get_snapshot_restore_candidate` — the namespaced key wins.
pub fn get_snapshot_restore_candidate(task_id: &str) -> (Option<String>, bool) {
    let data = read_json_object(&snapshot_store());
    let candidates = [
        (format!("direct:{task_id}"), false),
        (task_id.to_owned(), true),
    ];
    for (key, from_legacy) in candidates {
        if let Some(snapshot_id) = snapshot_value(&data, &key) {
            return (Some(snapshot_id), from_legacy);
        }
    }
    (None, false)
}

/// PARITY: `_store_direct_snapshot` — write the namespaced key and drop any
/// legacy bare-task entry.
pub fn store_direct_snapshot(task_id: &str, snapshot_id: &str) {
    update_snapshots(|data| {
        data.insert(format!("direct:{task_id}"), json!(snapshot_id));
        data.remove(task_id);
    });
}

/// PARITY: `_delete_direct_snapshot` — drop both spellings when the stored
/// id matches, or unconditionally when no id is supplied.
pub fn delete_direct_snapshot(task_id: &str, snapshot_id: Option<&str>) {
    update_snapshots(|data| {
        let keys = [format!("direct:{task_id}"), task_id.to_owned()];
        for key in keys {
            let stale = data
                .get(&key)
                .and_then(Value::as_str)
                .is_some_and(|stored| snapshot_id.is_none_or(|wanted| wanted == stored));
            if stale {
                data.remove(&key);
            }
        }
    });
}

/// PARITY: `_resolve_modal_image` — the SDK object is caller-supplied; this
/// returns the exact spec and setup commands that would be passed to it.
pub fn resolve_modal_image(image_spec: &str) -> ResolvedImage {
    if image_spec.starts_with("im-") {
        return ResolvedImage::Snapshot(image_spec.to_owned());
    }
    let mut setup_commands = vec![PIP_REPAIR.to_owned()];
    if image_spec.to_lowercase().contains("ubuntu") || image_spec.to_lowercase().contains("debian")
    {
        setup_commands.insert(0, PYTHON_SETUP.to_owned());
    }
    ResolvedImage::Registry {
        spec: image_spec.to_owned(),
        setup_commands,
    }
}

/// PARITY: `_stream_stdin` — byte-exact chunk boundaries; no UTF-8 rewriting.
pub fn stdin_chunks(payload: &[u8], chunk_size: usize) -> Vec<Vec<u8>> {
    if chunk_size == 0 {
        return Vec::new();
    }
    payload.chunks(chunk_size).map(<[u8]>::to_vec).collect()
}

/// PARITY: `_as_text` — bytes decode lossily; text passes through.
pub fn as_text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

// `remote_common` is not declared in this crate's lib.rs yet; keep the same
// quoting rule local so this lane does not edit OpenCode-2's module table.
fn shlex_quote(value: &str) -> String {
    const SAFE: &str = "@%+=:,./-";
    if value.is_empty() {
        return String::from("''");
    }
    if value
        .chars()
        .all(|c| c.is_alphanumeric() || c == '_' || SAFE.contains(c))
    {
        return value.to_owned();
    }
    format!("'{}'", value.replace('\'', "'\"'\"'"))
}

/// PARITY: `file_sync.quoted_mkdir_command`.
pub fn quoted_mkdir_command(dirs: &[String]) -> String {
    let quoted: Vec<String> = dirs.iter().map(|dir| shlex_quote(dir)).collect();
    format!("mkdir -p {}", quoted.join(" "))
}

/// PARITY: `file_sync.quoted_rm_command`.
pub fn quoted_rm_command(paths: &[String]) -> String {
    let quoted: Vec<String> = paths.iter().map(|path| shlex_quote(path)).collect();
    format!("rm -f {}", quoted.join(" "))
}

/// PARITY: `file_sync.unique_parent_dirs` — sorted POSIX parents.
pub fn unique_parent_dirs(remote_paths: &[String]) -> Vec<String> {
    let parents: BTreeSet<&str> = remote_paths
        .iter()
        .filter_map(|path| path.rfind('/').map(|index| &path[..index]))
        .collect();
    parents.into_iter().map(str::to_owned).collect()
}

/// PARITY: `_modal_upload` command body.
pub fn upload_command(remote_path: &str) -> String {
    let parent = Path::new(remote_path)
        .parent()
        .map(|path| path.to_string_lossy().into_owned())
        .unwrap_or_else(|| String::from("/"));
    format!(
        "mkdir -p {} && base64 -d > {}",
        shlex_quote(&parent),
        shlex_quote(remote_path)
    )
}

/// PARITY: `_modal_bulk_upload` command body.
pub fn bulk_upload_command(remote_paths: &[String]) -> String {
    format!(
        "{} && base64 -d | tar xzf - -C /",
        quoted_mkdir_command(&unique_parent_dirs(remote_paths))
    )
}

/// PARITY: `_modal_bulk_download` command body.
pub fn bulk_download_command() -> &'static str {
    "tar cf - --exclude='*.sock' -C / root/.hermes"
}
