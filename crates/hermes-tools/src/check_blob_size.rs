//! Fail when a change adds a large binary, or a large new file.
//!
//! PARITY: `scripts/ci/check_blob_size.py` @ a6d60ed (274 LOC, ported 1:1).
//!
//! Every blob a merge adds stays in every clone forever, so a screenshot, a
//! test database or an archive committed by mistake costs every contributor
//! and every CI checkout from then on, even after a later commit deletes it.
//!
//! Judged per changed path, base -> head:
//!
//! * a binary file (git's own detection: `--numstat` prints `-  -`) whose new
//!   content is over [`MAX_BYTES`], whether added, modified or renamed with
//!   edits;
//! * a newly added text file over [`MAX_BYTES`]. Edits to existing text files
//!   are not judged here: the code-health FILE_LINES ratchet caps their
//!   growth, and the repo has legitimate generated or vendored text files
//!   over the limit (`uv.lock`, lockfiles, the OpenRPC contract).
//!
//! Content the base tree already holds (a pure rename, a copy, a revert to a
//! tracked version) adds no bytes to the pack and is never judged. Paths in
//! [`ALLOWLIST`] (exact paths, one per line) are exempt.
//!
//! Exit-code contract (for the CLI wrapper, same as upstream `main`):
//! 0 = nothing over the limit, 1 = at least one offender,
//! 2 = git or usage error.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream shells out via `subprocess` with `encoding="utf-8"` and
//!   `errors="surrogateescape"` plus a 300 s timeout. This port uses
//!   `std::process::Command` with lossy UTF-8 decoding and no timeout; git
//!   output here is ASCII paths and SHAs, so the decoding never diverges on
//!   real repos.
//! - Upstream `_sniff_binary` raises on unreadable files. Here it returns
//!   `false` (treat as text); callers only sniff files that passed an
//!   `is_file` check, so the path is unreachable on real repos.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::Path;

/// A new blob over this size is rejected unless allowlisted.
pub const MAX_BYTES: u64 = 500 * 1024;

/// Exact-path allowlist, reviewed via CODEOWNERS like upstream.
pub const ALLOWLIST: &str = ".github/blob-size-allowlist.txt";

const GITLINK: &str = "160000";
const ZERO_SHA: &str = "0000000000000000000000000000000000000000";
const SNIFF_BYTES: usize = 8000;

/// `git` failed, or a revision argument is unusable. Maps to exit code 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitError(pub String);

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GitError {}

/// A changed path that introduces content (`--raw -z -M -C` record).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    /// `A` (added, or copied), `M`, `R` (renamed), `T` (type change).
    pub status: String,
    pub path: String,
    pub old_path: Option<String>,
    /// Head blob SHA; `None` for working-tree content git has not hashed.
    pub blob: Option<String>,
}

/// A path over the limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offender {
    pub path: String,
    pub size: u64,
    /// `"binary"` or `"new file"`.
    pub kind: String,
    pub status: String,
}

fn run_git(repo: &Path, args: &[&str], check: bool) -> Result<String, GitError> {
    let output = std::process::Command::new("git")
        .args(args)
        .current_dir(repo)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| GitError(format!("git {}: {e}", args.join(" "))))?;
    if check && !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(GitError(format!("git {}: {stderr}", args.join(" "))));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Merge-base of the judged commit with `origin/main` (or `main`).
pub fn default_base(repo: &Path, head: Option<&str>) -> Result<String, GitError> {
    let mut tip = "HEAD".to_string();
    if let Some(h) = head {
        let probe =
            run_git(repo, &["rev-parse", "--verify", "--quiet", &format!("{h}^{{commit}}")], false)?;
        if !probe.trim().is_empty() {
            tip = h.to_string();
        }
    }
    for base_ref in ["origin/main", "main"] {
        let out = run_git(repo, &["merge-base", &tip, base_ref], false)?;
        let out = out.trim().to_string();
        if !out.is_empty() {
            return Ok(out);
        }
    }
    Err(GitError(
        "no merge-base with origin/main or main; pass --base".to_string(),
    ))
}

