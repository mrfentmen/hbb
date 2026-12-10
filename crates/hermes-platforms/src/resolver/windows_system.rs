//! Absolute paths for the Windows tools that ship in the system directory.
//!
//! PARITY: `hermes_platform/resolver/windows_system.py` @ `a6d60ed`.
//!
//! `CreateProcess` resolves a bare `whoami.exe` through the application
//! directory, the parent's current directory and only then the system
//! directory, so a same-named program reachable first (Git for Windows' GNU
//! coreutils `usr\bin\whoami.exe`, a copy planted in the repo Hermes works
//! in) runs with other semantics. Spawning the absolute path never searches.
//! The system directory comes from `GetSystemDirectoryW`, never from
//! `%SystemRoot%`, which the process environment can carry stale or missing.
//!
//! Divergences from upstream (documented per the parity contract):
//!
//! - Upstream gates on the runtime value `os.name != "nt"`; this port gates
//!   at compile time with `#[cfg(windows)]`. The non-Windows fallback is the
//!   same observable behavior: `system_tool` returns `name` unchanged
//!   (POSIX `exec` never searches the cwd).
//! - Upstream raises `ctypes.WinError(...)` (an `OSError`); the port returns
//!   `std::io::Error` from `last_os_error()`. The OS error code is the same;
//!   the message text is Rust's `"... (os error N)"` instead of the
//!   `WinError` formatting.
//! - Upstream's ctypes UTF-16 buffer converts losslessly to a Python `str`,
//!   which can represent lone surrogates; Rust `String` cannot, so the
//!   buffer is decoded with `String::from_utf16_lossy`. `GetSystemDirectoryW`
//!   returns a real directory path, which never contains surrogates.
//! - `ntpath.join`/`ntpath.splitdrive` (the CPython stdlib helpers upstream
//!   delegates to) are ported as [`join_nt`]/[`split_drive`] with two-arg
//!   `join` semantics only — the exact shape `system_tool` uses.

use std::io;
#[cfg(windows)]
use std::sync::OnceLock;

/// `ctypes.create_unicode_buffer(260)`: the fixed buffer size upstream
/// passes to `GetSystemDirectoryW`.
#[cfg(windows)]
const SYSTEM_DIR_BUF_WCHARS: usize = 260;

#[cfg(windows)]
extern "system" {
    fn GetSystemDirectoryW(lp_buffer: *mut u16, u_size: u32) -> u32;
}

/// The Windows system directory (e.g. `C:\Windows\System32`), cached like
/// upstream's `functools.cache`: only successes are cached, so a failed call
/// is retried on the next call, exactly like an uncached exception.
#[cfg(windows)]
fn system_directory() -> io::Result<&'static str> {
    static DIR: OnceLock<String> = OnceLock::new();
    if let Some(dir) = DIR.get() {
        return Ok(dir);
    }
    let mut buf = [0u16; SYSTEM_DIR_BUF_WCHARS];
    // SAFETY: `buf` is a valid `u16` slice of `buf.len()` elements that
    // outlives the call; `GetSystemDirectoryW` writes at most `u_size`
    // `WCHAR`s plus a NUL terminator into it and does not retain the pointer.
    let written = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    // Upstream: `if not 0 < length < len(buf): raise ctypes.WinError(...)`.
    if written == 0 || written >= buf.len() {
        return Err(io::Error::last_os_error());
    }
    // `buf.value`: read up to the first NUL.
    let end = buf.iter().position(|&c| c == 0).unwrap_or(written);
    let dir = String::from_utf16_lossy(&buf[..end]);
    Ok(DIR.get_or_init(|| dir).as_str())
}

/// `name` (a tool at the system directory's top level) as the absolute path
/// of that copy.
///
/// Off Windows the name comes back unchanged (POSIX `exec` never searches
/// the cwd). The path is returned whether or not the file exists: a missing
/// tool fails the spawn with `FileNotFoundError`, exactly as the bare name
/// would, and never falls back to a search.
pub fn system_tool(name: &str) -> io::Result<String> {
    #[cfg(windows)]
    {
        let dir = system_directory()?;
        Ok(join_nt(dir, &normalize_exe(name)))
    }
    #[cfg(not(windows))]
    {
        // The host itself, like core._known_dir_variants: kernel32 is only
        // on Windows, so the name comes back unchanged.
        Ok(name.to_string())
    }
}

