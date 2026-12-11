//! Screenshot and tab helpers installed over the browser harness's own helpers.
//!
//! PARITY: `tools/browser_use_shot.py` @ a6d60ed (167 LOC).
//!
//! Chrome draws no compositor frame for a hidden tab, and some remotes never
//! answer `Page.captureScreenshot` with `format: "png"` for one, so the
//! harness's `capture_screenshot()` hangs for its full IPC timeout. These
//! helpers bound the png attempt ([`PNG_DEADLINE_S`]), fall back to jpeg
//! ([`JPEG_DEADLINE_S`]), and bring the tab to the front only on browsers no
//! human watches (cloud).
//!
//! PORT SEAMS (documented divergences):
//! - Upstream's `make_capture_screenshot` / `make_new_tab` factories return
//!   closures capturing the harness callbacks; Rust has no rebinding of a
//!   Python module, so the same behavior lives in direct functions taking
//!   the callbacks per call ([`capture_screenshot`], [`new_tab_in_front`]).
//!   Call order, timeouts, and params are unchanged.
//! - `install()` rebinding `browser_harness.helpers` has no Rust analog; the
//!   decision table is carried by the pure predicates
//!   [`should_install_capture`] / [`should_install_new_tab`].
//! - PIL pixel ops (jpeg-as-png re-encode, `max_dim` thumbnail) have no image
//!   dependency in this crate (no new deps): [`write_shot`] passes bytes
//!   through whenever no re-encode is needed, and returns
//!   [`ShotError::ImageBackend`] instead of a fake image when a real pixel
//!   transform would be required. Dimensions are sniffed std-only (PNG IHDR
//!   / JPEG SOF) so the no-op branch of [`apply_max_dim`] is exact.
//! - Base64 uses a std-only decoder with the standard alphabet; unlike
//!   `binascii`'s `validate=False` leniency it rejects non-alphabet bytes
//!   instead of discarding them (harness data is always well-formed).
//! - `_default_shot_path()` prefers the harness's own per-user temp dir; that
//!   handle is harness-internal, so [`default_shot_path`] always uses the
//!   upstream fallback (`temp_dir()/shot.png`).
//! - Helper CDP calls (`Runtime.evaluate`, `Target.activateTarget`) pass no
//!   explicit timeout upstream and take the harness default; the port spells
//!   it as [`HELPER_CDP_TIMEOUT_S`] (5 s, the harness default the oracles
//!   observe). Unknown `activate` mode strings degrade to `false` exactly
//!   like the upstream `else` arm.

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

/// A png that has not arrived by then will not: a visible tab answers in well
/// under a second, a hidden one on Browser Use cloud never does.
pub const PNG_DEADLINE_S: f64 = 10.0;

/// Jpeg on the same hidden tab answers in a few seconds.
pub const JPEG_DEADLINE_S: f64 = 60.0;

/// Harness default for helper CDP calls that pass no explicit timeout.
pub const HELPER_CDP_TIMEOUT_S: f64 = 5.0;

/// The harness helpers module these helpers install over.
pub const HARNESS_MODULE: &str = "browser_harness.helpers";

/// Local, connected, or real-profile Chrome: a human may be looking at it.
pub const ACTIVATE_NEVER: &str = "never";
/// A cloud provider's session whose CDP endpoint Hermes itself resolved.
pub const ACTIVATE_ALWAYS: &str = "always";
/// BU_AUTOSPAWN: the harness picks the browser (a listening local Chrome wins).
pub const ACTIVATE_IF_CLOUD: &str = "if-cloud";

/// `python -m browser_harness.run` argv tail that [`harness_command`] rewrites.
pub const HARNESS_MODULE_ARGS: [&str; 2] = ["-m", "browser_harness.run"];

/// PNG file signature; a payload starting with it needs no re-encode.
const PNG_SIGNATURE: [u8; 8] = [137, 80, 78, 71, 13, 10, 26, 10];

/// Screenshot image format requested from `Page.captureScreenshot`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotFormat {
    Png,
    Jpeg,
}

