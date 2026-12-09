//! Conformance-vector generator — the native adapters as executable spec.
//!
//! PARITY: `scripts/generate_conformance_vectors.py` @ a6d60ed (266 LOC).
//!
//! Renders a shared corpus (markdown grid + scar tissue + adversarial agent
//! output) through the native platform renderers and dumps input→output JSON
//! vectors, stamped with the oracle commit. The gateway-gateway connector
//! commits these under `conformance/vectors/` and its vitest runner asserts
//! the connector's constructed REST payloads against them.
//!
//! Expect semantics (consumed by the gg runner):
//! - `parity` — connector render must byte-equal native output.
//! - `semantic` — connector renders a different representation on purpose
//!   (Telegram: connector sends HTML, native sends MarkdownV2); the runner
//!   asserts plain-text content equivalence instead.
//! - `divergent` — documented no-parity (e.g. Discord tables); the runner
//!   asserts the documented connector behavior named in `note`.
//!
//! DOCUMENTED DIVERGENCES:
//! - Upstream `_oracles()` imports the four Python adapter classes and calls
//!   `format_message` unbound (`self=None`, asserted self-free by
//!   `tests/conformance/test_vector_generator.py`). Rust has no such import;
//!   [`generate`] takes an explicit `render(platform, input)` closure instead,
//!   so the caller wires the native renderers (or a test echo). No output is
//!   faked: every `native_output` is exactly what the supplied renderer
//!   returned.
//! - Upstream `_oracle_commit()` runs `git rev-parse HEAD` with `cwd=REPO_ROOT`
//!   (the script's parent). Here [`oracle_commit`] runs the same argv in the
//!   caller's current directory and returns `"unknown"` on any failure, same
//!   contract.
//! - JSON is `serde_json` 2-space pretty + trailing newline + UTF-8, the
//!   semantic equivalent of `json.dumps(ensure_ascii=False, indent=2) + "\n"`.
//!   Byte-identical key whitespace across languages is not asserted.
//! - The script's `argparse --out` (default `tests/conformance/vectors`) is a
//!   caller concern: [`DEFAULT_VECTORS_DIR`] carries the default and
//!   [`format_summary`] mirrors the `"<platform>: <n> vectors"` stdout lines.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::json;

/// Upstream `GENERATOR_VERSION`.
pub const GENERATOR_VERSION: u64 = 1;

/// Upstream generator path stamped into each vector file's `oracle` block.
pub const GENERATOR_PATH: &str = "scripts/generate_conformance_vectors.py";

/// Upstream `oracle.repo` stamp.
pub const ORACLE_REPO: &str = "NousResearch/hermes-agent";

/// Upstream `--out` default, relative to the repo root.
pub const DEFAULT_VECTORS_DIR: &str = "tests/conformance/vectors";

/// Upstream `$comment` stamp (single string; upstream splits it over three
/// adjacent literals).
pub const GENERATED_COMMENT: &str = "GENERATED — do not hand-edit. Regenerate with hermes-agent scripts/generate_conformance_vectors.py; the native renderers are the oracle (executable spec).";

/// Platforms in upstream `sorted(oracles.items())` order.
pub const PLATFORMS: [&str; 4] = ["discord", "slack", "telegram", "whatsapp"];

/// Default output directory (`tests/conformance/vectors` under the repo root).
pub fn default_vectors_dir() -> PathBuf {
    PathBuf::from(DEFAULT_VECTORS_DIR)
}

/// One corpus row: stable `id` (the runner keys on it), `category`
/// (`grid` | `scar` | `adversarial`), and the markdown `input`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CorpusRow {
    pub id: &'static str,
    pub category: &'static str,
    pub input: String,
}

/// Upstream `GRID`: (id, input). Categories are attached by [`corpus`].
pub const GRID: &[(&str, &str)] = &[
    ("plain-text", "Just a plain sentence."),
    ("bold", "This is **bold** text."),
    ("italic", "This is *italic* text."),
    ("bold-italic", "Mix of **bold** and *italic* in one line."),
    ("strikethrough", "This is ~~struck~~ text."),
    ("inline-code", "Run `pip install hermes` to start."),
    ("fenced-code", "```\nprint('hello')\n```"),
    (
        "fenced-code-lang",
        "```python\ndef f(x):\n    return x * 2\n```",
    ),
    (
        "link",
        "See [the docs](https://example.com/docs) for more.",
    ),
    (
        "link-parens-url",
        "See [spec](https://example.com/a_(b)) here.",
    ),
    ("header-h1", "# Big Title\nBody follows."),
    ("header-h2", "## Section\nBody follows."),
    ("header-h3", "### Sub-section\nBody follows."),
    ("ul-list", "- first\n- second\n- third"),
    ("ol-list", "1. first\n2. second\n3. third"),
    (
        "nested-list",
        "- outer\n  - inner one\n  - inner two\n- outer two",
    ),
    ("blockquote", "> quoted wisdom\nregular line"),
    ("hrule", "above\n\n---\n\nbelow"),
    (
        "table-simple",
        "| name | value |\n|------|-------|\n| a    | 1     |\n| b    | 2     |",
    ),
    ("emoji", "Done ✅ with 🎉 emoji 👀 test."),
    ("cjk", "中文测试：**粗体** 和 `代码` 混排。"),
    (
        "bare-url",
        "Visit https://example.com/path?q=1&r=2 today.",
    ),
    (
        "mixed-document",
        "## Report\n\nStatus: **green**. Details in `runbook.md`.\n\n- item *one*\n- item **two**\n\n```sh\nmake deploy\n```\n\nSee [dashboard](https://grafana.example.com/d/x).",
    ),
];