/// `git diff --raw -z -M -C` records -> changes that introduce content.
pub fn parse_raw(out: &str) -> Vec<Change> {
    let fields: Vec<&str> = out.split('\0').collect();
    let mut changes = Vec::new();
    let mut i = 0;
    while i < fields.len() && fields[i].starts_with(':') {
        let parts: Vec<&str> = fields[i][1..].split_whitespace().collect();
        if parts.len() < 5 {
            break;
        }
        let new_mode = parts[1];
        let new_sha = parts[3];
        let status = parts[4];
        let code = status.chars().next().unwrap_or('?');
        let (old_path, path, next_i) = if code == 'R' || code == 'C' {
            if i + 2 >= fields.len() {
                break;
            }
            (Some(fields[i + 1].to_string()), fields[i + 2].to_string(), i + 3)
        } else {
            if i + 1 >= fields.len() {
                break;
            }
            (None, fields[i + 1].to_string(), i + 2)
        };
        i = next_i;
        if code == 'D' || code == 'U' || new_mode == GITLINK {
            continue;
        }
        let blob = if new_sha == ZERO_SHA {
            None
        } else {
            Some(new_sha.to_string())
        };
        let stored = if code == 'C' { "A".to_string() } else { code.to_string() };
        changes.push(Change {
            status: stored,
            path,
            old_path,
            blob,
        });
    }
    changes
}

/// Paths git itself calls binary (`--numstat` prints `-  -`).
pub fn binary_paths(
    repo: &Path,
    base: &str,
    head: Option<&str>,
) -> Result<HashSet<String>, GitError> {
    let mut args: Vec<&str> = vec!["diff", "--numstat", "-z", "-M", "-C", base];
    if let Some(h) = head {
        args.push(h);
    }
    let out = run_git(repo, &args, true)?;
    let fields: Vec<&str> = out.split('\0').collect();
    let mut paths = HashSet::new();
    let mut i = 0;
    while i < fields.len() && !fields[i].is_empty() {
        let mut split = fields[i].splitn(3, '\t');
        let added = split.next().unwrap_or("");
        let deleted = split.next().unwrap_or("");
        let path_field = split.next().unwrap_or("");
        if !path_field.is_empty() {
            i += 1;
            if added == "-" && deleted == "-" {
                paths.insert(path_field.to_string());
            }
        } else {
            if i + 2 < fields.len() {
                let new_path = fields[i + 2];
                if added == "-" && deleted == "-" {
                    paths.insert(new_path.to_string());
                }
            }
            i += 3;
        }
    }
    Ok(paths)
}

/// Blob SHAs the base tree already holds.
pub fn tree_blobs(repo: &Path, rev: &str) -> Result<HashSet<String>, GitError> {
    let out = run_git(repo, &["ls-tree", "-r", "-z", "--full-tree", rev], true)?;
    let mut set = HashSet::new();
    for entry in out.split('\0') {
        if entry.is_empty() {
            continue;
        }
        if let Some((left, _)) = entry.split_once('\t') {
            let parts: Vec<&str> = left.split_whitespace().collect();
            if parts.len() >= 3 {
                set.insert(parts[2].to_string());
            }
        }
    }
    Ok(set)
}

/// Untracked working-tree paths (`--exclude-standard` applied).
pub fn untracked(repo: &Path) -> Result<Vec<String>, GitError> {
    let out = run_git(
        repo,
        &["ls-files", "--others", "--exclude-standard", "-z"],
        true,
    )?;
    Ok(out
        .split('\0')
        .filter(|p| !p.is_empty())
        .map(|s| s.to_string())
        .collect())
}

/// git's own heuristic (xdiff `buffer_is_binary`): a NUL in the first 8000 bytes.
pub fn sniff_binary(path: &Path) -> bool {
    use std::io::Read as _;
    let mut file = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(_) => return false,
    };
    let mut buf = [0u8; SNIFF_BYTES];
    let n = match file.read(&mut buf) {
        Ok(n) => n,
        Err(_) => return false,
    };
    buf[..n].contains(&0)
}

