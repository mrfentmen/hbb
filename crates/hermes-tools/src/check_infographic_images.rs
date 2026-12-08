//! PR-infographic git guard, ported from
//! `scripts/ci/check_infographic_images.py` @ a6d60ed (87 LOC).
//!
//! Upstream fails the `Reject committed PR-infographic images` step of
//! `.github/workflows/repo-guards.yml` when a raster image under an
//! infographic-ish directory is tracked in git. PR infographics render to an
//! image-provider URL embedded in the PR description; the binary never belongs
//! in history. This leaked twice (#48261, #54564) and `.gitignore` cannot stop
//! `git add -f` or a differently-spelled directory (#70552), so the check, not
//! an ignore rule, enforces the policy.
//!
//! The match is on the IMAGE, not on a directory name: keying it to
//! `infographic/` is what let `infograficos/` through in #70552. A tracked
//! raster image matches when its path contains an infographic-ish segment, in
//! any spelling, at any depth. `docs/assets` and `website/` hold product
//! imagery and match only if such a segment appears in the path.
//!
//! Layout mirrors upstream: pure path predicates plus [`filter_tracked_infographic_images`]
//! over an already-split `git ls-files -z` listing, [`tracked_infographic_images`]
//! for the subprocess itself, and the exact notice/error lines plus the
//! `review_status.action_required` payload. Appending the status to
//! `$GITHUB_OUTPUT` stays in the workflow step; this crate returns the value
//! to publish.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// `review_status` source passed to `action_required` on failure.
pub const STATUS_SOURCE: &str = "committed infographics";
/// Result title on failure.
pub const STATUS_TITLE: &str = "PR infographic committed to the repo";
/// Result summary on failure.
pub const STATUS_SUMMARY: &str = "Infographic images belong in the PR description, never in git.";

/// Fix recipe printed and published on failure (verbatim upstream).
pub const HOW_TO_FIX: &str = "\
Untrack the image and reference the provider URL from the PR body instead:
```
git rm --cached <path-to-image>
```
Then put it in the PR description:
```
## Infographic

![slug](https://<provider-url>)
```
";

/// Long explanation printed after the offender list (verbatim upstream).
pub const EXPLANATION: &str = "\
PR infographics are rendered to an image-provider URL and
embedded in the PR DESCRIPTION.  The PR body is the archive —
the binary never enters git history.

This rule has been re-established twice already (#48261,
#54564) and leaked both times, because .gitignore cannot stop
'git add -f' or a differently-spelled directory (#70552).

To fix:
  git rm --cached <path>   # keeps your local copy
  # then embed the provider URL in the PR description";

/// Success notice line (verbatim upstream).
pub const NOTICE_LINE: &str = "::notice::No committed PR-infographic images.";

pub const EXIT_CLEAN: i32 = 0;
pub const EXIT_OFFENDERS: i32 = 1;

/// Timeout for `git ls-files -z` (upstream `timeout=120`).
pub const GIT_TIMEOUT_SECS: u64 = 120;

/// Upstream `INFOGRAPHIC_SEGMENT`: `(^|/)(infograph|infograf)[^/]*/`,
/// case-insensitive. `infograf` is a prefix of `infograph`, so scanning for
/// it covers both spellings (`infographic/`, `infograficos/`, ...).
pub fn is_infographic_path(path: &str) -> bool {
    let lower = path.to_lowercase();
    let bytes = lower.as_bytes();
    let needle = b"infograf";
    if bytes.len() < needle.len() {
        return false;
    }
    for i in 0..=(bytes.len() - needle.len()) {
        if &bytes[i..i + needle.len()] != needle {
            continue;
        }
        // (^|/): start of path or right after a slash. A mid-segment
        // occurrence such as `myinfographic/` does not match.
        if i != 0 && bytes[i - 1] != b'/' {
            continue;
        }
        // [^/]*/: a (possibly empty) run of non-slashes, then a slash,
        // i.e. a slash exists at or after the end of the prefix. A bare
        // file such as `infographic.png` has none and does not match.
        if bytes[i + needle.len()..].contains(&b'/') {
            return true;
        }
    }
    false
}

/// Upstream `RASTER_IMAGE`: `\.(png|jpe?g|webp|gif)$`, case-insensitive.
pub fn is_raster_image(path: &str) -> bool {
    let lower = path.to_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".webp")
        || lower.ends_with(".gif")
}

/// Both predicates: what upstream's list comprehension keeps.
pub fn is_tracked_infographic_image(path: &str) -> bool {
    is_infographic_path(path) && is_raster_image(path)
}

/// Upstream `tracked_infographic_images` minus the subprocess: filter an
/// already-split `git ls-files -z` listing, preserving order.
pub fn filter_tracked_infographic_images<'a>(
    paths: impl IntoIterator<Item = &'a str>,
) -> Vec<String> {
    paths
        .into_iter()
        .filter(|path| is_tracked_infographic_image(path))
        .map(|path| path.to_string())
        .collect()
}

