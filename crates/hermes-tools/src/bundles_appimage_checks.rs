//! AppImage acceptance checks for the packaged linux-x64 desktop.
//!
//! PARITY: `scripts/bundles/appimage_checks.py` @ a6d60ed (whole module, 318 lines).
//!
//! Acceptance worker for `scripts/ci/linux_x64_userland.sh`. Runs only inside
//! its offline sandbox: verifies the Type-2 AppImage magic plus SHA-256,
//! traces `exec` calls with `strace`, confines payload paths, selects the
//! pinned `llamacpp-*` engines, requires a real CPU completion over loopback,
//! and gates the desktop launch on the main-window receipt and gateway ready
//! line. Network isolation is probed with `ioctl` + `/proc/net`, mirroring
//! upstream order.
//!
//! DIVERGENCES:
//! - Python `ValueError` maps to [`AppImageError::Invalid`] with the same
//!   text; missing files map to [`AppImageError::Io`] (upstream
//!   `FileNotFoundError`), and the sandbox refusal maps to `Invalid` with the
//!   upstream `SystemExit` text.
//! - `fcntl` is always present on unix here; on non-unix
//!   [`sandbox_problem`] reports "running as root or unsupported platform".
//! - The inference self-exec (`sys.executable -I __file__ cpu-completion`)
//!   re-enters via `std::env::current_exe()` with `cpu-completion <engine>`;
//!   the CPU smoke model stays `/stories260K.gguf`.
//! - `select.select` + blocking read becomes `libc::select` + a 1-byte read.
//! - `pass_fds` becomes an inherited pipe fd (cleared `CLOEXEC`); the PID
//!   namespace still disposes the app, as upstream notes.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use regex::Regex;
use sha2::{Digest, Sha256};

/// Fail-closed acceptance failure. Text matches upstream `ValueError`.
#[derive(Debug, thiserror::Error)]
pub enum AppImageError {
    /// Upstream `ValueError` / `RuntimeError` / `SystemExit` text.
    #[error("{0}")]
    Invalid(String),
    /// Upstream `OSError` / `FileNotFoundError`.
    #[error("i/o failed: {0}")]
    Io(#[from] std::io::Error),
}

fn invalid(message: impl Into<String>) -> AppImageError {
    AppImageError::Invalid(message.into())
}

/// Packaged CPU smoke model digest required by [`cpu_completion`].
pub const CPU_SMOKE_MODEL_SHA256: &str =
    "270cba1bd5109f42d03350f60406024560464db173c0e387d91f0426d3bd256d";

/// `SIOCGIFFLAGS` ioctl number (upstream `_SIOCGIFFLAGS`).
pub const SIOCGIFFLAGS: u64 = 0x8913;
/// `SIOCGIFADDR` ioctl number (upstream `_SIOCGIFADDR`).
pub const SIOCGIFADDR: u64 = 0x8915;
/// `IFF_UP` flag (upstream `_IFF_UP`).
pub const IFF_UP: u16 = 0x1;
/// `IFF_LOOPBACK` flag (upstream `_IFF_LOOPBACK`).
pub const IFF_LOOPBACK: u16 = 0x8;

/// Upstream `_ENGINE_CHECK` executed with the packaged `storePython`.
pub const ENGINE_CHECK: &str = r#"import sys, site
from pathlib import Path
repo, site_dir, tools, *paths = sys.argv[1:]
sys.path[:0] = [repo, site_dir]
site.addsitedir(site_dir)
import pm
from pm import paths as pm_paths
from hermes_cli.local_runtime.binaries import installed_engine
if pm_paths.repo_root() != Path(repo) or pm_paths.store_root() != Path(tools) or pm.current_target() != 'linux-x64':
    raise SystemExit('PM did not resolve the packaged linux-x64 runtime')
for path in map(Path, paths):
    backend = path.parent.name.split('-')[1]
    engine = installed_engine('auto' if backend == 'cpu' else backend, allow_outdated=False)
    if engine is None or engine.backend != backend or engine.binary != path:
        raise SystemExit(f'packaged runtime did not select the pinned {backend} engine')
    reason = pm.get_package('llamacpp-' + backend).verify(path.parent, pm.current_target())
    if reason:
        raise SystemExit(f'{backend} failed its PM executable check: {reason}')
"#;

fn trace_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r#"^execve(?:at\(([^,]+), |\()"([^"\n]*)", (.*)"#).expect("trace regex")
    })
}

fn gpu_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"(?:^|/)llamacpp-(?:cuda|hip)-[^/]+(?:/|$)").expect("gpu regex")
    })
}

fn allowed_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| {
        Regex::new(r"/llamacpp-(?:cpu|vulkan)-[^/]+-linux-x64/llama-server$")
            .expect("allowed regex")
    })
}

