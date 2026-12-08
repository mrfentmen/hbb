//! DMG detach-failure diagnostics, ported from
//! `scripts/bundles/dmgbuild_diagnostics.py` @ a6d60ed (100 LOC).
//!
//! Observes the supplier `hdiutil` call contract: attach successes are
//! recorded, detach/unmount failures trigger a read-only `lsof` snapshot
//! before any retry or cleanup. Diagnostics never change the native result
//! and never stop processes.
//!
//! The subprocess runner is an injected seam (`RunDiagnostics`) so tests can
//! replay the upstream contract without spawning `sudo`/`lsof`; the default
//! runner shells nothing and uses `argv` directly with a 15s cap.

use std::collections::HashMap;
use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long a single diagnostic probe may run (upstream `timeout=15`).
pub const DIAGNOSTIC_TIMEOUT_SECS: u64 = 15;

/// One `system-entities` entry from a successful attach.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SystemEntity {
    pub dev_entry: Option<String>,
    pub mount_point: Option<String>,
}

/// Attachment snapshot recorded on `attach` success.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Attachment {
    pub image: Option<String>,
    pub entities: Vec<SystemEntity>,
}

/// Attach payload carried by a successful `hdiutil attach`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachInfo {
    pub system_entities: Vec<SystemEntity>,
}

/// `hdiutil` output: free text, or the attach plist dict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HdiutilOutput {
    Text(String),
    Attach(AttachInfo),
}

/// Outcome of one diagnostic probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeOutput {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

/// Failure modes of a diagnostic probe (upstream `except` arms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    TimedOut {
        stdout: Option<String>,
        stderr: Option<String>,
    },
    Unavailable(String),
}

/// Runner seam: `argv` executed with stdin DEVNULL, output captured,
/// capped at [`DIAGNOSTIC_TIMEOUT_SECS`].
pub trait RunDiagnostics {
    fn run(&mut self, argv: &[String], timeout_secs: u64) -> Result<ProbeOutput, ProbeError>;
}

/// Default runner: real `Command`, no shell string, DEVNULL stdin.
pub struct RealRunner;

impl RunDiagnostics for RealRunner {
    fn run(&mut self, argv: &[String], timeout_secs: u64) -> Result<ProbeOutput, ProbeError> {
        run_command(argv, timeout_secs)
    }
}

