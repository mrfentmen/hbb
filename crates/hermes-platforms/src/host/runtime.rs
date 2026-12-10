//! Cached runtime-environment predicates for WSL, containers, and Termux.
//!
//! 1:1 port of `hermes_platform/host/runtime.py` @ `a6d60ed`. Upstream has no
//! dedicated test module (`tests/hermes_platform/test_import_hygiene.py` only
//! imports the module), so the parity tests below are derived from the
//! module's observable behavior; environment-dependent inputs (proc paths,
//! env vars) are injected — proc paths through the path-taking private
//! probes, env answers through [`RuntimeInput`] values (the crate's source
//! reads no environment variables: the no-live-credentials audit, task 267).
//!
//! Intentional divergences from upstream:
//! - Python's module-global caches (`_wsl_detected`, `_container_detected`)
//!   become `OnceLock<bool>`: same process-lifetime caching, thread-safe.
//! - Upstream `_read_proc` catches only `OSError`, so a non-UTF-8 proc file
//!   would raise out of the container probe; `fs::read_to_string` validates
//!   UTF-8, so this port reads a non-UTF-8 file as an empty string instead of
//!   panicking. Never observable on real `/proc` content.
//! - `detect_wsl` is a named helper only because Rust has no inline
//!   monkeypatch point: upstream inlines the same open/read/catch-all inside
//!   `is_wsl`. The catch-all `Exception` maps to "any read error → false",
//!   including a missing or non-UTF-8 `/proc/version`.
//! - Upstream reads the environment inline (`getenv`); this port takes the
//!   env answers as an injected [`RuntimeInput`] — the caller reads them, the
//!   `HostSummaryInput` convention. `None` reads as the unset default, so the
//!   falsy/fall-through semantics are unchanged.

use std::path::Path;
use std::sync::OnceLock;

/// The environment answers the predicates read, injected at the call
/// boundary: this crate's source reads no environment variables (the
/// no-live-credentials audit, task 267), so the caller reads them — the
/// `HostSummaryInput` convention — and passes the fresh values in. `None`
/// reads as the unset default, exactly like upstream's `getenv` miss.
pub struct RuntimeInput<'a> {
    /// `TERMUX_VERSION`.
    pub termux_version: Option<&'a str>,
    /// `PREFIX`.
    pub prefix: Option<&'a str>,
    /// `KUBERNETES_SERVICE_HOST`.
    pub kubernetes_service_host: Option<&'a str>,
}

/// Return whether this process runs inside Termux.
///
/// Python: `bool(getenv("TERMUX_VERSION") or "com.termux/files/usr" in
/// PREFIX)` — an unset or empty `TERMUX_VERSION` is falsy and falls through
/// to the prefix marker check.
pub fn is_termux(input: &RuntimeInput<'_>) -> bool {
    let termux_version = input.termux_version.unwrap_or_default();
    let prefix = input.prefix.unwrap_or_default();
    !termux_version.is_empty() || prefix.contains("com.termux/files/usr")
}

static WSL_DETECTED: OnceLock<bool> = OnceLock::new();

/// Return whether this process runs inside WSL.
pub fn is_wsl() -> bool {
    *WSL_DETECTED.get_or_init(|| detect_wsl("/proc/version"))
}

/// Upstream inlines this read inside `is_wsl` and catches every `Exception`,
/// so any read failure (missing file, permission, non-UTF-8) reads as
/// "not WSL"; kept as a helper so tests can inject the path.
fn detect_wsl(path: &str) -> bool {
    match std::fs::read_to_string(path) {
        Ok(content) => content.to_lowercase().contains("microsoft"),
        Err(_) => false,
    }
}

static CONTAINER_DETECTED: OnceLock<bool> = OnceLock::new();

/// Return whether this process runs inside a container.
pub fn is_container(input: &RuntimeInput<'_>) -> bool {
    *CONTAINER_DETECTED.get_or_init(|| detect_container(input))
}

/// Upstream `_read_proc`: read a file as UTF-8, empty on failure.
fn read_proc(path: &str) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// Upstream `_proc_file_has_marker`.
fn proc_file_has_marker(path: &str, markers: &[&str]) -> bool {
    let content = read_proc(path);
    markers.iter().any(|marker| content.contains(marker))
}

