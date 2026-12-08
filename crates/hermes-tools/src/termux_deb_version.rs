//! Derive a Debian package version (or channel) from a hermes-agent release tag.
//!
//! PARITY: `scripts/termux/deb_version.py` @ a6d60ed (91 LOC, whole module).
//! Pure function; upstream is imported by `scripts/termux/build_deb.sh` and
//! unit-tested by `tests/scripts/test_termux_deb_version.py`.
//!
//! Mapping (identical to upstream docstring):
//! - `v1.2.3` -> `1.2.3-1`
//! - `canary.20260831T120000Z-v1.2.3` -> `1.2.3~canary.20260831T120000Z-1`
//!
//! The `~` ranks the canary below the corresponding stable in dpkg's version
//! ordering. `--channel` derives the release channel from the SAME tag regex:
//! a tag with a nightly timestamp is `canary`/`commit`, everything else is
//! `stable`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Python raises `ValueError(f"malformed release tag {tag!r}: ...")` where
//!   `{tag!r}` is `repr` (single quotes for ordinary tags, double quotes when
//!   the tag itself contains a quote). Rust formats ordinary tags with single
//!   quotes identically; tags containing quotes or control characters render
//!   verbatim inside single quotes instead of switching to `repr` escaping.
//! - Python `main(argv)` takes the full `sys.argv` (script name included) and
//!   writes to real stdout/stderr. [`run_cli`] takes only the arguments after
//!   the program name and returns a [`CliOutput`] value; the caller writes it.
//!   Exit codes (0 ok, 1 malformed tag, 2 usage) and message texts match.
//! - [`channel_for_tag`] returns `&'static str` (`"stable"`, `"canary"` or
//!   `"commit"`) instead of an owned `String`; the three values are identical.

use once_cell::sync::Lazy;
use regex::Regex;

static TAG_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(
        r"^(?:(?P<kind>canary|commit)\.(?P<ts>20\d{6}T\d{6}Z)-)?v(?P<major>0|[1-9]\d{0,2})\.(?P<minor>0|[1-9]\d*)\.(?P<patch>0|[1-9]\d*)$",
    )
    .expect("deb tag regex")
});

/// Malformed release tag. Message text matches upstream `ValueError` for
/// ordinary tags (see module divergences for quoting edge cases).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("malformed release tag '{tag}': expected v<MAJOR>.<MINOR>.<PATCH> or canary|commit.<UTC timestamp>-v<MAJOR>.<MINOR>.<PATCH>")]
pub struct MalformedTag {
    /// The rejected tag, verbatim.
    pub tag: String,
}

/// The five tag components captured by the shared tag regex.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedTag {
    /// `canary`, `commit`, or `None` for a plain stable tag.
    pub kind: Option<String>,
    /// UTC stamp (`20\d{6}T\d{6}Z`), present exactly when `kind` is.
    pub ts: Option<String>,
    /// Version components, preserved verbatim (no numeric normalization).
    pub major: String,
    /// Version components, preserved verbatim (no numeric normalization).
    pub minor: String,
    /// Version components, preserved verbatim (no numeric normalization).
    pub patch: String,
}

/// Parse a release tag into its components (`_match_tag` upstream).
pub fn parse_tag(tag: &str) -> Result<ParsedTag, MalformedTag> {
    let caps = TAG_RE.captures(tag).ok_or_else(|| malformed(tag))?;
    Ok(ParsedTag {
        kind: caps.name("kind").map(|m| m.as_str().to_string()),
        ts: caps.name("ts").map(|m| m.as_str().to_string()),
        major: caps
            .name("major")
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| malformed(tag))?,
        minor: caps
            .name("minor")
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| malformed(tag))?,
        patch: caps
            .name("patch")
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| malformed(tag))?,
    })
}

/// Rejection value for a tag the shared regex does not accept.
fn malformed(tag: &str) -> MalformedTag {
    MalformedTag {
        tag: tag.to_string(),
    }
}

/// Map a release tag to its Debian version. Errors on malformed tags.
pub fn deb_version_for_tag(tag: &str) -> Result<String, MalformedTag> {
    let parsed = parse_tag(tag)?;
    let base = format!("{}.{}.{}", parsed.major, parsed.minor, parsed.patch);
    match (parsed.kind, parsed.ts) {
        (Some(kind), Some(ts)) => Ok(format!("{base}~{kind}.{ts}-1")),
        _ => Ok(format!("{base}-1")),
    }
}

/// The version a release tag carries: `X.Y.Z`, `X.Y.Z+canary.<stamp>` or
/// `X.Y.Z+commit.<stamp>`. Same value as
/// `hermes_cli.update_channel.release_version`; `build_deb.sh` stamps it as
/// the package's base version. Errors on malformed tags.
pub fn release_version_for_tag(tag: &str) -> Result<String, MalformedTag> {
    let parsed = parse_tag(tag)?;
    let base = format!("{}.{}.{}", parsed.major, parsed.minor, parsed.patch);
    match (parsed.kind, parsed.ts) {
        (Some(kind), Some(ts)) => Ok(format!("{base}+{kind}.{ts}")),
        _ => Ok(base),
    }
}

/// Map a release tag to its channel: `stable`, `canary` or `commit`.
/// Derived from the same regex as [`deb_version_for_tag`], so the two can
/// never drift. Errors on malformed tags.
pub fn channel_for_tag(tag: &str) -> Result<&'static str, MalformedTag> {
    let caps = TAG_RE.captures(tag).ok_or_else(|| MalformedTag {
        tag: tag.to_string(),
    })?;
    match caps.name("kind").map(|m| m.as_str()) {
        Some("commit") => Ok("commit"),
        Some("canary") => Ok("canary"),
        _ => Ok("stable"),
    }
}

/// Usage line printed to stderr when the argument count is wrong.
pub const USAGE: &str = "usage: deb_version.py [--channel | --release-version] <tag>";

/// Captured CLI result: exit code plus the exact stdout/stderr text
/// (each already newline-terminated when non-empty).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CliOutput {
    /// 0 ok, 1 malformed tag, 2 usage error.
    pub exit_code: i32,
    /// The derived value plus `\n` on success, else empty.
    pub stdout: String,
    /// `deb_version: <detail>\n` or `{USAGE}\n` on failure, else empty.
    pub stderr: String,
}

/// CLI dispatch mirroring upstream `main(argv)`. Takes only the arguments
/// after the program name: one tag, optionally preceded by `--channel` or
/// `--release-version`.
pub fn run_cli(args: &[&str]) -> CliOutput {
    let (mode, rest) = match args.first() {
        Some(first) if *first == "--channel" => ("channel", &args[1..]),
        Some(first) if *first == "--release-version" => ("release", &args[1..]),
        _ => ("version", args),
    };
    if rest.len() != 1 {
        return CliOutput {
            exit_code: 2,
            stdout: String::new(),
            stderr: format!("{USAGE}\n"),
        };
    }
    let tag = rest[0];
    let value = match mode {
        "channel" => channel_for_tag(tag).map(str::to_string),
        "release" => release_version_for_tag(tag),
        _ => deb_version_for_tag(tag),
    };
    match value {
        Ok(v) => CliOutput {
            exit_code: 0,
            stdout: format!("{v}\n"),
            stderr: String::new(),
        },
        Err(e) => CliOutput {
            exit_code: 1,
            stdout: String::new(),
            stderr: format!("deb_version: {e}\n"),
        },
    }
}