impl ShotFormat {
    /// Wire value sent as the CDP `format` param.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpeg",
        }
    }
}

impl fmt::Display for ShotFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Harness transport failure. `Timeout` is the harness's own IPC timeout and
/// drives the png-to-jpeg fallback; `Failed` propagates to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CdpError {
    Timeout(String),
    Failed(String),
}

impl fmt::Display for CdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout(message) | Self::Failed(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for CdpError {}

/// Failures of the screenshot/tab helpers. Secrets never appear here: only
/// timeout text, transport messages, and file paths.
#[derive(Debug, thiserror::Error)]
pub enum ShotError {
    /// Both bounded attempts timed out. Message matches upstream's
    /// `RuntimeError` text byte-for-byte.
    #[error("{0}")]
    Timeout(String),
    /// A non-timeout harness transport failure, propagated like upstream.
    #[error("CDP call failed: {0}")]
    Cdp(String),
    /// The `Page.captureScreenshot` response carried no `"data"` field
    /// (upstream `KeyError` arm).
    #[error("Page.captureScreenshot response has no \"data\" field")]
    MissingData,
    /// The `"data"` payload is not valid standard base64.
    #[error("screenshot data is not valid base64: {0}")]
    Base64(String),
    /// Filesystem failure writing or reading the shot file.
    #[error("screenshot file error: {0}")]
    Io(String),
    /// A real pixel transform (jpeg-to-png re-encode or downscale) would be
    /// required but this crate ships no image backend (no new deps).
    #[error("image transform unavailable: {0}")]
    ImageBackend(String),
}

impl ShotError {
    /// Upstream `RuntimeError` text: `g`-formatted deadlines (`10`, `60`).
    pub fn timeout() -> Self {
        Self::Timeout(format!(
            "Page.captureScreenshot timed out (png after {}s, jpeg after {}s)",
            format_deadline(PNG_DEADLINE_S),
            format_deadline(JPEG_DEADLINE_S),
        ))
    }

    fn image_backend(detail: impl Into<String>) -> Self {
        Self::ImageBackend(detail.into())
    }
}

/// `{:g}`-style deadline rendering (`10.0` -> `"10"`). Deadlines are whole
/// seconds, so fixed zero-precision rendering is exact.
fn format_deadline(seconds: f64) -> String {
    format!("{seconds:.0}")
}

/// Save path when the caller passes none. Upstream fallback verbatim.
pub fn default_shot_path() -> PathBuf {
    std::env::temp_dir().join("shot.png")
}

/// True only when an evaluated `document.visibilityState` is `"hidden"`.
/// Mirrors `(state.get("result") or {}).get("value") != "hidden"`: anything
/// but exactly `"hidden"` leaves the visible tab alone.
pub fn visibility_state_is_hidden(eval_result: &Value) -> bool {
    eval_result
        .get("result")
        .and_then(|result| result.get("value"))
        .and_then(Value::as_str)
        == Some("hidden")
}

/// Activate the attached tab when the page reports it is hidden. A visible
/// tab is left alone, so a capture never takes window focus it does not need.
/// Every harness failure is swallowed: a capture is attempted anyway.
pub fn bring_to_front_if_hidden(
    cdp: &mut dyn FnMut(&str, f64, &Value) -> Result<Value, CdpError>,
    current_tab: &mut dyn FnMut() -> Result<String, CdpError>,
) {
    let state = match cdp(
        "Runtime.evaluate",
        HELPER_CDP_TIMEOUT_S,
        &json!({"expression": "document.visibilityState", "returnByValue": true}),
    ) {
        Ok(state) => state,
        Err(_) => return,
    };
    if !visibility_state_is_hidden(&state) {
        return;
    }
    let target_id = match current_tab() {
        Ok(target_id) => target_id,
        Err(_) => return,
    };
    let _ = cdp(
        "Target.activateTarget",
        HELPER_CDP_TIMEOUT_S,
        &json!({"targetId": target_id}),
    );
}

/// True when `data` (encoded as `format`) must be re-encoded as png because
/// the path says png: callers and the screenshot embed trust the extension.
pub fn needs_png_reencode(format: ShotFormat, path: &Path) -> bool {
    format == ShotFormat::Jpeg
        && path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
}

fn is_png(data: &[u8]) -> bool {
    data.starts_with(&PNG_SIGNATURE)
}

/// Write `data` (encoded as `format`) to `path`, re-encoding a jpeg as png
/// when the path says png. Without an image backend only the no-op case
/// (payload already png) is writable; anything else is a typed error, never
/// a mislabeled file.
pub fn write_shot(data: &[u8], path: &Path, format: ShotFormat) -> Result<(), ShotError> {
    if needs_png_reencode(format, path) && !is_png(data) {
        return Err(ShotError::image_backend(
            "jpeg payload for a .png path needs a PIL re-encode",
        ));
    }
    fs::write(path, data).map_err(|err| ShotError::Io(err.to_string()))
}

/// Sniff `(width, height)` from PNG IHDR or JPEG SOF0/1/2 markers.
/// Returns `None` for unknown or malformed images.
pub fn image_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if is_png(data) {
        return png_dimensions(data);
    }
    jpeg_dimensions(data)
}