fn version_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| Regex::new(r#"^\["[^"]*", "--version"\], "#).expect("version regex"))
}

fn parent_re() -> &'static Regex {
    static CELL: OnceLock<Regex> = OnceLock::new();
    CELL.get_or_init(|| Regex::new(r"<(/[^>]*)>$").expect("parent regex"))
}

/// PARITY: `check_image`. Verifies Type-2 x86-64 magic, then SHA-256.
pub fn check_image(image: &Path, sha256: &str) -> Result<(), AppImageError> {
    let bytes = std::fs::read(image)?;
    let magic_ok = bytes.len() >= 64
        && bytes[0] == 0x7f
        && bytes[1] == b'E'
        && bytes[2] == b'L'
        && bytes[3] == b'F'
        && bytes[4] == 0x02
        && bytes[5] == 0x01
        && bytes[8] == b'A'
        && bytes[9] == b'I'
        && bytes[10] == 0x02
        && bytes[18] == 0x3e
        && bytes[19] == 0x00;
    if !magic_ok {
        return Err(invalid("expected a packaged x86-64 type 2 AppImage"));
    }
    let mut digest = Sha256::new();
    digest.update(&bytes);
    let hex: String = digest.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if hex != sha256 {
        return Err(invalid("AppImage SHA-256 does not match the producer"));
    }
    Ok(())
}

/// PARITY: `trace_command`. Returns the `strace` prefix for a phase.
pub fn trace_command(directory: &Path, phase: &str) -> Vec<String> {
    vec![
        "/usr/bin/strace".to_owned(),
        "-I".to_owned(),
        "2".to_owned(),
        "-ff".to_owned(),
        "-yy".to_owned(),
        "-s".to_owned(),
        "4096".to_owned(),
        "-e".to_owned(),
        "trace=execve,execveat".to_owned(),
        "-o".to_owned(),
        directory.join(phase).to_string_lossy().into_owned(),
    ]
}

fn decode_backslashreplace(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else {
            out.push_str(&format!("\\x{b:02x}"));
        }
    }
    out
}

fn trace_files(directory: &Path, phase: &str) -> Result<Vec<PathBuf>, AppImageError> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(_) => {
            return Err(invalid(format!("{phase}: missing execution trace")));
        }
    };
    let mut out = Vec::new();
    let prefix = format!("{phase}.");
    for entry in entries {
        let entry = entry.map_err(AppImageError::from)?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with(&prefix) {
            let rest = &name[prefix.len()..];
            if rest.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                out.push(entry.path());
            }
        }
    }
    out.sort();
    Ok(out)
}

/// PARITY: `check_execs`. Requires observed traces, refuses `--no-sandbox`
/// and (on `floor`) GPU/unknown `llama-server` execs, and requires a
/// successful `--version` exec per required binary.
pub fn check_execs(
    directory: &Path,
    phase: &str,
    required: &BTreeSet<PathBuf>,
    floor: bool,
) -> Result<(), AppImageError> {
    let mut missing: BTreeSet<String> = required
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let mut observed = false;
    for trace in trace_files(directory, phase)? {
        let bytes = std::fs::read(&trace)?;
        let text = decode_backslashreplace(&bytes);
        for line in text.split('\n') {
            if !(line.starts_with("execve(") || line.starts_with("execveat(")) {
                continue;
            }
            let caps = trace_re().captures(line).ok_or_else(|| {
                invalid(format!("{phase}: unreadable execution trace"))
            })?;
            let fd = caps.get(1).map(|m| m.as_str());
            let mut exe = caps
                .get(2)
                .map(|m| m.as_str().to_owned())
                .unwrap_or_default();
            let rest = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            if let Some(fd) = fd {
                if !exe.starts_with('/') {
                    let parent = parent_re().captures(fd).ok_or_else(|| {
                        invalid(format!("{phase}: unresolved execveat in execution trace"))
                    })?;
                    let dir = parent.get(1).map(|m| m.as_str()).unwrap_or("");
                    exe = if exe.is_empty() {
                        dir.to_owned()
                    } else {
                        format!("{dir}/{exe}")
                    };
                }
            }
            observed = true;
            let head = rest.split_once("], ").map(|(a, _)| a).unwrap_or(rest);
            if head.contains("\"--no-sandbox\"") && rest.trim_end().ends_with(" = 0") {
                return Err(invalid(format!(
                    "{phase}: Chromium ran without its sandbox: {exe}"
                )));
            }
            let leaf_is_server =
                Path::new(&exe).file_name().is_some_and(|n| n == "llama-server");
            if floor && (gpu_re().is_match(&exe) || (leaf_is_server && !allowed_re().is_match(&exe)))
            {
                return Err(invalid(format!(
                    "{phase}: incompatible or unidentified engine execution: {exe}"
                )));
            }
            if version_re().is_match(rest) && rest.trim_end().ends_with(" = 0") {
                missing.remove(&exe);
            }
        }
    }
    if !observed {
        return Err(invalid(format!("{phase}: missing execution trace")));
    }
    if !missing.is_empty() {
        let list: Vec<String> = missing.into_iter().collect();
        return Err(invalid(format!(
            "{phase}: no successful --version exec for {}",
            list.join(", ")
        )));
    }
    Ok(())
}