/// Upstream `_detect_container`.
fn detect_container(input: &RuntimeInput<'_>) -> bool {
    let kubernetes_service_host = input.kubernetes_service_host.unwrap_or_default();
    if Path::new("/.dockerenv").exists()
        || Path::new("/run/.containerenv").exists()
        || !kubernetes_service_host.is_empty()
        || proc_file_has_marker(
            "/proc/1/cgroup",
            &[
                "docker",
                "podman",
                "/lxc/",
                "kubepods",
                "containerd",
                "crio",
            ],
        )
    {
        return true;
    }
    // Under cgroup v2, only the root mount identifies this process's container.
    // Scanning all mountinfo lines misclassifies hosts that run containers (#58135).
    root_mount_has_marker("/proc/self/mountinfo", &["kubepods", "containerd", "crio"])
}

/// Return whether the root mount contains any marker. Upstream
/// `_root_mount_has_marker`.
fn root_mount_has_marker(path: &str, markers: &[&str]) -> bool {
    read_proc(path)
        .lines()
        .filter(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            fields.len() >= 5 && fields[4] == "/"
        })
        .any(|line| markers.iter().any(|marker| line.contains(marker)))
}

#[cfg(test)]
mod tests {
    use super::{
        detect_container, detect_wsl, is_container, is_termux, is_wsl, proc_file_has_marker,
        read_proc, root_mount_has_marker, RuntimeInput,
    };
    use std::fs;
    use std::path::PathBuf;