fn png_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 24 || &data[12..16] != b"IHDR" {
        return None;
    }
    let width = u32::from_be_bytes(data[16..20].try_into().ok()?);
    let height = u32::from_be_bytes(data[20..24].try_into().ok()?);
    Some((width, height))
}

fn jpeg_dimensions(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() < 4 || data[0..2] != [0xFF, 0xD8] {
        return None;
    }
    let mut pos = 2;
    while pos + 1 < data.len() {
        if data[pos] != 0xFF {
            return None;
        }
        pos += 1;
        while pos < data.len() && data[pos] == 0xFF {
            pos += 1; // fill bytes before the marker
        }
        if pos >= data.len() {
            return None;
        }
        let marker = data[pos];
        pos += 1;
        // SOF always precedes SOS in baseline JPEG; reaching scan data or
        // EOI without one means there is nothing to read.
        if marker == 0xDA || marker == 0xD9 {
            return None;
        }
        // Standalone markers carry no length.
        if marker == 0x01 || (0xD0..=0xD8).contains(&marker) {
            continue;
        }
        if pos + 2 > data.len() {
            return None;
        }
        let length = u16::from_be_bytes([data[pos], data[pos + 1]]) as usize;
        if length < 2 || pos + length > data.len() {
            return None;
        }
        if matches!(marker, 0xC0 | 0xC1 | 0xC2) {
            if length < 7 {
                return None;
            }
            let height = u16::from_be_bytes([data[pos + 3], data[pos + 4]]) as u32;
            let width = u16::from_be_bytes([data[pos + 5], data[pos + 6]]) as u32;
            return Some((width, height));
        }
        pos += length;
    }
    None
}

/// Enforce `max_dim` on the shot file: keep it when it already fits the
/// limit some image-aware LLMs enforce (upstream `max_dim=1800` on a 2x
/// display). A file that actually needs downscaling is a typed error, never
/// a silently oversized file.
pub fn apply_max_dim(path: &Path, max_dim: u32) -> Result<(), ShotError> {
    let data = fs::read(path).map_err(|err| ShotError::Io(err.to_string()))?;
    match image_dimensions(&data) {
        Some((width, height)) if width.max(height) <= max_dim => Ok(()),
        Some((width, height)) => Err(ShotError::image_backend(format!(
            "shot is {width}x{height}, over max_dim={max_dim}: no image backend to downscale"
        ))),
        None => Err(ShotError::image_backend(
            "cannot sniff shot dimensions without an image backend",
        )),
    }
}