/// Upstream `SCAR`: (id, input). Categories are attached by [`corpus`].
pub const SCAR: &[(&str, &str)] = &[
    (
        "mdv2-reserved-chars",
        "Price is 3.50 (was 4.00) — save ~12%! #deal +tax = win.",
    ),
    (
        "mdv2-underscores",
        "snake_case_name and file_name.py in prose.",
    ),
    (
        "mdv2-brackets",
        "Array[0] and dict{key} and (parens) live here.",
    ),
    ("slack-bold-conversion", "**important** word"),
    ("slack-link-conversion", "[click here](https://example.com)"),
    (
        "slack-broadcast-mention",
        "Hey <!everyone> and <!channel> and <!here>!",
    ),
    (
        "fence-lang-tag-slack",
        "```text\nliteral first line issue\n```",
    ),
    (
        "backslash-in-code",
        "`C:\\Users\\ben\\file.txt` and ```\npath = \"a\\\\b\"\n```",
    ),
    (
        "backtick-in-fence",
        "```\nuse `inline` inside fence\n```",
    ),
    ("header-with-bold", "## The **Real** Deal"),
    (
        "table-cjk",
        "| 名前 | 値 |\n|------|----|\n| 中文 | 42 |\n| b    | 2  |",
    ),
    (
        "link-display-escapes",
        "[v2.0 (beta)](https://example.com/v2)",
    ),
];

/// Repeat count for the `long-line` adversarial input (`"word " * 500`).
pub const LONG_LINE_REPEATS: usize = 500;

/// Build the `long-line` input: `"word " * 500` (trailing space kept).
pub fn long_line_input() -> String {
    "word ".repeat(LONG_LINE_REPEATS)
}

/// Upstream `ADVERSARIAL` as (id, input).
///
/// A function rather than a `const` slice because `long-line` is computed at
/// import time upstream (`"word " * 500`); everything else is a literal.
pub fn adversarial_entries() -> Vec<(&'static str, String)> {
    vec![
        (
            "media-tag",
            "Here you go\nMEDIA:/tmp/output.png\ndone".to_string(),
        ),
        (
            "unclosed-fence",
            "```python\nprint('never closed')".to_string(),
        ),
        (
            "pathological-nesting",
            "**bold *italic ~~struck `code` struck~~ italic* bold**".to_string(),
        ),
        (
            "placeholder-injection",
            "sneaky \x00PH0\x00 token and \x00SL1\x00 too".to_string(),
        ),
        (
            "triple-markers",
            "***what is this*** and ____that____".to_string(),
        ),
        ("empty-string", String::new()),
        ("whitespace-only", "   \n\t\n   ".to_string()),
        ("long-line", long_line_input()),
        (
            "many-fences",
            "```\na\n```\nmid\n```\nb\n```\nend ```inline``` tail".to_string(),
        ),
    ]
}

/// Upstream `corpus()`: grid rows, then scar rows, then adversarial rows.
pub fn corpus() -> Vec<CorpusRow> {
    let adversarial = adversarial_entries();
    let mut rows = Vec::with_capacity(GRID.len() + SCAR.len() + adversarial.len());
    for &(id, input) in GRID {
        rows.push(CorpusRow {
            id,
            category: "grid",
            input: input.to_string(),
        });
    }
    for &(id, input) in SCAR {
        rows.push(CorpusRow {
            id,
            category: "scar",
            input: input.to_string(),
        });
    }
    for (id, input) in adversarial {
        rows.push(CorpusRow {
            id,
            category: "adversarial",
            input,
        });
    }
    rows
}

/// Runner expectation for one vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expect {
    Parity,
    Semantic,
    Divergent,
}

impl Expect {
    /// Wire value written to each vector's `expect` field.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Parity => "parity",
            Self::Semantic => "semantic",
            Self::Divergent => "divergent",
        }
    }
}