/// Split a `git ls-files -z` byte stream the way upstream splits its stdout
/// on `"\0"` (decoded lossy, as upstream's `surrogateescape` decode never
/// fails), keeping only the offenders. The trailing empty piece never
/// matches, so it drops out exactly as upstream.
pub fn offenders_from_ls_files_z(output: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(output)
        .split('\0')
        .filter(|path| is_tracked_infographic_image(path))
        .map(|path| path.to_string())
        .collect()
}

/// Upstream `tracked_infographic_images()`: `git ls-files -z` in `cwd`
/// (stdin null, 120 s timeout, no `check` — a non-zero git exit still
/// filters whatever stdout arrived). Spawn/timeout failures surface as
/// `Err`; there is no fail-open empty success.
pub fn tracked_infographic_images(cwd: &Path) -> std::io::Result<Vec<String>> {
    let mut child = Command::new("git")
        .arg("ls-files")
        .arg("-z")
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(GIT_TIMEOUT_SECS);
    loop {
        match child.try_wait() {
            Ok(Some(_status)) => {
                let mut stdout = Vec::new();
                if let Some(mut out) = child.stdout.take() {
                    use std::io::Read as _;
                    let _ = out.read_to_end(&mut stdout);
                }
                return Ok(offenders_from_ls_files_z(&stdout));
            }
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::TimedOut,
                        "git ls-files timed out",
                    ));
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        }
    }
}

/// Upstream `publish(action_required("committed infographics", ...))`
/// payload, mirroring `scripts/ci/review_status.py::action_required` with
/// `detail=""` (key present, empty string).
pub fn action_required_status() -> serde_json::Value {
    serde_json::json!([{
        "source": STATUS_SOURCE,
        "results": [{
            "kind": "action_required",
            "title": STATUS_TITLE,
            "summary": STATUS_SUMMARY,
            "detail": "",
            "how_to_fix": HOW_TO_FIX,
        }],
    }])
}

/// Upstream `publish([])` on the clean path.
pub fn clean_status() -> serde_json::Value {
    serde_json::Value::Array(Vec::new())
}

/// Upstream failure stdout: blank line, `::error::N PR-infographic image(s)
/// are tracked in git.`, blank line, one `  <path>` per offender, blank
/// line, then `EXPLANATION`.
pub fn failure_report(offenders: &[String]) -> String {
    let mut out = String::from("\n");
    out.push_str(&format!(
        "::error::{} PR-infographic image(s) are tracked in git.\n",
        offenders.len()
    ));
    out.push('\n');
    for path in offenders {
        out.push_str("  ");
        out.push_str(path);
        out.push('\n');
    }
    out.push('\n');
    out.push_str(EXPLANATION);
    out.push('\n');
    out
}

/// Upstream exit codes: 0 = none tracked, 1 = at least one tracked.
pub fn exit_code(offenders: &[String]) -> i32 {
    if offenders.is_empty() {
        EXIT_CLEAN
    } else {
        EXIT_OFFENDERS
    }
}