/// Decode standard base64 (same alphabet and padding as `binascii`).
fn decode_base64_standard(text: &str) -> Result<Vec<u8>, ShotError> {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let clean: Vec<u8> = text
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if clean.len() % 4 != 0 {
        return Err(ShotError::Base64("invalid base64 length".to_string()));
    }
    let mut sextets: Vec<u8> = Vec::with_capacity(clean.len());
    for (index, byte) in clean.iter().enumerate() {
        if *byte == b'=' {
            let tail = &clean[index..];
            let is_closing = tail.len() <= 2 && tail.iter().all(|trailer| *trailer == b'=');
            if !is_closing {
                return Err(ShotError::Base64("padding must terminate the payload".to_string()));
            }
            sextets.push(0);
            continue;
        }
        let digit = TABLE
            .iter()
            .position(|candidate| *candidate == *byte)
            .ok_or_else(|| ShotError::Base64(format!("invalid base64 byte 0x{byte:02x}")))?;
        sextets.push(digit as u8);
    }
    if clean.ends_with(b"===") {
        return Err(ShotError::Base64("excess base64 padding".to_string()));
    }
    let mut out = Vec::with_capacity(sextets.len() * 3 / 4);
    let pad_total = clean.iter().rev().take_while(|byte| **byte == b'=').count();
    let groups = sextets.len() / 4;
    for (group_index, group) in sextets.chunks_exact(4).enumerate() {
        let padded = if group_index + 1 == groups { pad_total } else { 0 };
        let bits = (u32::from(group[0]) << 18)
            | (u32::from(group[1]) << 12)
            | (u32::from(group[2]) << 6)
            | u32::from(group[3]);
        out.push((bits >> 16) as u8);
        if padded < 2 {
            out.push((bits >> 8) as u8);
        }
        if padded < 1 {
            out.push(bits as u8);
        }
    }
    Ok(out)
}

/// Capture options. Set `max_dim=1800` on a 2x display to keep the file under
/// the 2000px-per-side limit some image-aware LLMs enforce.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CaptureOptions {
    /// Pass through as CDP `captureBeyondViewport`.
    pub full: bool,
    /// Downscale guard applied after the write; `None` keeps native size.
    pub max_dim: Option<u32>,
}

/// Save a PNG of the current viewport and return the path.
///
/// `activate_hidden` is true only on a browser no human watches (cloud): on
/// the user's own or connected Chrome the agent's tab would otherwise steal
/// the tab they are looking at. Every backend keeps the bounded png attempt
/// and the jpeg fallback.
pub fn capture_screenshot(
    cdp: &mut dyn FnMut(&str, f64, &Value) -> Result<Value, CdpError>,
    current_tab: &mut dyn FnMut() -> Result<String, CdpError>,
    activate_hidden: &dyn Fn() -> bool,
    path: Option<&Path>,
    options: &CaptureOptions,
) -> Result<PathBuf, ShotError> {
    let path = match path {
        Some(explicit) => explicit.to_path_buf(),
        None => default_shot_path(),
    };
    if activate_hidden() {
        bring_to_front_if_hidden(cdp, current_tab);
    }
    let mut format = ShotFormat::Png;
    let first = cdp(
        "Page.captureScreenshot",
        PNG_DEADLINE_S,
        &json!({"format": "png", "captureBeyondViewport": options.full}),
    );
    let response = match first {
        Ok(response) => response,
        Err(CdpError::Timeout(_)) => {
            format = ShotFormat::Jpeg;
            match cdp(
                "Page.captureScreenshot",
                JPEG_DEADLINE_S,
                &json!({"format": "jpeg", "quality": 90, "captureBeyondViewport": options.full}),
            ) {
                Ok(response) => response,
                Err(CdpError::Timeout(_)) => return Err(ShotError::timeout()),
                Err(CdpError::Failed(message)) => return Err(ShotError::Cdp(message)),
            }
        }
        Err(CdpError::Failed(message)) => return Err(ShotError::Cdp(message)),
    };
    let encoded = response
        .get("data")
        .and_then(Value::as_str)
        .ok_or(ShotError::MissingData)?;
    let raw = decode_base64_standard(encoded)?;
    write_shot(&raw, &path, format)?;
    if let Some(max_dim) = options.max_dim {
        apply_max_dim(&path, max_dim)?;
    }
    Ok(path)
}