/// Upstream `_expect_for(platform, vector_id)`: per-platform overrides,
/// defaulting to `semantic` on telegram and `parity` elsewhere. The returned
/// note is `Some` exactly when upstream sets one (always with `divergent`).
pub fn expect_for(platform: &str, vector_id: &str) -> (Expect, Option<&'static str>) {
    let over: Option<(Expect, &'static str)> = match (platform, vector_id) {
        (
            "telegram",
            "table-simple",
        ) => Some((
            Expect::Divergent,
            "native wraps tables into row groups; connector renders <pre> — content preserved, layout differs",
        )),
        ("telegram", "table-cjk") => Some((
            Expect::Divergent,
            "same as table-simple (CJK width alignment is native-only)",
        )),
        ("telegram", "unclosed-fence") => Some((
            Expect::Divergent,
            "unterminated fence: native escapes as prose, connector HTML may close the block — degraded either way, never a 400",
        )),
        ("telegram", "placeholder-injection") => Some((
            Expect::Divergent,
            "NUL placeholder tokens are renderer-internal; each side neutralizes its own pattern",
        )),
        ("telegram", "whitespace-only") => Some((
            Expect::Divergent,
            "native collapses to empty-ish prose, connector HTML preserves — cosmetic",
        )),
        ("slack", "placeholder-injection") => Some((
            Expect::Divergent,
            "\\x00SL tokens are the native renderer's own placeholder alphabet; connector uses a different scheme",
        )),
        ("slack", "unclosed-fence") => Some((
            Expect::Divergent,
            "unterminated fence handling differs; both degrade without dropping content",
        )),
        ("whatsapp", "placeholder-injection") => Some((
            Expect::Divergent,
            "placeholder alphabets are renderer-internal",
        )),
        ("whatsapp", "unclosed-fence") => Some((
            Expect::Divergent,
            "unterminated fence handling differs; both degrade without dropping content",
        )),
        ("discord", "table-simple") => Some((
            Expect::Divergent,
            "native converts GFM tables to bullet groups; connector passes raw markdown through (port deferred — parity report Phase 4/oracle section)",
        )),
        ("discord", "table-cjk") => Some((Expect::Divergent, "same as table-simple")),
        _ => None,
    };
    if let Some((expect, note)) = over {
        return (expect, Some(note));
    }
    if platform == "telegram" {
        (Expect::Semantic, None)
    } else {
        (Expect::Parity, None)
    }
}

/// Upstream `_oracle_commit()`: `git rev-parse HEAD`, else `"unknown"`.
/// Runs in the caller's current directory (upstream pins `cwd=REPO_ROOT).
pub fn oracle_commit() -> String {
    match std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
    {
        Ok(output) if output.status.success() => {
            let commit = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if commit.is_empty() {
                "unknown".to_string()
            } else {
                commit
            }
        }
        _ => "unknown".to_string(),
    }
}

/// Upstream `generate(out_dir)`: render the corpus through every platform
/// renderer and write one `<platform>.json` per platform.
///
/// `render(platform, input)` is the caller-wired native renderer (upstream's
/// `_oracles()` dict). Returns the per-platform vector counts in platform
/// order, like upstream's `{platform: len(vectors)}` summary.
pub fn generate(
    out_dir: &Path,
    render: impl Fn(&str, &str) -> String,
) -> io::Result<BTreeMap<String, usize>> {
    std::fs::create_dir_all(out_dir)?;
    let commit = oracle_commit();
    let rows = corpus();
    let mut summary = BTreeMap::new();
    for platform in PLATFORMS {
        let mut vectors = Vec::with_capacity(rows.len());
        for row in &rows {
            let (expect, note) = expect_for(platform, row.id);
            let mut entry = serde_json::Map::new();
            entry.insert("id".to_string(), json!(row.id));
            entry.insert("category".to_string(), json!(row.category));
            entry.insert("expect".to_string(), json!(expect.as_str()));
            entry.insert("input".to_string(), json!(row.input));
            entry.insert(
                "native_output".to_string(),
                json!(render(platform, &row.input)),
            );
            if let Some(note) = note {
                entry.insert("note".to_string(), json!(note));
            }
            vectors.push(serde_json::Value::Object(entry));
        }
        let count = vectors.len();
        let doc = json!({
            "$comment": GENERATED_COMMENT,
            "oracle": {
                "repo": ORACLE_REPO,
                "commit": commit,
                "generator": GENERATOR_PATH,
                "generator_version": GENERATOR_VERSION,
            },
            "platform": platform,
            "vectors": vectors,
        });
        let text = serde_json::to_string_pretty(&doc)
            .map_err(|err| io::Error::new(io::ErrorKind::Other, err))?;
        std::fs::write(out_dir.join(format!("{platform}.json")), text + "\n")?;
        summary.insert(platform.to_string(), count);
    }
    Ok(summary)
}

/// Upstream `main()` stdout lines: `"<platform>: <n> vectors"` in platform
/// order, one per line with a trailing newline when non-empty.
pub fn format_summary(summary: &BTreeMap<String, usize>) -> String {
    let mut out = String::new();
    for (platform, count) in summary {
        out.push_str(&format!("{platform}: {count} vectors\n"));
    }
    out
}