    /// Fresh per-test temp directory; cleaned up by the caller. Tests use
    /// this instead of a tempfile dependency (no new dependencies allowed);
    /// `/tmp` is literal because the crate reads no environment variables
    /// (task 267), so the env-based temp dir is out. The probes are POSIX
    /// proc-file readers, so a POSIX `/tmp` is the honest assumption.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = PathBuf::from(format!("/tmp/hbb-runtime-{name}"));
        fs::create_dir_all(&dir).expect("create temp dir");
        dir
    }

    /// A `RuntimeInput` from the three env answers (`None` = unset): the
    /// caller would read them from the environment, so the cases below pin
    /// the same falsy/fall-through semantics against constructed inputs.
    fn input<'a>(
        termux_version: Option<&'a str>,
        prefix: Option<&'a str>,
        kubernetes_service_host: Option<&'a str>,
    ) -> RuntimeInput<'a> {
        RuntimeInput {
            termux_version,
            prefix,
            kubernetes_service_host,
        }
    }

    #[test]
    fn termux_env_cases() {
        assert!(
            !is_termux(&input(None, None, None)),
            "no env evidence: not termux"
        );
        assert!(
            is_termux(&input(Some("0.118"), None, None)),
            "TERMUX_VERSION set: termux"
        );
        assert!(
            !is_termux(&input(Some(""), None, None)),
            "empty TERMUX_VERSION is falsy"
        );
        assert!(
            is_termux(&input(
                Some(""),
                Some("/data/data/com.termux/files/usr"),
                None
            )),
            "empty TERMUX_VERSION falls through to the PREFIX marker"
        );
        assert!(
            is_termux(&input(None, Some("/data/data/com.termux/files/usr"), None)),
            "PREFIX marker alone: termux"
        );
        assert!(
            !is_termux(&input(None, Some("/usr"), None)),
            "plain prefix: not termux"
        );
    }

    #[test]
    fn wsl_probe_cases() {
        let dir = temp_dir("wsl");
        let path = dir.join("version");
        let p = path.to_str().unwrap();

        // Missing path: upstream catches every Exception around the read.
        assert!(
            !detect_wsl("/definitely/missing/hbb-proc-version"),
            "missing /proc/version: not WSL",
        );

        // Upstream checks `"microsoft" in content.lower()` — substring,
        // case-insensitive.
        fs::write(p, "Linux version 5.15.153.1-microsoft-standard-WSL2").unwrap();
        assert!(detect_wsl(p), "lowercase marker: WSL");

        fs::write(p, "LINUX VERSION ... MICROSOFT ...").unwrap();
        assert!(detect_wsl(p), "uppercase marker: WSL");

        fs::write(p, "Linux version 6.5.0-generic (gcc)").unwrap();
        assert!(!detect_wsl(p), "plain kernel: not WSL");

        // Non-UTF-8 content: upstream's catch-all Exception maps to false.
        fs::write(p, [0xffu8, 0xfeu8]).unwrap();
        assert!(!detect_wsl(p), "non-UTF-8: not WSL");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn proc_reader_cases() {
        let dir = temp_dir("proc");
        let path = dir.join("cgroup");
        let p = path.to_str().unwrap();

        fs::write(p, "12:pids:/podman/libpod-abc\n0::/\n11:rdma:/\n").unwrap();

        // Any-of semantics: "podman" present in the marker list.
        assert!(
            proc_file_has_marker(p, &["docker", "podman", "/lxc/"]),
            "podman cgroup: container marker",
        );
        // Substring match, not token match.
        assert!(
            proc_file_has_marker(p, &["/podman/libpod-abc"]),
            "markers are substrings"
        );
        assert!(
            !proc_file_has_marker(p, &["docker", "kubepods"]),
            "no listed marker: false"
        );

        // Missing file: upstream `_read_proc` returns "" on OSError.
        assert_eq!(read_proc("/definitely/missing/hbb"), "");
        assert!(
            !proc_file_has_marker("/definitely/missing/hbb", &["docker"]),
            "missing proc file: no marker",
        );

        // Non-UTF-8 content reads as empty (documented divergence).
        let raw = dir.join("raw");
        fs::write(&raw, [0xffu8]).unwrap();
        assert_eq!(read_proc(raw.to_str().unwrap()), "");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn root_mount_marker_cases() {
        let dir = temp_dir("mountinfo");
        let path = dir.join("mountinfo");
        let p = path.to_str().unwrap();

        // Only root-mount lines (5th field "/") count (#58135): non-root
        // mount lines carrying markers must not classify as a container.
        let content = [
            "1172 1166 0:98 / /proc rw,nosuid,nodev,noexec,relatime - proc proc",
            "1173 1166 0:99 / /kubepods rw,relatime - tmpfs tmpfs rw",
            "1174 1166 0:100 / /containerd rw,relatime - tmpfs tmpfs rw",
        ]
        .join("\n");
        fs::write(p, content).unwrap();
        assert!(
            !root_mount_has_marker(p, &["kubepods", "containerd", "crio"]),
            "markers only on non-root mounts: not a container",
        );

        let content = [
            "1172 1166 0:98 / /proc rw,nosuid,nodev,noexec,relatime - proc proc",
            "1166 1165 252:1 / / rw,relatime - overlay overlay rw,containerd",
        ]
        .join("\n");
        fs::write(p, content).unwrap();
        assert!(
            root_mount_has_marker(p, &["kubepods", "containerd", "crio"]),
            "root mount carries the marker: container",
        );

        // Short lines (< 5 fields) and lines whose 5th field is not "/" are
        // skipped; whitespace runs collapse like Python `str.split()`.
        let content = ["1 2 3:4 /", "9 8 7:6 a b c", "  1  2  0:0  crio  /proc  "].join("\n");
        fs::write(p, content).unwrap();
        assert!(
            !root_mount_has_marker(p, &["crio"]),
            "only the 5th field picks the root line",
        );

        fs::write(p, "1 2 0:0 kubepods /").unwrap();
        assert!(
            root_mount_has_marker(p, &["kubepods"]),
            "marker may sit anywhere on the root-mount line",
        );

        // Missing file: no root mount, no marker.
        assert!(
            !root_mount_has_marker("/definitely/missing/hbb", &["kubepods"]),
            "missing mountinfo: not a container",
        );

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn cached_predicates_match_a_fresh_probe() {
        // Process-lifetime caches: repeated calls return the first answer,
        // and it equals what the uncached probe computes now.
        assert_eq!(is_wsl(), is_wsl(), "is_wsl answer is cached");
        assert_eq!(
            is_wsl(),
            detect_wsl("/proc/version"),
            "is_wsl cache matches a fresh /proc/version probe",
        );
        assert_eq!(
            is_container(&input(None, None, None)),
            is_container(&input(None, None, None)),
            "is_container answer is cached"
        );
        assert_eq!(
            is_container(&input(None, None, None)),
            detect_container(&input(None, None, None)),
            "is_container cache matches a fresh probe",
        );
    }
}