/// PARITY: `contained`. Strictly resolves `root/relative`, refusing absolute
/// paths, escapes, and `root` itself.
pub fn contained(root: &Path, relative: &str) -> Result<PathBuf, AppImageError> {
    if Path::new(relative).is_absolute() {
        return Err(invalid("runtime path escapes the packaged payload"));
    }
    let resolved = std::fs::canonicalize(root.join(relative))?;
    if resolved.as_path() == root || !resolved.starts_with(root) {
        return Err(invalid("runtime path escapes the packaged payload"));
    }
    Ok(resolved)
}

/// One `facts.json` package row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageFact {
    /// Expected `linux-x64`.
    pub target: String,
    /// Pinned entry directory name.
    pub entry: String,
    /// Pinned version used in the entry name.
    pub version: String,
}

impl PackageFact {
    /// Build from a `facts.json` package value.
    pub fn from_value(value: &serde_json::Value) -> Option<Self> {
        Some(Self {
            target: value.get("target")?.as_str()?.to_owned(),
            entry: value.get("entry")?.as_str()?.to_owned(),
            version: value.get("version")?.as_str()?.to_owned(),
        })
    }
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// PARITY: `shipped_binary`. Validates the pinned fact, refuses redirected
/// entries, and requires an executable file.
pub fn shipped_binary(
    tools: &Path,
    facts: &BTreeMap<String, PackageFact>,
    name: &str,
    relative: &str,
) -> Result<PathBuf, AppImageError> {
    let row = facts
        .get(name)
        .ok_or_else(|| invalid(format!("invalid packaged {name} fact")))?;
    if row.target != "linux-x64" || row.entry != format!("{name}-{}-linux-x64", row.version) {
        return Err(invalid(format!("invalid packaged {name} fact")));
    }
    let entry = contained(tools, &row.entry)?;
    if entry != tools.join(&row.entry) {
        return Err(invalid(format!("redirected packaged {name} entry")));
    }
    let binary = contained(&entry, relative)?;
    if !is_executable(&binary) {
        return Err(invalid(format!("missing executable for packaged {name}")));
    }
    Ok(binary)
}

fn read_json_strip_bom(path: &Path) -> Result<serde_json::Value, AppImageError> {
    let bytes = std::fs::read(path)?;
    let slice: &[u8] = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        &bytes[3..]
    } else {
        &bytes
    };
    let mut text = String::from_utf8(slice.to_vec())
        .map_err(|e| invalid(format!("invalid manifest encoding: {e}")))?;
    if text.starts_with('\u{FEFF}') {
        text = text.trim_start_matches('\u{FEFF}').to_owned();
    }
    serde_json::from_str(&text).map_err(|e| invalid(format!("invalid manifest JSON: {e}")))
}

fn facts_from_value(value: &serde_json::Value) -> BTreeMap<String, PackageFact> {
    let mut out = BTreeMap::new();
    if let Some(packages) = value.get("packages").and_then(|v| v.as_object()) {
        for (k, v) in packages {
            if let Some(fact) = PackageFact::from_value(v) {
                out.insert(k.clone(), fact);
            }
        }
    }
    out
}

fn run_with_timeout(
    program: &Path,
    args: &[String],
    env_path: Option<&str>,
    timeout: Duration,
) -> Result<(), AppImageError> {
    let mut cmd = std::process::Command::new(program);
    cmd.args(args);
    cmd.stdout(std::process::Stdio::null());
    if let Some(path) = env_path {
        cmd.env("PATH", path);
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| invalid(format!("failed to spawn {}: {e}", program.display())))?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if status.success() {
                    return Ok(());
                }
                return Err(invalid(format!(
                    "{} exited with {status}",
                    program.display()
                )));
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(invalid(format!(
                        "{} timed out after {}s",
                        program.display(),
                        timeout.as_secs()
                    )));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(e) => return Err(AppImageError::from(e)),
        }
    }
}