/// `git cat-file --batch-check` sizes for blob SHAs.
pub fn blob_sizes(
    repo: &Path,
    blobs: &[String],
) -> Result<HashMap<String, u64>, GitError> {
    if blobs.is_empty() {
        return Ok(HashMap::new());
    }
    use std::io::Write as _;
    let mut child = std::process::Command::new("git")
        .arg("cat-file")
        .arg("--batch-check=%(objectname) %(objectsize)")
        .current_dir(repo)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| GitError(format!("git cat-file --batch-check: {e}")))?;
    let input = blobs.join("\n") + "\n";
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(input.as_bytes())
            .map_err(|e| GitError(format!("git cat-file --batch-check: {e}")))?;
    }
    let output = child
        .wait_with_output()
        .map_err(|e| GitError(format!("git cat-file --batch-check: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(GitError(format!("git cat-file --batch-check: {stderr}")));
    }
    let mut sizes = HashMap::new();
    for line in String::from_utf8_lossy(&output.stdout).lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() == 2 && parts[1].bytes().all(|b| b.is_ascii_digit()) {
            if let Ok(size) = parts[1].parse::<u64>() {
                sizes.insert(parts[0].to_string(), size);
            }
        }
    }
    Ok(sizes)
}

/// The blob SHA `git add` would store for a working-tree file.
pub fn hash_file(repo: &Path, rel: &str) -> Result<String, GitError> {
    Ok(run_git(repo, &["hash-object", "--", rel], true)?
        .trim()
        .to_string())
}

fn is_symlink(path: &Path) -> bool {
    std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Allowlist body -> exact exempt paths (strips BOM, blanks, `#` comments).
pub fn parse_allowlist(text: &str) -> HashSet<String> {
    let text = text.trim_start_matches('\u{FEFF}');
    let mut entries = HashSet::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            entries.insert(line.to_string());
        }
    }
    entries
}

/// Allowlist file on disk; missing/unreadable/non-UTF-8 reads as empty.
pub fn read_allowlist(path: &Path) -> HashSet<String> {
    if !path.is_file() {
        return HashSet::new();
    }
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(_) => return HashSet::new(),
    };
    let mut slice: &[u8] = &bytes;
    if slice.starts_with(&[0xEF, 0xBB, 0xBF]) {
        slice = &slice[3..];
    }
    match std::str::from_utf8(slice) {
        Ok(text) => parse_allowlist(text),
        Err(_) => HashSet::new(),
    }
}

/// The allowlist as revision `rev` holds it (empty when `rev` has none).
pub fn allowlist_at(repo: &Path, rev: &str) -> Result<HashSet<String>, GitError> {
    let probe = run_git(
        repo,
        &["rev-parse", "--verify", "--quiet", &format!("{rev}:{ALLOWLIST}")],
        false,
    )?;
    if probe.trim().is_empty() {
        run_git(repo, &["rev-parse", "--verify", &format!("{rev}^{{tree}}")], true)?;
        return Ok(HashSet::new());
    }
    let content = run_git(
        repo,
        &["cat-file", "blob", &format!("{rev}:{ALLOWLIST}")],
        true,
    )?;
    Ok(parse_allowlist(&content))
}

/// Changed paths base -> head (`None` = working tree + untracked) over `limit`.
pub fn find_offenders(
    repo: &Path,
    base: &str,
    head: Option<&str>,
    limit: u64,
    allowlist: &HashSet<String>,
) -> Result<Vec<Offender>, GitError> {
    let mut args: Vec<&str> = vec!["diff", "--raw", "-z", "-M", "-C", "--no-abbrev", base];
    if let Some(h) = head {
        args.push(h);
    }
    let known = tree_blobs(repo, base)?;
    let changes: Vec<Change> = parse_raw(&run_git(repo, &args, true)?)
        .into_iter()
        .filter(|c| {
            let fresh = match &c.blob {
                Some(sha) => !known.contains(sha),
                None => true,
            };
            fresh && !allowlist.contains(&c.path)
        })
        .collect();
    let binary = binary_paths(repo, base, head)?;
    let blob_list: Vec<String> = {
        let mut set = HashSet::new();
        for c in &changes {
            if let Some(sha) = &c.blob {
                set.insert(sha.clone());
            }
        }
        let mut list: Vec<String> = set.into_iter().collect();
        list.sort();
        list
    };
    let sizes = blob_sizes(repo, &blob_list)?;
    let mut offenders = Vec::new();
    for change in &changes {
        let size = match &change.blob {
            Some(sha) => sizes.get(sha).copied().unwrap_or(0),
            None => {
                let disk = repo.join(&change.path);
                if disk.is_file() && !is_symlink(&disk) {
                    std::fs::metadata(&disk).map(|m| m.len()).unwrap_or(0)
                } else {
                    0
                }
            }
        };
        let is_binary = binary.contains(&change.path);
        if size > limit && (is_binary || change.status == "A") {
            offenders.push(Offender {
                path: change.path.clone(),
                size,
                kind: if is_binary { "binary".to_string() } else { "new file".to_string() },
                status: change.status.clone(),
            });
        }
    }
    if head.is_none() {
        for rel in untracked(repo)? {
            if allowlist.contains(&rel) {
                continue;
            }
            let disk = repo.join(&rel);
            if !disk.is_file() || is_symlink(&disk) {
                continue;
            }
            let size = std::fs::metadata(&disk).map(|m| m.len()).unwrap_or(0);
            if size > limit && !known.contains(&hash_file(repo, &rel)?) {
                offenders.push(Offender {
                    path: rel.clone(),
                    kind: if sniff_binary(&disk) {
                        "binary".to_string()
                    } else {
                        "new file".to_string()
                    },
                    size,
                    status: "A".to_string(),
                });
            }
        }
    }
    offenders.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.path.cmp(&b.path)));
    Ok(offenders)
}

