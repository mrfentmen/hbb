//! ffmpeg discovery for Discord voice, ported from
//! `plugins/platforms/discord/ffmpeg_utils.py` @ a6d60ed.
//!
//! Upstream layers an explicit `FFMPEG_PATH` override and a Windows winget
//! fallback on top of the shared `speech.transcription.audio` lookup (local
//! prefixes, then PATH). Ordering and outputs are preserved.
//!
//! shortcut: `~user` expansion needs pwd, absent from std; use `$HOME`/`~`.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

const LOCAL_BIN_DIRS: [&str; 2] = ["/opt/homebrew/bin", "/usr/local/bin"];

/// Resolve the ffmpeg command with the current process environment.
pub fn resolve_ffmpeg_executable() -> String {
    let explicit = env::var("FFMPEG_PATH").ok();
    let local_appdata = env::var("LOCALAPPDATA").ok();
    let discovered = shared_find_ffmpeg();
    resolve_ffmpeg_executable_with(
        explicit.as_deref(),
        discovered.as_deref(),
        local_appdata.as_deref(),
    )
}

/// Same priority as upstream with explicit inputs. `discovered` stands in for
/// the shared lookup, so every branch is testable without mutating the env.
pub fn resolve_ffmpeg_executable_with(
    explicit: Option<&str>,
    discovered: Option<&str>,
    local_appdata: Option<&str>,
) -> String {
    let explicit = explicit.unwrap_or("").trim();
    if !explicit.is_empty() {
        return expand_user(&expand_vars(explicit));
    }
    if let Some(found) = discovered.filter(|value| !value.is_empty()) {
        return found.to_string();
    }
    if let Some(root) = local_appdata.filter(|value| !value.is_empty()) {
        let packages = Path::new(root)
            .join("Microsoft")
            .join("WinGet")
            .join("Packages");
        let mut candidates: Vec<PathBuf> = winget_candidates(&packages);
        candidates.sort_by_key(|path| path.to_string_lossy().into_owned());
        if let Some(last) = candidates.last() {
            return last.to_string_lossy().into_owned();
        }
    }
    "ffmpeg".to_string()
}

/// Shared lookup: Homebrew/local prefixes before PATH, as upstream's
/// `speech.transcription.audio._find_binary("ffmpeg")` does.
fn shared_find_ffmpeg() -> Option<String> {
    for dir in LOCAL_BIN_DIRS {
        let candidate = Path::new(dir).join("ffmpeg");
        if is_executable(&candidate) {
            return Some(candidate.to_string_lossy().into_owned());
        }
    }
    find_in_path(env::var_os("PATH").as_deref()?.to_str(), "ffmpeg")
}

/// First executable `name` on `path`, or `None`. No PATH means no result.
pub fn find_in_path(path: Option<&str>, name: &str) -> Option<String> {
    for dir in env::split_paths(path?) {
        #[cfg(windows)]
        let candidates = [dir.join(format!("{name}.exe")), dir.join(name)];
        #[cfg(not(windows))]
        let candidates = [dir.join(name)];
        for candidate in candidates {
            if is_executable(&candidate) {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match fs::metadata(path) {
            Ok(meta) => meta.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    }
    #[cfg(not(unix))]
    {
        true
    }
}

/// `Microsoft/WinGet/Packages/Gyan.FFmpeg_*/*/bin/ffmpeg.exe`, without glob.
fn winget_candidates(packages: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(packages) else {
        return found;
    };
    for package in entries.flatten() {
        let is_winget = package.file_name().to_string_lossy().starts_with("Gyan.FFmpeg_");
        if !is_winget || !package.path().is_dir() {
            continue;
        }
        let Ok(versions) = fs::read_dir(package.path()) else {
            continue;
        };
        for version in versions.flatten() {
            if version.path().is_dir() {
                let exe = version.path().join("bin").join("ffmpeg.exe");
                if exe.is_file() {
                    found.push(exe);
                }
            }
        }
    }
    found
}

/// `os.path.expandvars`: `$VAR`/`${VAR}` everywhere, `%VAR%` on Windows.
/// Unknown names stay as written.
fn expand_vars(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = String::with_capacity(value.len());
    let mut index = 0;
    while index < bytes.len() {
        let expanded = match bytes[index] {
            b'$' if bytes.get(index + 1) == Some(&b'{') => {
                value[index + 2..].find('}').and_then(|end| {
                    let name = &value[index + 2..index + 2 + end];
                    env::var(name).ok().map(|value| (value, index + 3 + end))
                })
            }
            b'$' => {
                let start = index + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                if end > start && (bytes[start].is_ascii_alphabetic() || bytes[start] == b'_') {
                    env::var(&value[start..end])
                        .ok()
                        .map(|value| (value, end))
                } else {
                    None
                }
            }
            b'%' if cfg!(windows) => value[index + 1..].find('%').and_then(|end| {
                let name = &value[index + 1..index + 1 + end];
                if name.is_empty() {
                    None
                } else {
                    env::var(name).ok().map(|value| (value, index + 2 + end))
                }
            }),
            _ => None,
        };
        if let Some((replacement, next)) = expanded {
            out.push_str(&replacement);
            index = next;
            continue;
        }
        let ch = value[index..].chars().next().expect("byte boundary");
        out.push(ch);
        index += ch.len_utf8();
    }
    out
}

/// `os.path.expanduser` for `~` and `~/...`; other forms pass through.
fn expand_user(value: &str) -> String {
    if value == "~" || value.starts_with("~/") || value.starts_with("~\\") {
        let home = env::var_os("HOME")
            .or_else(|| env::var_os("USERPROFILE"))
            .or_else(|| match (env::var_os("HOMEDRIVE"), env::var_os("HOMEPATH")) {
                (Some(drive), Some(path)) => Some(PathBuf::from(drive).join(path).into_os_string()),
                _ => None,
            });
        if let Some(home) = home {
            return format!("{}{}", PathBuf::from(home).to_string_lossy(), &value[1..]);
        }
    }
    value.to_string()
}