fn run_traced(
    work: &Path,
    phase: &str,
    program: &Path,
    args: &[String],
    env_path: Option<&str>,
    timeout: Duration,
) -> Result<(), AppImageError> {
    let mut full = trace_command(work, phase);
    full.remove(0);
    full.push(program.to_string_lossy().into_owned());
    full.extend(args.iter().cloned());
    let strace = Path::new("/usr/bin/strace");
    // `full[0]` is now the first strace flag (`-I`); skip the removed binary.
    run_with_timeout(strace, &full, env_path, timeout)
}

/// PARITY: `check_payload`. Validates the manifest, runs the smoke/engines/
/// inference strace phases, and calls [`check_execs`] after each.
pub fn check_payload(work: &Path, payload: &Path, floor: bool) -> Result<(), AppImageError> {
    let manifest = read_json_strip_bom(&payload.join("manifest.json"))?;
    if manifest.get("target").and_then(|v| v.as_str()) != Some("linux-x64") {
        return Err(invalid("AppImage does not contain a linux-x64 payload"));
    }
    let runtime = manifest
        .get("runtime")
        .and_then(|v| v.as_object())
        .ok_or_else(|| invalid("AppImage does not contain a linux-x64 payload"))?;
    let get = |key: &str| {
        runtime
            .get(key)
            .and_then(|v| v.as_str())
            .ok_or_else(|| invalid(format!("invalid payload runtime key: {key}")))
    };
    let python_s = get("storePython")?;
    let repo_s = get("repoDir")?;
    let site_s = get("sitePackages")?;
    let tools_s = get("toolsDir")?;
    let python = contained(payload, python_s)?;
    let repo = contained(payload, repo_s)?;
    let site = contained(payload, site_s)?;
    let tools = contained(payload, tools_s)?;
    let facts_value = read_json_strip_bom(&tools.join("facts.json"))?;
    let packages = facts_value
        .get("packages")
        .cloned()
        .unwrap_or(serde_json::Value::Null);
    let facts = facts_from_value(&serde_json::json!({ "packages": packages }));
    let mut engines = BTreeMap::new();
    for key in ["cpu", "cuda", "hip"] {
        let binary = shipped_binary(&tools, &facts, &format!("llamacpp-{key}"), "llama-server")?;
        engines.insert(key.to_owned(), binary);
    }
    if floor {
        let node = shipped_binary(&tools, &facts, "node", "bin/node")?;
        let node_dir = node
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        let path_var = std::env::var("PATH").unwrap_or_default();
        let smoke_args = vec![
            "/smoke-payload.sh".to_owned(),
            payload.to_string_lossy().into_owned(),
        ];
        let smoke_path = format!("{node_dir}:{path_var}");
        run_traced(
            work,
            "smoke",
            Path::new("bash"),
            &smoke_args,
            Some(smoke_path.as_str()),
            Duration::from_secs(780),
        )?;
        check_execs(work, "smoke", &BTreeSet::new(), true)?;
    }
    let selected: Vec<String> = if floor {
        vec![engines["cpu"].to_string_lossy().into_owned()]
    } else {
        vec![
            engines["cuda"].to_string_lossy().into_owned(),
            engines["hip"].to_string_lossy().into_owned(),
        ]
    };
    let mut engine_args = vec![
        "-I".to_owned(),
        "-B".to_owned(),
        "-S".to_owned(),
        "-c".to_owned(),
        ENGINE_CHECK.to_owned(),
        repo.to_string_lossy().into_owned(),
        site.to_string_lossy().into_owned(),
        tools.to_string_lossy().into_owned(),
    ];
    engine_args.extend(selected.clone());
    run_traced(
        work,
        "engines",
        &python,
        &engine_args,
        None,
        Duration::from_secs(180),
    )?;
    let required: BTreeSet<PathBuf> = if floor {
        BTreeSet::from([engines["cpu"].clone()])
    } else {
        BTreeSet::from([engines["cuda"].clone(), engines["hip"].clone()])
    };
    check_execs(work, "engines", &required, floor)?;
    if floor {
        let current = std::env::current_exe()?;
        let inference_args = vec![
            "cpu-completion".to_owned(),
            engines["cpu"].to_string_lossy().into_owned(),
        ];
        run_traced(
            work,
            "inference",
            &current,
            &inference_args,
            None,
            Duration::from_secs(90),
        )?;
        check_execs(work, "inference", &BTreeSet::new(), true)?;
    }
    Ok(())
}

