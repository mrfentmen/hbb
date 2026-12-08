//! Thumbnail of a bot's screen: one JPEG grab of the profile's Xvnc display.
//!
//! PARITY: `bots/desktop/thumbnail.py` @ a6d60ed (whole module), reached
//! through the `tools/bot_desktop/thumbnail.py` shim which only forwards to
//! `bots.desktop.thumbnail`.
//!
//! Chosen Rust module name: `bot_desktop_thumbnail` (inventory key
//! `tools.bot_desktop.thumbnail`; plain `thumbnail` would collide with the
//! unrelated video/telegram thumbnail helpers).
//!
//! Upstream `thumbnail_data_url(max_size=THUMB_MAX, quality=72)` returns
//! `data:image/jpeg;base64,...` of the running screen, or `None` when no
//! screen is up. Decision order (mirrored by [`resolve_thumbnail`]):
//! no DISPLAY -> `None`; sandbox screen up -> sandbox grab (or `None` when
//! it yields no JPEG); no launcher pid -> `None`; else host `ImageGrab`.
//! Read-only: never touches the lease.
//!
//! PORT SEAMS:
//! - The OS grabs (Pillow `ImageGrab`, sandbox `grab_jpeg` child process)
//!   live in the caller; this module owns the pure decision, the data-URL
//!   wrap, the aspect-fit math, and the process-wide XAUTHORITY swap.
//! - JPEG encoding needs no dependency: callers hand over encoded bytes;
//!   [`encode_base64`] is a small standard-alphabet encoder (no new crate;
//!   `base64` is dev-only in this crate).
//! - Pillow `thumbnail()` shrinks to fit and never upscales; [`fit_within`]
//!   mirrors that.

use once_cell::sync::Lazy;
use std::collections::HashMap;
use std::sync::Mutex;

/// Default grab box: upstream `THUMB_MAX = (960, 600)`.
pub const THUMB_MAX_W: u32 = 960;
/// Default grab box height.
pub const THUMB_MAX_H: u32 = 600;
/// Upstream default JPEG quality.
pub const DEFAULT_QUALITY: u8 = 72;
/// Prefix of every thumbnail result.
pub const DATA_URL_PREFIX: &str = "data:image/jpeg;base64,";
/// Keys the sandbox grab forwards to its child (mirrors `grab_jpeg`).
pub const SANDBOX_ENV_KEYS: [&str; 2] = ["DISPLAY", "XAUTHORITY"];

// Xlib reads XAUTHORITY from the process env; the launcher publishes a
// per-profile cookie file. The swap is process-wide, so concurrent grabs
// serialise here or one would grab with the other's cookie.
static GRAB_LOCK: Lazy<Mutex<()>> = Lazy::new(|| Mutex::new(()));

// Standard base64 alphabet.
const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// True when `bytes` look like a JPEG (SOI marker `FF D8`, non-empty).
/// Mirrors the sandbox grab's `stdout.startswith(b"\xff\xd8")` gate.
pub fn is_jpeg(bytes: &[u8]) -> bool {
    bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xD8
}

/// Standard base64 encode (with `=` padding, no line breaks).
pub fn encode_base64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    let mut it = bytes.chunks_exact(3);
    for c in &mut it {
        let n = (c[0] as u32) << 16 | (c[1] as u32) << 8 | c[2] as u32;
        out.push(B64[((n >> 18) & 63) as usize] as char);
        out.push(B64[((n >> 12) & 63) as usize] as char);
        out.push(B64[((n >> 6) & 63) as usize] as char);
        out.push(B64[(n & 63) as usize] as char);
    }
    match it.remainder() {
        [a, b] => {
            let n = (*a as u32) << 16 | (*b as u32) << 8;
            out.push(B64[((n >> 18) & 63) as usize] as char);
            out.push(B64[((n >> 12) & 63) as usize] as char);
            out.push(B64[((n >> 6) & 63) as usize] as char);
            out.push('=');
        }
        [a] => {
            let n = (*a as u32) << 16;
            out.push(B64[((n >> 18) & 63) as usize] as char);
            out.push(B64[((n >> 12) & 63) as usize] as char);
            out.push('=');
            out.push('=');
        }
        _ => {}
    }
    out
}

