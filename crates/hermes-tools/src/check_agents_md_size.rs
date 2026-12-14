//! AGENTS.md size guard, ported from
//! `scripts/ci/check_agents_md_size.py` @ a6d60ed.
//!
//! Upstream fails CI when a tracked `AGENTS.md` would be truncated when an
//! agent loads it: the root file stays within `ROOT_MAX_CHARS`, every other
//! tracked file stays within the hint cap read from
//! `agent/subdirectory_hints.py` (`_MAX_HINT_CHARS`), and every
//! root-to-leaf chain an agent loads as one block stays within
//! `CHAIN_MAX_CHARS`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream shells out to `git ls-files` and resolves the hints path
//!   through `hermes_agent.compat.paths.tree_moves`; here the caller supplies
//!   the tracked list and the hint-cap source text, so this module stays pure
//!   and testable. The thin `tracked_agents_md_files` / `read_*` helpers
//!   below provide the same filesystem behavior without the move table.

use std::collections::BTreeMap;
use std::io;
use std::path::Path;

/// A tracked root `AGENTS.md` stays within this many characters so area files
/// keep room in every chain.
pub const ROOT_MAX_CHARS: usize = 12_100;

/// Every root-to-leaf `AGENTS.md` chain an agent loads as one block stays
/// within this many characters (30,720 at 128k minus the per-file
/// `## <label>` header the loader adds).
pub const CHAIN_MAX_CHARS: usize = 30_600;

/// Name of the hint-cap constant in `agent/subdirectory_hints.py`.
pub const HINT_CONSTANT_NAME: &str = "_MAX_HINT_CHARS";

/// Guidance printed after any over-cap line, verbatim from upstream.
pub const OVER_CAP_GUIDANCE: &str =
    "Move long form into website/docs/developer-guide/ or a sibling doc instead of raising a cap.";

/// Character count of file text as upstream measures it: `read_text(utf-8-sig)`
/// then `len`, i.e. a single leading BOM is stripped and the rest counts
/// Unicode scalar values.
pub fn file_char_count(text: &str) -> usize {
    text.strip_prefix('\u{FEFF}').unwrap_or(text).chars().count()
}

/// Parse `name = <int>` from Python source text, mirroring upstream's
/// `ast.literal_eval` on the assigned value (underscores allowed).
///
/// Returns the upstream `SystemExit` message as `Err` on failure so callers
/// can surface the same pointer to this check.
pub fn parse_int_constant(source_text: &str, name: &str, source_display: &str) -> Result<i64, String> {
    for raw_line in source_text.lines() {
        // Upstream parses the AST, so comments and trailing whitespace are
        // ignored; a naive `#` cut matches that for integer literals.
        let line = raw_line.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, '=');
        let lhs = parts.next().unwrap_or("").trim();
        let rhs = match parts.next() {
            Some(rhs) => rhs.trim(),
            None => continue,
        };
        // Reject `==`, `!=`, `>=`, `<=` comparisons that also contain `=`.
        if lhs != name || rhs.starts_with('=') {
            continue;
        }
        let digits: String = rhs.chars().filter(|c| *c != '_').collect();
        if digits.is_empty() {
            continue;
        }
        if let Ok(value) = digits.parse::<i64>() {
            // Ensure the literal is only an optional sign plus digits, which
            // is what `ast.literal_eval` accepts for these caps.
            let body = digits.strip_prefix('-').unwrap_or(&digits);
            let body = body.strip_prefix('+').unwrap_or(body);
            if !body.is_empty() && body.chars().all(|c| c.is_ascii_digit()) {
                return Ok(value);
            }
        }
    }
    Err(format!(
        "{source_display}: no {name} assignment; update scripts/ci/check_agents_md_size.py"
    ))
}

/// Every tracked `AGENTS.md` from the repo root down to `rel`, root first.
///
/// Mirrors upstream `_chain`: the parent directories of `rel`, each mapped to
/// `<dir>/AGENTS.md` (`AGENTS.md` at the root), reversed to root-first,
/// keeping only entries present in `sizes`, then `rel` itself.
pub fn chain_for(rel: &str, sizes: &BTreeMap<String, usize>) -> Vec<String> {
    let parent = rel.rsplit_once('/').map(|(dir, _)| dir).unwrap_or("");
    let mut dirs: Vec<&str> = Vec::new();
    let mut current: Option<&str> = Some(parent);
    while let Some(dir) = current {
        dirs.push(dir);
        current = if dir.is_empty() {
            None
        } else {
            dir.rsplit_once('/').map(|(up, _)| up)
        };
    }
    let mut chain: Vec<String> = dirs
        .iter()
        .rev()
        .map(|dir| {
            if dir.is_empty() {
                "AGENTS.md".to_string()
            } else {
                format!("{dir}/AGENTS.md")
            }
        })
        .filter(|candidate| candidate.as_str() != rel && sizes.contains_key(candidate))
        .collect();
    chain.push(rel.to_string());
    chain
}

/// Check every tracked size against its cap and every multi-file chain
/// against `CHAIN_MAX_CHARS`, in sorted path order.
///
/// Returns the over-cap lines upstream prints, without the trailing
/// guidance line; append [`OVER_CAP_GUIDANCE`] when non-empty.
pub fn check_sizes(sizes: &BTreeMap<String, usize>, hint_cap: usize) -> Vec<String> {
    let mut over = Vec::new();
    for (rel, size) in sizes.iter() {
        let cap = if rel == "AGENTS.md" {
            ROOT_MAX_CHARS
        } else {
            hint_cap
        };
        if *size > cap {
            over.push(format!("{rel}: {size} chars > {cap} cap"));
        }
        let chain = chain_for(rel, sizes);
        if chain.len() > 1 {
            let total: usize = chain.iter().map(|p| sizes.get(p).copied().unwrap_or(0)).sum();
            if total > CHAIN_MAX_CHARS {
                over.push(format!(
                    "{}: {total} chars > {CHAIN_MAX_CHARS} chain cap",
                    chain.join(" + ")
                ));
            }
        }
    }
    over
}

/// Read a file as upstream does (`utf-8-sig`) and return its character count.
pub fn read_file_char_count(path: &Path) -> io::Result<usize> {
    let bytes = std::fs::read(path)?;
    let text = if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        std::str::from_utf8(&bytes[3..])
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
    } else {
        std::str::from_utf8(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?
    };
    Ok(file_char_count(text))
}

/// Read the hint cap (`_MAX_HINT_CHARS`) from a `subdirectory_hints.py` file.
pub fn read_hint_cap(path: &Path) -> Result<usize, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    let value = parse_int_constant(&text, HINT_CONSTANT_NAME, &path.display().to_string())?;
    if value < 0 {
        return Err(format!(
            "{}: no {HINT_CONSTANT_NAME} assignment; update scripts/ci/check_agents_md_size.py",
            path.display()
        ));
    }
    Ok(value as usize)
}

/// List tracked `AGENTS.md` files via `git ls-files`, mirroring upstream's
/// `git ls-files -z -- AGENTS.md */AGENTS.md`.
pub fn tracked_agents_md_files(repo: &Path) -> io::Result<Vec<String>> {
    let output = std::process::Command::new("git")
        .args(["ls-files", "-z", "--", "AGENTS.md", "*/AGENTS.md"])
        .current_dir(repo)
        .stdin(std::process::Stdio::null())
        .output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git ls-files failed with status {}",
            output.status
        )));
    }
    Ok(output
        .stdout
        .split(|b| *b == 0)
        .filter(|chunk| !chunk.is_empty())
        .map(|chunk| String::from_utf8_lossy(chunk).into_owned())
        .collect())
}