/// PARITY: `cpu_completion`. Requires the pinned smoke digest, starts the
/// selected CPU server, and requires a 3-token loopback completion.
pub fn cpu_completion(server: &Path, model: &Path) -> Result<(), AppImageError> {
    let bytes = std::fs::read(model)?;
    let mut digest = Sha256::new();
    digest.update(&bytes);
    let hex: String = digest.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if hex != CPU_SMOKE_MODEL_SHA256 {
        return Err(invalid("wrong CPU smoke model digest"));
    }
    let mut child = std::process::Command::new(server)
        .arg("-m")
        .arg(model)
        .arg("--host")
        .arg("127.0.0.1")
        .arg("--port")
        .arg("18080")
        .arg("--n-gpu-layers")
        .arg("0")
        .arg("--threads")
        .arg("1")
        .arg("--ctx-size")
        .arg("128")
        .arg("--parallel")
        .arg("1")
        .current_dir(server.parent().unwrap_or_else(|| Path::new(".")))
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| invalid(format!("failed to start CPU server: {e}")))?;
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| invalid(format!("http client failed: {e}")))?;
    let deadline = Instant::now() + Duration::from_secs(45);
    let mut ready = false;
    while child.try_wait().map_err(AppImageError::from)?.is_none() && Instant::now() < deadline {
        match client.get("http://127.0.0.1:18080/health").send() {
            Ok(resp) => {
                if let Ok(body) = resp.json::<serde_json::Value>() {
                    if body.get("status").and_then(|v| v.as_str()) == Some("ok") {
                        ready = true;
                        break;
                    }
                }
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(150));
            }
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    if !ready {
        let exit = child.try_wait().map_err(AppImageError::from)?;
        let _ = child.kill();
        let _ = child.wait();
        return Err(invalid(format!(
            "packaged CPU server never became ready (exit={exit:?})"
        )));
    }
    let body = serde_json::json!({
        "prompt": "Once upon a time",
        "n_predict": 3,
        "temperature": 0,
        "ignore_eos": true
    });
    let reply: serde_json::Value = client
        .post("http://127.0.0.1:18080/completion")
        .json(&body)
        .send()
        .map_err(|e| invalid(format!("completion request failed: {e}")))?
        .json()
        .map_err(|e| invalid(format!("invalid completion reply: {e}")))?;
    let ok = reply.get("tokens_predicted").and_then(|v| v.as_u64()) == Some(3)
        && reply.get("content").and_then(|v| v.as_str()).is_some_and(|s| !s.is_empty());
    let _ = child.kill();
    let _ = child.wait();
    if !ok {
        return Err(invalid("packaged CPU engine did not generate a completion"));
    }
    println!("Offline CPU completion: 3 tokens from the packaged engine");
    Ok(())
}

/// PARITY: `wait_window`. Waits up to `timeout_secs` for one `r` byte.
#[cfg(unix)]
pub fn wait_window(ready: &mut std::fs::File, timeout_secs: f64) -> Result<(), AppImageError> {
    use std::os::fd::AsRawFd;
    let fd = ready.as_raw_fd();
    let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
    unsafe {
        libc::FD_ZERO(&mut set);
        libc::FD_SET(fd, &mut set);
    }
    let secs = timeout_secs.max(0.0).floor() as libc::time_t;
    let usecs = ((timeout_secs.max(0.0) - secs as f64) * 1_000_000.0) as libc::suseconds_t;
    let mut tv = libc::timeval {
        tv_sec: secs,
        tv_usec: usecs,
    };
    let ret = unsafe {
        libc::select(
            fd + 1,
            &mut set,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut tv,
        )
    };
    if ret <= 0 {
        return Err(invalid("desktop did not signal main window reveal"));
    }
    let mut byte = [0u8; 1];
    let n = std::io::Read::read(ready, &mut byte).map_err(AppImageError::from)?;
    if n != 1 || byte[0] != b'r' {
        return Err(invalid("desktop did not signal main window reveal"));
    }
    Ok(())
}

/// Non-unix fallback: the desktop sandbox never runs here.
#[cfg(not(unix))]
pub fn wait_window(
    _ready: &mut std::fs::File,
    _timeout_secs: f64,
) -> Result<(), AppImageError> {
    Err(invalid("running as root or unsupported platform"))
}

fn run_unshare_check() -> Result<(), AppImageError> {
    let status = std::process::Command::new("unshare")
        .args(["-Ur", "true"])
        .stderr(std::process::Stdio::null())
        .status()
        .map_err(AppImageError::from)?;
    if status.success() {
        Ok(())
    } else {
        Err(invalid(
            "this container refuses the user namespace Chromium's sandbox needs",
        ))
    }
}