/// Upstream: `name.lower().removesuffix(".exe") + ".exe"` — one suffix
/// removed at most, after full Unicode lowercasing.
#[cfg(windows)]
fn normalize_exe(name: &str) -> String {
    let lowered = name.to_lowercase();
    let base = lowered.strip_suffix(".exe").unwrap_or(&lowered);
    format!("{base}.exe")
}

/// `ntpath._get_sep(path)`: `\\` when the path's second character is `:`,
/// else `/`.
#[cfg(windows)]
fn ntpath_sep(path: &str) -> char {
    if path.chars().nth(1) == Some(':') {
        '\\'
    } else {
        '/'
    }
}

/// Two-arg port of `ntpath.join(path, path2)` (CPython), the exact call
/// shape `system_tool` performs.
#[cfg(windows)]
fn join_nt(path: &str, path2: &str) -> String {
    let sep = ntpath_sep(path);
    let is_sep = |c: char| c == '\\' || c == '/';
    let (mut result_drive, result_path) = split_drive(path);
    let mut result_path = result_path.to_string();
    let (p_drive, p_path) = split_drive(path2);
    if p_path.chars().next().is_some_and(is_sep) {
        // Second path is absolute.
        if !p_drive.is_empty() || result_drive.is_empty() {
            result_drive = p_drive;
        }
        result_path = p_path.to_string();
    } else if !p_drive.is_empty() && p_drive != result_drive {
        if p_drive.to_lowercase() != result_drive.to_lowercase() {
            // Different drives => ignore the first path entirely.
            result_drive = p_drive;
            result_path = p_path.to_string();
        } else {
            // Same drive in different case.
            result_drive = p_drive;
            append_relative(&mut result_path, p_path, sep);
        }
    } else {
        // Second path is relative to the first.
        append_relative(&mut result_path, p_path, sep);
    }
    // Add separator between drive and non-absolute path.
    if !result_path.is_empty()
        && !result_path.chars().next().is_some_and(is_sep)
        && !result_drive.is_empty()
        && !result_drive.ends_with(':')
    {
        format!("{result_drive}{sep}{result_path}")
    } else {
        format!("{result_drive}{result_path}")
    }
}

/// Relative append inside `ntpath.join`: insert `sep` when `path` does not
/// already end in a separator.
#[cfg(windows)]
fn append_relative(result_path: &mut String, p_path: &str, sep: char) {
    if !result_path.is_empty()
        && !matches!(result_path.chars().last(), Some(c) if c == '\\' || c == '/')
    {
        result_path.push(sep);
    }
    result_path.push_str(p_path);
}