/// `data:image/jpeg;base64,...` for JPEG bytes, else `None` (empty or
/// non-JPEG input, mirroring the sandbox path's falsy/`startswith` gates).
pub fn jpeg_to_data_url(jpeg: &[u8]) -> Option<String> {
    if !is_jpeg(jpeg) {
        return None;
    }
    let mut url = String::with_capacity(DATA_URL_PREFIX.len() + jpeg.len().div_ceil(3) * 4);
    url.push_str(DATA_URL_PREFIX);
    url.push_str(&encode_base64(jpeg));
    Some(url)
}

/// Fit `(w, h)` inside `max` preserving aspect ratio, never upscaling.
/// Mirrors `PIL.Image.thumbnail`: already-small images keep their size.
pub fn fit_within(size: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let (w, h) = size;
    let (mw, mh) = max;
    if w == 0 || h == 0 || mw == 0 || mh == 0 {
        return (0, 0);
    }
    if w <= mw && h <= mh {
        return (w, h);
    }
    let scale = (mw as f64 / w as f64).min(mh as f64 / h as f64);
    let nw = ((w as f64 * scale).floor() as u32).max(1);
    let nh = ((h as f64 * scale).floor() as u32).max(1);
    (nw, nh)
}

/// Where upstream would grab from next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ThumbnailRoute {
    /// No DISPLAY published: no screen.
    NoScreen,
    /// Sandbox screen up: grab inside the sandbox.
    Sandbox,
    /// Host screen published but no live launcher: no screen.
    NoLauncher,
    /// Host screen with a live launcher: `ImageGrab` under the lock.
    Host,
}

/// Upstream branch order minus the byte handling (see [`resolve_thumbnail`]).
/// Empty DISPLAY counts as absent (falsy upstream).
pub fn plan_thumbnail(
    display: Option<&str>,
    sandbox_running: bool,
    launcher_running: bool,
) -> ThumbnailRoute {
    match display {
        None => ThumbnailRoute::NoScreen,
        Some(d) if d.is_empty() => ThumbnailRoute::NoScreen,
        _ if sandbox_running => ThumbnailRoute::Sandbox,
        _ if !launcher_running => ThumbnailRoute::NoLauncher,
        _ => ThumbnailRoute::Host,
    }
}

/// Whole upstream decision over already-grabbed bytes: sandbox bytes win
/// when the sandbox screen is up, host bytes otherwise. `None` wherever
/// upstream returns `None`; non-JPEG/empty bytes map to `None`.
pub fn resolve_thumbnail(
    display: Option<&str>,
    sandbox_running: bool,
    sandbox_jpeg: Option<&[u8]>,
    launcher_running: bool,
    host_jpeg: Option<&[u8]>,
) -> Option<String> {
    match plan_thumbnail(display, sandbox_running, launcher_running) {
        ThumbnailRoute::NoScreen | ThumbnailRoute::NoLauncher => None,
        ThumbnailRoute::Sandbox => sandbox_jpeg.and_then(jpeg_to_data_url),
        ThumbnailRoute::Host => host_jpeg.and_then(jpeg_to_data_url),
    }
}

/// Effective XAUTHORITY for the grab: the published cookie when non-empty,
/// else "leave the process env alone" (`None`). Upstream `if
/// env.get("XAUTHORITY")` treats empty as absent.
pub fn effective_xauthority(published: Option<&str>) -> Option<String> {
    match published {
        Some(v) if !v.is_empty() => Some(v.to_string()),
        _ => None,
    }
}

/// Run `grab` with the published cookie swapped into the process env under
/// the grab lock, then restore the previous value. Mirrors the
/// `try/finally` in `thumbnail_data_url`, including the concurrent-grab
/// serialisation the upstream test pins.
pub fn with_swapped_xauthority<F, R>(published: Option<&str>, grab: F) -> R
where
    F: FnOnce() -> R,
{
    let _guard = GRAB_LOCK.lock().unwrap();
    let previous = std::env::var_os("XAUTHORITY");
    if let Some(cookie) = effective_xauthority(published) {
        std::env::set_var("XAUTHORITY", cookie);
    }
    let result = grab();
    match previous {
        None => std::env::remove_var("XAUTHORITY"),
        Some(v) => std::env::set_var("XAUTHORITY", v),
    }
    result
}

/// Child env for the sandbox grab: only DISPLAY/XAUTHORITY cross the
/// boundary (mirrors `grab_jpeg`'s `child_env` filter).
pub fn sandbox_child_env(published: &HashMap<String, String>) -> HashMap<String, String> {
    published
        .iter()
        .filter(|(k, _)| SANDBOX_ENV_KEYS.contains(&k.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}