/// PARITY: `check_desktop`. Launches the AppImage, waits for the ready fd and
/// the gateway ready line, then checks the desktop strace.
#[cfg(unix)]
pub fn check_desktop(work: &Path, image: &Path) -> Result<(), AppImageError> {
    run_unshare_check()?;
    let mut fds = [0 as libc::c_int; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return Err(AppImageError::from(std::io::Error::last_os_error()));
    }
    // Clear CLOEXEC so the child inherits the write end at the same number.
    unsafe {
        libc::fcntl(fds[0], libc::F_SETFD, 0);
        libc::fcntl(fds[1], libc::F_SETFD, 0);
    }
    let trace = trace_command(work, "desktop");
    let mut cmd = std::process::Command::new(&trace[0]);
    cmd.args(&trace[1..]);
    cmd.arg(image);
    cmd.args(["--appimage-extract-and-run", "--disable-setuid-sandbox"]);
    cmd.env("HERMES_DESKTOP_READY_FD", fds[1].to_string());
    cmd.stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    let mut child = cmd.spawn().map_err(AppImageError::from)?;
    // Parent no longer writes: close our copy after spawn so EOF is visible.
    unsafe {
        libc::close(fds[1]);
    }
    let mut ready_file: std::fs::File =
        unsafe { std::os::fd::FromRawFd::from_raw_fd(fds[0]) };
    let wait_result = wait_window(&mut ready_file, 240.0);
    if wait_result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
        return wait_result;
    }
    let home = std::env::var("HERMES_HOME")
        .map_err(|_| invalid("desktop did not report a ready local gateway"))?;
    let log = Path::new(&home).join("logs").join("desktop.log");
    let deadline = Instant::now() + Duration::from_secs(180);
    loop {
        let ready_line = std::fs::read(&log)
            .map(|b| {
                String::from_utf8_lossy(&b).contains("[backend] Hermes gateway is ready")
            })
            .unwrap_or(false);
        if ready_line {
            break;
        }
        match child.try_wait().map_err(AppImageError::from)? {
            Some(_) => {
                let _ = child.wait();
                return Err(invalid("desktop did not report a ready local gateway"));
            }
            None => {}
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Err(invalid("desktop did not report a ready local gateway"));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let _ = child.kill();
    let status = child.wait().map_err(AppImageError::from)?;
    let _ = status;
    check_execs(work, "desktop", &BTreeSet::new(), true)
}

/// Non-unix fallback: the desktop sandbox never runs here.
#[cfg(not(unix))]
pub fn check_desktop(_work: &Path, _image: &Path) -> Result<(), AppImageError> {
    Err(invalid(
        "running as root or unsupported platform",
    ))
}

/// PARITY: `_ifreq`. Packs a 40-byte `ifreq` (16s24x) for `ioctl`.
pub fn ifreq(name: &str) -> Result<[u8; 40], AppImageError> {
    if name.is_empty() || name.len() > 15 || !name.is_ascii() {
        return Err(invalid(format!("invalid interface name: '{name}'")));
    }
    let mut buf = [0u8; 40];
    buf[..name.len()].copy_from_slice(name.as_bytes());
    Ok(buf)
}

#[repr(C)]
#[cfg(unix)]
struct IfReqFlags {
    name: [libc::c_char; 16],
    flags: u16,
    _pad: [u8; 22],
}

/// PARITY: `_iface_flags` via `SIOCGIFFLAGS`.
#[cfg(unix)]
pub fn iface_flags(sock_fd: i32, name: &str) -> Result<u16, std::io::Error> {
    let packed = ifreq(name).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
    let mut req: IfReqFlags = unsafe { std::mem::zeroed() };
    for (i, b) in packed[..16].iter().enumerate() {
        req.name[i] = *b as libc::c_char;
    }
    let ret = unsafe { libc::ioctl(sock_fd, SIOCGIFFLAGS as _, &mut req) };
    if ret != 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(req.flags)
}

/// PARITY: `_iface_flags` via `SIOCGIFFLAGS` (non-unix: unavailable).
#[cfg(not(unix))]
pub fn iface_flags(_sock_fd: i32, _name: &str) -> Result<u16, std::io::Error> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "fcntl is unavailable",
    ))
}

/// PARITY: `_iface_has_ipv4` via `SIOCGIFADDR`; `EADDRNOTAVAIL` is `false`.
#[cfg(unix)]
pub fn iface_has_ipv4(sock_fd: i32, name: &str) -> Result<bool, std::io::Error> {
    let packed = ifreq(name).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidInput, e.to_string()))?;
    let mut req: IfReqFlags = unsafe { std::mem::zeroed() };
    for (i, b) in packed[..16].iter().enumerate() {
        req.name[i] = *b as libc::c_char;
    }
    let ret = unsafe { libc::ioctl(sock_fd, SIOCGIFADDR as _, &mut req) };
    if ret != 0 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(libc::EADDRNOTAVAIL) {
            return Ok(false);
        }
        return Err(err);
    }
    Ok(true)
}

/// PARITY: `_iface_has_ipv4` (non-unix: unavailable).
#[cfg(not(unix))]
pub fn iface_has_ipv4(_sock_fd: i32, _name: &str) -> Result<bool, std::io::Error> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "fcntl is unavailable",
    ))
}