/// Port of `ntpath.splitdrive` (CPython): split a pathname into drive/UNC
/// sharepoint and relative path; either part may be empty. Indices are
/// computed on the alt-sep-normalized copy and applied to the original, one
/// character per position, like upstream does.
#[cfg(windows)]
fn split_drive(p: &str) -> (&str, &str) {
    let chars: Vec<(usize, char)> = p.char_indices().collect();
    if chars.len() >= 2 {
        let norm: Vec<char> = chars
            .iter()
            .map(|&(_, c)| if c == '/' { '\\' } else { c })
            .collect();
        if norm[0] == '\\' && norm[1] == '\\' && norm.get(2) != Some(&'\\') {
            // UNC path: the sharepoint is everything up to the second
            // separator after the leading two.
            let index = norm[2..].iter().position(|&c| c == '\\').map(|i| i + 2);
            let Some(index) = index else {
                return ("", p);
            };
            let index2 = norm[index + 1..]
                .iter()
                .position(|&c| c == '\\')
                .map(|i| i + index + 1);
            let Some(index2) = index2 else {
                return (p, "");
            };
            let cut = chars[index2].0;
            return (&p[..cut], &p[cut..]);
        }
        if norm[1] == ':' {
            let cut = chars.get(2).map(|&(i, _)| i).unwrap_or(p.len());
            return (&p[..cut], &p[cut..]);
        }
    }
    ("", p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(windows))]
    #[test]
    fn off_windows_the_name_comes_back_unchanged() {
        for name in [
            "whoami",
            "WHOAMI",
            "whoami.exe",
            "/bin/whoami",
            "C:\\Windows\\whoami.exe",
            "",
        ] {
            assert_eq!(system_tool(name).unwrap(), name);
        }
    }

    #[cfg(windows)]
    #[test]
    fn system_tool_appends_the_normalized_name_to_the_system_directory() {
        let dir = system_directory().unwrap();
        let path = system_tool("WHOAMI").unwrap();
        // The name rides directly on the directory (or on its drive root).
        let rest = path.strip_prefix(dir).unwrap();
        assert!(rest == "\\whoami.exe" || rest == "whoami.exe");
        // Case and suffix normalize to the same copy of the tool.
        assert_eq!(path, system_tool("whoami.EXE").unwrap());
    }

    #[cfg(windows)]
    #[test]
    fn normalize_exe_lowercases_and_repins_the_exe_suffix_once() {
        assert_eq!(normalize_exe("WHOAMI"), "whoami.exe");
        assert_eq!(normalize_exe("whoami.exe"), "whoami.exe");
        assert_eq!(normalize_exe("Whoami.EXE"), "whoami.exe");
        // removesuffix removes at most one occurrence.
        assert_eq!(normalize_exe("a.exe.exe"), "a.exe.exe");
        assert_eq!(normalize_exe(".exe"), ".exe");
    }

    #[cfg(windows)]
    #[test]
    fn join_nt_bare_and_nested_names_append_under_the_directory() {
        assert_eq!(
            join_nt("C:\\Windows\\System32", "whoami.exe"),
            "C:\\Windows\\System32\\whoami.exe"
        );
        assert_eq!(
            join_nt("C:\\Windows\\System32", "sub\\whoami.exe"),
            "C:\\Windows\\System32\\sub\\whoami.exe"
        );
        assert_eq!(
            join_nt("C:\\Windows\\System32", ""),
            "C:\\Windows\\System32\\"
        );
    }

    #[cfg(windows)]
    #[test]
    fn join_nt_matches_ntpath_join_edge_cases() {
        // Root-anchored name re-roots under the same drive.
        assert_eq!(
            join_nt("C:\\Windows\\System32", "\\whoami.exe"),
            "C:\\whoami.exe"
        );
        // Same drive, absolute: joined relative to the first path.
        assert_eq!(
            join_nt("C:\\Windows\\System32", "C:\\evil\\whoami.exe"),
            "C:\\Windows\\System32\\evil\\whoami.exe"
        );
        // Same drive in a different case, drive-relative second path.
        assert_eq!(
            join_nt("C:\\Windows\\System32", "c:x\\whoami.exe"),
            "c:\\Windows\\System32\\x\\whoami.exe"
        );
        // Different drive, absolute: the first path is ignored entirely.
        assert_eq!(
            join_nt("C:\\Windows\\System32", "D:\\x\\whoami.exe"),
            "D:\\x\\whoami.exe"
        );
        // Different drive, drive-relative: drive plus bare relative path.
        assert_eq!(
            join_nt("C:\\Windows\\System32", "D:x\\whoami.exe"),
            "D:x\\whoami.exe"
        );
        // UNC sharepoint replaces the drive entirely.
        assert_eq!(
            join_nt("C:\\Windows\\System32", "\\\\srv\\share\\whoami.exe"),
            "\\\\srv\\share\\whoami.exe"
        );
        // Forward slashes are separators too; the first path's sep is `\\`.
        assert_eq!(
            join_nt("C:/Windows/System32", "whoami.exe"),
            "C:/Windows/System32\\whoami.exe"
        );
    }

    #[cfg(windows)]
    #[test]
    fn split_drive_matches_ntpath_splitdrive() {
        assert_eq!(split_drive("C:\\Windows"), ("C:", "\\Windows"));
        assert_eq!(split_drive("C:"), ("C:", ""));
        assert_eq!(split_drive("C"), ("", "C"));
        assert_eq!(split_drive(""), ("", ""));
        assert_eq!(split_drive("\\\\srv\\share\\x"), ("\\\\srv\\share", "\\x"));
        // No second separator after the share: the whole path is the share.
        assert_eq!(split_drive("\\\\srv\\share"), ("\\\\srv\\share", ""));
        // A lone `\\` (or a third leading sep) is not a UNC sharepoint.
        assert_eq!(split_drive("\\\\"), ("", "\\\\"));
        assert_eq!(split_drive("\\\\\\x"), ("", "\\\\\\x"));
    }
}