fn comma_grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    let mut count = 0;
    for ch in digits.chars().rev() {
        if count == 3 {
            out.push(',');
            count = 0;
        }
        out.push(ch);
        count += 1;
    }
    out.chars().rev().collect()
}

/// `500 KiB`, `1,500 KiB`: bytes -> KiB rounded half-even, like `f"{n:,.0f}"`.
pub fn kib(size: u64) -> String {
    let value = size as f64 / 1024.0;
    let floor = value.floor();
    let frac = value - floor;
    let base = floor as u64;
    let rounded = if frac < 0.5 {
        base
    } else if frac > 0.5 {
        base.saturating_add(1)
    } else if base % 2 == 0 {
        base
    } else {
        base.saturating_add(1)
    };
    format!("{} KiB", comma_grouped(rounded))
}

/// GitHub `::error` lines plus the fix-it footer.
pub fn render(offenders: &[Offender], limit: u64) -> Vec<String> {
    let mut lines: Vec<String> = offenders
        .iter()
        .map(|o| {
            format!(
                "::error file={}::{} is {} ({}); the limit is {}",
                o.path,
                o.path,
                kib(o.size),
                o.kind,
                kib(limit)
            )
        })
        .collect();
    lines.push(String::new());
    lines.push(format!(
        "{} file(s) over {} blob limit. Every blob a merge adds stays in",
        offenders.len(),
        kib(limit)
    ));
    lines.push(
        "every clone forever, even after a later commit deletes it. Fix one of these ways:"
            .to_string(),
    );
    lines.push(
        "  - screenshots, recordings, PR assets: put them in the PR description, not in git"
            .to_string(),
    );
    lines.push(
        "  - images that must ship: compress them (oxipng -o max / pngquant / jpegoptim / webp)"
            .to_string(),
    );
    lines.push(
        "  - test data or archives: generate them in the test's tmp dir instead of committing them"
            .to_string(),
    );
    lines.push(format!(
        "  - a file that must ship at this size: add its exact path to {ALLOWLIST}"
    ));
    lines.push("    (needs a hermes-agent-core review; keep that list short)".to_string());
    lines.push("Reproduce locally: python scripts/ci/check_blob_size.py".to_string());
    lines
}

/// Step-summary Markdown table (or the clean-tree note).
pub fn summary_table(offenders: &[Offender], limit: u64) -> String {
    if offenders.is_empty() {
        return format!(
            "### Blob size\n\nNo added or modified file is over {}.\n",
            kib(limit)
        );
    }
    let rows: Vec<String> = offenders
        .iter()
        .map(|o| format!("| `{}` | {} | {} | {} |", o.path, o.kind, o.status, kib(o.size)))
        .collect();
    let joined = rows.join("\n");
    format!(
        "### Blob size: {} file(s) over {}\n\n| Path | Kind | Status | Size |\n|---|---|---|---|\n{}\n\nCompress the file, move it out of git, or add its exact path to `{ALLOWLIST}`.\n",
        offenders.len(),
        kib(limit),
        joined
    )
}