/// PARITY: `_ipv6_available`.
#[cfg(unix)]
pub fn ipv6_available() -> bool {
    unsafe {
        let fd = libc::socket(libc::AF_INET6, libc::SOCK_DGRAM, 0);
        if fd < 0 {
            return false;
        }
        libc::close(fd);
        true
    }
}

/// PARITY: `_ipv6_available` (non-unix: no IPv6 probe).
#[cfg(not(unix))]
pub fn ipv6_available() -> bool {
    false
}

/// PARITY: `_proc_net_ifaces`.
pub fn proc_net_ifaces(
    path: &Path,
    column: usize,
    skip_header: bool,
) -> Result<BTreeSet<String>, AppImageError> {
    let bytes = std::fs::read(path)?;
    let text = String::from_utf8(bytes).map_err(|e| invalid(format!("cannot verify network isolation: {e}")))?;
    let mut lines = text.splitlines();
    if skip_header {
        lines.next();
    }
    let mut out = BTreeSet::new();
    for line in lines {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() > column {
            out.insert(fields[column].to_owned());
        }
    }
    Ok(out)
}

/// Pure message selection for [`non_loopback_problem`], mirroring upstream
/// order so tests can pin every branch without `ioctl` mocks.
pub fn classify_non_loopback(
    active: &[String],
    addressed_v4: &[String],
    routed_v4: &[String],
    ipv6_on: bool,
    addressed_v6: &[String],
    routed_v6: &[String],
) -> Option<String> {
    if !active.is_empty() {
        return Some(format!("non-loopback interfaces are up: {}", active.join(", ")));
    }
    if !addressed_v4.is_empty() {
        return Some(format!(
            "non-loopback interfaces have IPv4 addresses: {}",
            addressed_v4.join(", ")
        ));
    }
    if !routed_v4.is_empty() {
        return Some(format!("non-loopback IPv4 routes: {}", routed_v4.join(", ")));
    }
    if ipv6_on {
        if !addressed_v6.is_empty() {
            return Some(format!(
                "non-loopback interfaces have IPv6 addresses: {}",
                addressed_v6.join(", ")
            ));
        }
        if !routed_v6.is_empty() {
            return Some(format!(
                "non-loopback IPv6 routes: {}",
                routed_v6.join(", ")
            ));
        }
    }
    None
}

/// PARITY: `_non_loopback_problem`. Down, unaddressed tunnel fallbacks
/// (`tunl0`, `sit0`, ...) are allowed, exactly like upstream.
#[cfg(unix)]
pub fn non_loopback_problem(
    sock_fd: i32,
    extra: &[String],
    proc_net: &Path,
) -> Result<Option<String>, AppImageError> {
    let mut active = Vec::new();
    for name in extra {
        let flags = iface_flags(sock_fd, name)?;
        if flags & IFF_UP != 0 {
            active.push(name.clone());
        }
    }
    if !active.is_empty() {
        return Ok(Some(format!(
            "non-loopback interfaces are up: {}",
            active.join(", ")
        )));
    }
    let mut addressed_v4 = Vec::new();
    for name in extra {
        if iface_has_ipv4(sock_fd, name)? {
            addressed_v4.push(name.clone());
        }
    }
    if !addressed_v4.is_empty() {
        return Ok(Some(format!(
            "non-loopback interfaces have IPv4 addresses: {}",
            addressed_v4.join(", ")
        )));
    }
    let extra_set: BTreeSet<String> = extra.iter().cloned().collect();
    let routed_v4: Vec<String> = proc_net_ifaces(&proc_net.join("route"), 0, true)?
        .intersection(&extra_set)
        .cloned()
        .collect();
    let routed_v4_sorted: Vec<String> = {
        let mut v = routed_v4;
        v.sort();
        v
    };
    if !routed_v4_sorted.is_empty() {
        return Ok(Some(format!(
            "non-loopback IPv4 routes: {}",
            routed_v4_sorted.join(", ")
        )));
    }
    if ipv6_available() {
        let addressed_v6: Vec<String> = proc_net_ifaces(&proc_net.join("if_inet6"), 5, false)?
            .intersection(&extra_set)
            .cloned()
            .collect();
        let mut addressed_sorted = addressed_v6;
        addressed_sorted.sort();
        if !addressed_sorted.is_empty() {
            return Ok(Some(format!(
                "non-loopback interfaces have IPv6 addresses: {}",
                addressed_sorted.join(", ")
            )));
        }
        let routed_v6: Vec<String> = proc_net_ifaces(&proc_net.join("ipv6_route"), 9, false)?
            .intersection(&extra_set)
            .cloned()
            .collect();
        let mut routed_sorted = routed_v6;
        routed_sorted.sort();
        if !routed_sorted.is_empty() {
            return Ok(Some(format!(
                "non-loopback IPv6 routes: {}",
                routed_sorted.join(", ")
            )));
        }
    }
    Ok(None)
}