fn run_command(argv: &[String], timeout_secs: u64) -> Result<ProbeOutput, ProbeError> {
    if argv.is_empty() {
        return Err(ProbeError::Unavailable("empty command".to_string()));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let argv = argv.to_vec();
    std::thread::spawn(move || {
        let result = Command::new(&argv[0])
            .args(&argv[1..])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output();
        let _ = tx.send(result);
    });
    match rx.recv_timeout(Duration::from_secs(timeout_secs)) {
        Err(_) => Err(ProbeError::TimedOut {
            stdout: None,
            stderr: None,
        }),
        Ok(Err(e)) => Err(ProbeError::Unavailable(e.to_string())),
        Ok(Ok(output)) => Ok(ProbeOutput {
            returncode: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        }),
    }
}

/// Deduped mount points, first-seen order (upstream `dict.fromkeys`).
pub fn dedup_mounts(entities: &[SystemEntity]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for entity in entities {
        if let Some(mount) = entity.mount_point.as_deref() {
            if !mount.is_empty() && seen.insert(mount.to_string()) {
                out.push(mount.to_string());
            }
        }
    }
    out
}

/// `[target, *dev-entries]`, deduped, first-seen order.
pub fn collect_devices(target: &str, entities: &[SystemEntity]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for device in std::iter::once(target.to_string()).chain(
        entities
            .iter()
            .filter_map(|entity| entity.dev_entry.clone()),
    ) {
        if !device.is_empty() && seen.insert(device.clone()) {
            out.push(device);
        }
    }
    out
}

/// Upstream raw-device mapping: `/dev/diskX...` -> `/dev/rdiskX...`.
pub fn raw_device_for(device: &str) -> Option<String> {
    device
        .strip_prefix("/dev/disk")
        .map(|rest| format!("/dev/rdisk{rest}"))
}

/// Log one line with the upstream `[dmg-detach]` prefix.
fn log_detach(log: &mut dyn FnMut(String), text: &str) {
    log(format!("[dmg-detach] {text}"));
}

/// Probe `argv`, logging the command, output, and exit status.
fn invoke(
    runner: &mut dyn RunDiagnostics,
    argv: Vec<String>,
    log: &mut dyn FnMut(String),
) -> Option<ProbeOutput> {
    log_detach(
        log,
        &format!(
            "command: {}",
            serde_json::to_string(&argv).unwrap_or_else(|_| "[]".to_string())
        ),
    );
    match runner.run(&argv, DIAGNOSTIC_TIMEOUT_SECS) {
        Err(ProbeError::TimedOut { stdout, stderr }) => {
            for partial in [stdout, stderr].into_iter().flatten() {
                if !partial.is_empty() {
                    log_detach(log, partial.trim_end());
                }
            }
            log_detach(
                log,
                "diagnostic timed out after 15s. Snapshot is incomplete.",
            );
            None
        }
        Err(ProbeError::Unavailable(error)) => {
            log_detach(log, &format!("diagnostic unavailable: {error}"));
            None
        }
        Ok(result) => {
            if !result.stdout.is_empty() {
                log_detach(log, result.stdout.trim_end());
            }
            if !result.stderr.is_empty() {
                log_detach(log, result.stderr.trim_end());
            }
            log_detach(
                log,
                &format!("diagnostic exit status: {}", result.returncode),
            );
            Some(result)
        }
    }
}

/// Read-only open-handle snapshot after a failed detach.
///
/// Mirrors `report_detach_failure`: logs the failure, probes `sudo -n true`
/// for the privilege prefix, then runs one `lsof` filesystem query per mount
/// and one file query over the image, devices, and raw devices.
pub fn report_detach_failure(
    target: &str,
    attachment: Option<&Attachment>,
    output: &str,
    runner: &mut dyn RunDiagnostics,
    log: &mut dyn FnMut(String),
) {
    log_detach(log, &format!("detach failed for {target}: {output}"));
    log_detach(
        log,
        "Open-handle snapshot before dmgbuild retries or cleanup. No processes are stopped.",
    );
    let elevated = invoke(
        runner,
        vec![
            "/usr/bin/sudo".to_string(),
            "-n".to_string(),
            "/usr/bin/true".to_string(),
        ],
        log,
    );
    let mut prefix = Vec::new();
    let elevated_ok = match elevated {
        Some(result) => result.returncode == 0,
        None => false,
    };
    if elevated_ok {
        prefix.push("/usr/bin/sudo".to_string());
        prefix.push("-n".to_string());
    }
    if prefix.is_empty() {
        log_detach(
            log,
            "Using an unprivileged snapshot; system-process handles may be hidden.",
        );
    }
    let entities: &[SystemEntity] = attachment.map(|a| a.entities.as_slice()).unwrap_or(&[]);
    let mounts = dedup_mounts(entities);
    let devices = collect_devices(target, entities);
    let mut raw_devices = Vec::new();
    for device in &devices {
        if let Some(raw) = raw_device_for(device) {
            if !devices.contains(&raw) && !raw_devices.contains(&raw) {
                raw_devices.push(raw);
            }
        }
    }
    let image = attachment.and_then(|a| a.image.clone());
    let attachment_value = serde_json::json!({
        "image": image.clone(),
        "entities": entities.iter().map(|entity| {
            let mut map = serde_json::Map::new();
            if let Some(dev) = entity.dev_entry.as_deref() {
                map.insert("dev-entry".to_string(), serde_json::Value::String(dev.to_string()));
            }
            if let Some(mount) = entity.mount_point.as_deref() {
                map.insert("mount-point".to_string(), serde_json::Value::String(mount.to_string()));
            }
            serde_json::Value::Object(map)
        }).collect::<Vec<_>>(),
    });
    log_detach(
        log,
        &format!(
            "attachment: {}",
            serde_json::to_string(&attachment_value).unwrap_or_else(|_| "{}".to_string())
        ),
    );
    let mut base = prefix;
    base.extend(
        [
            "/usr/sbin/lsof",
            "-nP",
            "+c",
            "0",
            "-R",
        ]
        .iter()
        .map(|s| s.to_string()),
    );
    for mount in &mounts {
        // Select the filesystem, not a recursive stat of every bundled file.
        let mut argv = base.clone();
        argv.extend(["+f".to_string(), "--".to_string(), mount.clone()]);
        invoke(runner, argv, log);
    }
    let mut argv = base;
    argv.extend(["-f".to_string(), "--".to_string()]);
    if let Some(image) = image {
        argv.push(image);
    }
    argv.extend(devices);
    argv.extend(raw_devices);
    invoke(runner, argv, log);
    log_detach(
        log,
        "End of handle snapshot. Errors or empty output do not prove the absence of holders.",
    );
}

/// Pick the detach target: last arg not starting with `-`, else "".
pub fn select_detach_target<'a>(args: &'a [String]) -> &'a str {
    for arg in args.iter().rev() {
        if !arg.starts_with('-') {
            return arg;
        }
    }
    ""
}