/// Open (or reuse a blank) tab, navigate to `url`, and bring it to the front
/// on a cloud browser. The tab exists either way; a provider that rejects
/// activation leaves it in the background with a warning.
pub fn new_tab_in_front(
    new_tab: &mut dyn FnMut(&str) -> Option<String>,
    cdp: &mut dyn FnMut(&str, f64, &Value) -> Result<Value, CdpError>,
    activate: &dyn Fn() -> bool,
    url: &str,
) -> Option<String> {
    let tid = new_tab(url)?;
    if !tid.is_empty() && activate() {
        let result = cdp(
            "Target.activateTarget",
            HELPER_CDP_TIMEOUT_S,
            &json!({"targetId": tid.as_str()}),
        );
        if let Err(err) = result {
            log::warn!("new_tab: Target.activateTarget failed, tab left in background: {err}");
        }
    }
    Some(tid)
}

/// True for the harness's own helper; a same-named function from the agent's
/// workspace `agent_helpers.py` (loaded into the helpers module at import) is
/// the agent's choice.
pub fn is_harness_helper(origin_module: &str) -> bool {
    origin_module == HARNESS_MODULE
}

/// Whether `install()` would rebind `helpers.capture_screenshot`.
pub fn should_install_capture(capture_origin: &str) -> bool {
    is_harness_helper(capture_origin)
}

/// Whether `install()` would rebind `helpers.new_tab`. Activation is for
/// browsers no human is watching (cloud): there a background tab only costs
/// throttling and blank screenshots.
pub fn should_install_new_tab(new_tab_origin: &str, activate: &str) -> bool {
    activate != ACTIVATE_NEVER && is_harness_helper(new_tab_origin)
}

/// True only when the live harness daemon says it drives a Browser Use cloud
/// browser (it was started with that browser's id). Asked per call, after the
/// harness has chosen or replaced its daemon; an unreachable or older daemon
/// counts as not cloud.
pub fn harness_daemon_is_cloud(browser_kind: Option<&str>) -> bool {
    browser_kind == Some("cloud")
}

/// Activation verdict for an `ACTIVATE_*` mode. `if-cloud` asks the daemon per
/// call; `always` activates; `never` (and any unknown string) never does.
pub fn activation_enabled(mode: &str, daemon_is_cloud: &dyn Fn() -> bool) -> bool {
    match mode {
        ACTIVATE_IF_CLOUD => daemon_is_cloud(),
        ACTIVATE_ALWAYS => true,
        _ => false,
    }
}

/// Launcher that installs these helpers before `browser_harness.run`
/// star-imports them, so the agent's code, the harness's step tracer and
/// recorder all see these. The model's code still arrives untouched on stdin
/// (no preamble shifting its traceback line numbers). `module_path` is this
/// file's absolute path: the harness interpreter has no Hermes checkout on
/// `sys.path`.
pub fn launcher_source(module_path: &str, activate: &str) -> String {
    format!(
        "import importlib.util, runpy\n\
         spec = importlib.util.spec_from_file_location('hermes_browser_use_shot', {module_path:?})\n\
         shot = importlib.util.module_from_spec(spec); spec.loader.exec_module(shot)\n\
         import browser_harness.helpers\n\
         shot.install(browser_harness.helpers, activate={activate:?})\n\
         runpy.run_module('browser_harness.run', run_name='__main__', alter_sys=True)\n"
    )
}

/// `python -m browser_harness.run` as a launcher that installs these helpers
/// first. Any other command is returned unchanged.
pub fn harness_command(cmd: &[String], activate: &str, module_path: &str) -> Vec<String> {
    let is_harness = cmd.len() == 3 && cmd[1..] == HARNESS_MODULE_ARGS;
    if !is_harness {
        return cmd.to_vec();
    }
    vec![
        cmd[0].clone(),
        "-c".to_string(),
        launcher_source(module_path, activate),
    ]
}