/// Non-unix fallback: isolation cannot be verified here.
#[cfg(not(unix))]
pub fn non_loopback_problem(
    _sock_fd: i32,
    _extra: &[String],
    _proc_net: &Path,
) -> Result<Option<String>, AppImageError> {
    Err(invalid("cannot verify network isolation: unsupported platform"))
}

#[cfg(unix)]
fn interface_names() -> Result<Vec<String>, std::io::Error> {
    unsafe {
        let head = libc::if_nameindex();
        if head.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let mut out = Vec::new();
        let mut cursor = head;
        while (*cursor).if_index != 0 {
            if !(*cursor).if_name.is_null() {
                let cstr = std::ffi::CStr::from_ptr((*cursor).if_name);
                out.push(cstr.to_string_lossy().into_owned());
            }
            cursor = cursor.add(1);
        }
        libc::if_freenameindex(head);
        Ok(out)
    }
}

fn python_list_repr(names: &BTreeSet<String>) -> String {
    let mut sorted: Vec<&String> = names.iter().collect();
    sorted.sort();
    let inner: Vec<String> = sorted.iter().map(|n| format!("'{n}'")).collect();
    format!("[{}]", inner.join(", "))
}

/// PARITY: `_sandbox_problem`.
pub fn sandbox_problem(proc_net: &Path) -> Option<String> {
    #[cfg(not(unix))]
    {
        let _ = proc_net;
        return Some("running as root or unsupported platform".to_owned());
    }
    #[cfg(unix)]
    {
        let euid = unsafe { libc::geteuid() };
        if euid == 0 {
            return Some("running as root or unsupported platform".to_owned());
        }
        let outcome: Result<Option<String>, String> = (|| {
            let names_list = interface_names().map_err(|e| format!("cannot verify network isolation: {e}"))?;
            let names: BTreeSet<String> = names_list.into_iter().collect();
            if !names.contains("lo") {
                return Ok(Some(format!("missing loopback interface ({})", python_list_repr(&names))));
            }
            let sock = unsafe { libc::socket(libc::AF_INET, libc::SOCK_DGRAM, 0) };
            if sock < 0 {
                return Err(format!(
                    "cannot verify network isolation: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let result: Result<Option<String>, String> = (|| {
                let lo_flags = iface_flags(sock, "lo")
                    .map_err(|e| format!("cannot verify network isolation: {e}"))?;
                if lo_flags & IFF_UP == 0 || lo_flags & IFF_LOOPBACK == 0 {
                    return Ok(Some(format!("loopback interface is not up (flags=0x{lo_flags:x})")));
                }
                let mut extra: Vec<String> = names.iter().filter(|n| *n != "lo").cloned().collect();
                extra.sort();
                if extra.is_empty() {
                    return Ok(None);
                }
                match non_loopback_problem(sock, &extra, proc_net) {
                    Ok(problem) => Ok(problem),
                    Err(AppImageError::Invalid(msg)) => Err(format!("cannot verify network isolation: {msg}")),
                    Err(AppImageError::Io(e)) => Err(format!("cannot verify network isolation: {e}")),
                }
            })();
            unsafe {
                libc::close(sock);
            }
            result
        })();
        match outcome {
            Ok(problem) => problem,
            Err(msg) => Some(msg),
        }
    }
}

/// PARITY: `main`. Refuses to run outside the offline non-root sandbox,
/// then verifies the image, extracts it, checks the payload, and (on
/// 22.04) the desktop.
pub fn main(ubuntu: &str, sha256: &str, image: &Path) -> Result<(), AppImageError> {
    if let Some(problem) = sandbox_problem(Path::new("/proc/self/net")) {
        return Err(invalid(format!(
            "refusing to run outside the offline non-root sandbox ({problem})"
        )));
    }
    let work = std::env::current_dir()?;
    check_image(image, sha256)?;
    let status = std::process::Command::new(image)
        .arg("--appimage-extract")
        .stdout(std::process::Stdio::null())
        .status()
        .map_err(AppImageError::from)?;
    if !status.success() {
        return Err(invalid(format!("{image:?} --appimage-extract failed")));
    }
    let root = work.join("squashfs-root");
    let payload = contained(&root, "resources/agent-payload")?;
    check_payload(&work, &payload, ubuntu == "22.04")?;
    if ubuntu == "22.04" {
        std::fs::remove_dir_all(&root)?;
        check_desktop(&work, image)?;
    }
    Ok(())
}