/// Native `hdiutil` seam: `(exit status, output)` for `(command, args)`.
pub trait NativeHdiutil {
    fn call(&mut self, command: &str, args: &[String], plist: bool) -> (i32, HdiutilOutput);
}

/// Observing wrapper from `wrap_hdiutil`: records attach snapshots,
/// reports failed detach/unmount, never alters the native result.
pub struct ObservedHdiutil<N, R> {
    native: N,
    report: R,
    attachments: HashMap<String, Attachment>,
    log: Box<dyn FnMut(String)>,
}

impl<N, R> ObservedHdiutil<N, R>
where
    N: NativeHdiutil,
    R: FnMut(&str, Option<&Attachment>, &str) -> Result<(), String>,
{
    pub fn new(native: N, report: R, log: Box<dyn FnMut(String)>) -> Self {
        Self {
            native,
            report,
            attachments: HashMap::new(),
            log,
        }
    }

    /// Call through to native, observe, and return its result unchanged.
    pub fn call(&mut self, command: &str, args: &[String], plist: bool) -> (i32, HdiutilOutput) {
        let started = Instant::now();
        let args_json = serde_json::to_string(args).unwrap_or_else(|_| "[]".to_string());
        (self.log)(format!("[dmg-hdiutil] start {command} {args_json}"));
        let (code, output) = self.native.call(command, args, plist);
        (self.log)(format!(
            "[dmg-hdiutil] end {command} status={code} elapsed={:.2}s",
            started.elapsed().as_secs_f64()
        ));
        if code != 0 {
            let rendered = match &output {
                HdiutilOutput::Text(text) => format!("{text:?}"),
                HdiutilOutput::Attach(info) => format!("{info:?}"),
            };
            (self.log)(format!("[dmg-hdiutil] output: {rendered}"));
        }
        if command == "attach" && code == 0 {
            if let HdiutilOutput::Attach(info) = &output {
                let attachment = Attachment {
                    image: args.last().cloned(),
                    entities: info.system_entities.clone(),
                };
                for entity in &attachment.entities {
                    for key in [entity.dev_entry.as_ref(), entity.mount_point.as_ref()]
                        .into_iter()
                        .flatten()
                    {
                        if !key.is_empty() {
                            self.attachments
                                .insert(key.clone(), attachment.clone());
                        }
                    }
                }
            }
        } else if (command == "detach" || command == "unmount") && code != 0 {
            let target = select_detach_target(args).to_string();
            let output_text = match &output {
                HdiutilOutput::Text(text) => text.clone(),
                HdiutilOutput::Attach(info) => format!("{info:?}"),
            };
            let attachment = self.attachments.get(&target).cloned();
            // Diagnostics must not replace the original detach failure.
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                (self.report)(&target, attachment.as_ref(), &output_text)
            }));
            match outcome {
                Ok(Ok(())) => {}
                Ok(Err(error)) => {
                    (self.log)(format!("[dmg-detach] diagnostic failed: {error}"));
                }
                Err(_) => {
                    (self.log)("[dmg-detach] diagnostic failed: report panicked".to_string());
                }
            }
        }
        (code, output)
    }

    /// Recorded attachment for a device or mount point, if attach was seen.
    pub fn attachment_for(&self, key: &str) -> Option<&Attachment> {
        self.attachments.get(key)
    }
}

/// Write-sink adapter: collect log lines into any `Write` (stderr default).
pub fn writer_log<W: Write + Send + 'static>(mut writer: W) -> Box<dyn FnMut(String)> {
    Box::new(move |line: String| {
        let _ = writeln!(writer, "{line}");
    })
}
