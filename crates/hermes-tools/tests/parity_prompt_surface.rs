//! Parity oracles for `scripts/ci/prompt_surface.py` @ `a6d60ed`.
//!
//! Oracle: `scripts/ci/prompt_surface.py` (382 LOC) plus
//! `tests/ci/test_prompt_surface.py` (102 LOC). The two live-render tests
//! (`test_committed_prompt_surface_is_current`, workspace/symlink isolation)
//! need the Python agent runtime and are deferred to CI; every assertion below
//! traces to an upstream line: `MODELS` / `SURFACES` / `MANIFEST` constants,
//! `_signed` / `_tok` token math, `_scrub` / `_scrub_obj` path scrubbing,
//! `_write_snapshot` file layout and common-schema selection, `_load`
//! variant resolution, `_tool_changes` wording, `_hunks` added-line content,
//! and `summarize` table/detail/truncation behavior including the upstream
//! `test_summary_names_the_surface_and_tool_that_changed` edit.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_tools::prompt_surface::{
    diff_hunks, load_snapshot, model_for_family, pretty_sorted, python_dumps_sorted, scrub,
    scrub_value, signed, summarize, summarize_with_limits, token_count_text, token_count_value,
    tool_changes, write_snapshot, write_summary_file, CHARS_PER_TOKEN, CHAR_LIMIT_DEFAULT,
    FIXED_NOW_RFC3339, LINE_LIMIT_DEFAULT, MANIFEST, MODELS, PROMPT_TIERS, SESSION_ID, SURFACES,
    TUI_GATEWAY_PLATFORMS,
};
use serde_json::{json, Value};
use tempfile::TempDir;

fn tiers(stable: &str, context: &str, volatile: &str) -> BTreeMap<String, String> {
    BTreeMap::from([
        ("stable".to_string(), stable.to_string()),
        ("context".to_string(), context.to_string()),
        ("volatile".to_string(), volatile.to_string()),
    ])
}

fn write_schema(description: &str) -> Value {
    json!({
        "description": description,
        "parameters": {
            "properties": {
                "path": {"type": "string"},
            },
            "required": ["path"],
        },
    })
}

type PromptMap = BTreeMap<String, BTreeMap<String, String>>;
type PropsMap = BTreeMap<String, BTreeMap<String, Value>>;

fn base_fixture() -> (PromptMap, PropsMap) {
    let prompts = BTreeMap::from([
        (
            "cli.claude".to_string(),
            tiers("# Finishing the job\nDone.\n", "", "Volatile.\n"),
        ),
        ("cli.gpt".to_string(), tiers("Stable.\n", "", "Volatile.\n")),
    ]);
    let tools = BTreeMap::from([
        (
            "cli.claude".to_string(),
            BTreeMap::from([("write_file".to_string(), write_schema("Write a file."))]),
        ),
        (
            "cli.gpt".to_string(),
            BTreeMap::from([("write_file".to_string(), write_schema("Write a file."))]),
        ),
    ]);
    (prompts, tools)
}

fn copy_dir(base: &Path, head: &Path) {
    fs::create_dir_all(head).expect("head dir");
    let mut stack = vec![base.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).expect("read dir") {
            let entry = entry.expect("entry");
            let relative = entry
                .path()
                .strip_prefix(base)
                .expect("relative")
                .to_path_buf();
            let target = head.join(relative);
            let file_type = entry.file_type().expect("type");
            if file_type.is_dir() {
                fs::create_dir_all(&target).expect("mkdir");
                stack.push(entry.path());
            } else {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent).expect("parent");
                }
                fs::copy(entry.path(), &target).expect("copy");
            }
        }
    }
}

// --- constants ---------------------------------------------------------------

#[test]
fn surface_matrix_matches_upstream() {
    assert_eq!(MANIFEST, "surfaces.json");
    assert_eq!(CHARS_PER_TOKEN, 4);
    assert_eq!(TUI_GATEWAY_PLATFORMS, ["desktop"]);
    assert_eq!(PROMPT_TIERS, ["stable", "context", "volatile"]);
    assert_eq!(SESSION_ID, "20260115_120000_prompt_surface");
    assert_eq!(FIXED_NOW_RFC3339, "2026-01-15T12:00:00+00:00");
    assert_eq!(LINE_LIMIT_DEFAULT, 80);
    assert_eq!(CHAR_LIMIT_DEFAULT, 30_000);
    assert_eq!(
        MODELS,
        [
            ("claude", "anthropic/claude-sonnet-4.5"),
            ("gpt", "openai/gpt-5"),
            ("gemini", "google/gemini-2.5-pro"),
            ("hermes", "nousresearch/hermes-4-405b"),
        ]
    );
    let surfaces: Vec<(&str, &str, &str, bool)> = SURFACES
        .iter()
        .map(|spec| {
            (
                spec.surface,
                spec.platform,
                spec.family,
                spec.code_workspace,
            )
        })
        .collect();
    assert_eq!(
        surfaces,
        vec![
            ("cli.claude", "cli", "claude", false),
            ("cli.gpt", "cli", "gpt", false),
            ("cli.gemini", "cli", "gemini", false),
            ("cli.hermes", "cli", "hermes", false),
            ("cli-code.claude", "cli", "claude", true),
            ("desktop.claude", "desktop", "claude", false),
            ("telegram.claude", "telegram", "claude", false),
            ("discord.claude", "discord", "claude", false),
            ("cron.claude", "cron", "claude", false),
        ]
    );
    assert_eq!(
        model_for_family("claude"),
        Some("anthropic/claude-sonnet-4.5")
    );
    assert_eq!(model_for_family("gpt"), Some("openai/gpt-5"));
    assert_eq!(model_for_family("unknown"), None);
}

#[test]
fn signed_matches_upstream_format() {
    assert_eq!(signed(3), "+3");
    assert_eq!(signed(0), "0");
    assert_eq!(signed(-2), "-2");
}

#[test]
fn token_counts_use_char_length_over_four() {
    assert_eq!(token_count_text("abcd"), 1);
    assert_eq!(token_count_text("abc"), 0);
    assert_eq!(token_count_text("Finishing"), 2);
    let value = json!({"b": 1, "a": 1});
    assert_eq!(
        token_count_value(&value),
        python_dumps_sorted(&value).chars().count() / 4
    );
    // Sorted keys: `{"a": 1, "b": 1}` is 16 chars, so 4 tokens.
    assert_eq!(python_dumps_sorted(&value), "{\"a\": 1, \"b\": 1}");
    assert_eq!(token_count_value(&value), 4);
}

// --- scrub -------------------------------------------------------------------

#[test]
fn scrub_replaces_longest_home_first_and_posixifies_tails() {
    let home = PathBuf::from("/tmp/hermes-home");
    let text = format!(
        "root {} child {} os {}",
        home.join(".hermes/config").display(),
        home.join("plain").display(),
        "TestOS (1.0)",
    );
    let scrubbed = scrub(&text, &home, "TestOS (1.0)");
    assert_eq!(
        scrubbed,
        "root <HERMES_HOME>/config child <HOME>/plain os <HOST_OS>"
    );
}

#[test]
fn scrub_value_recurses_keys_and_values() {
    let home = PathBuf::from("/tmp/hermes-home");
    let value = json!({
        format!("{}/key", home.display()): [format!("{}/v", home.join(".hermes").display())],
        "plain": 1,
    });
    let scrubbed = scrub_value(&value, &home, "TestOS (1.0)");
    assert_eq!(
        scrubbed,
        json!({"<HOME>/key": ["<HERMES_HOME>/v"], "plain": 1})
    );
}

// --- snapshot layout ----------------------------------------------------------

#[test]
fn write_snapshot_layout_matches_upstream_docstring() {
    let dir = TempDir::new().expect("tempdir");
    let (prompts, tools) = base_fixture();
    write_snapshot(dir.path(), &prompts, &tools).expect("write");
    let prompt = fs::read_to_string(dir.path().join("prompts/cli.claude.txt")).expect("prompt");
    assert_eq!(
        prompt,
        "===== stable =====\n# Finishing the job\nDone.\n\n===== context =====\n\n\n===== volatile =====\nVolatile.\n\n"
    );
    let tool_text = fs::read_to_string(dir.path().join("tools/write_file.json")).expect("tool");
    assert!(tool_text.ends_with('\n'));
    assert!(!tool_text.contains('\r'));
    assert_eq!(
        tool_text,
        pretty_sorted(&write_schema("Write a file.")) + "\n"
    );
    // Identical schemas across surfaces produce no per-surface copy.
    assert!(!dir.path().join("tools/write_file.cli.claude.json").exists());
    let manifest: Value =
        serde_json::from_str(&fs::read_to_string(dir.path().join(MANIFEST)).expect("manifest"))
            .expect("manifest json");
    assert_eq!(
        manifest
            .get("cli.claude")
            .and_then(|entry| entry.get("tools"))
            .and_then(Value::as_array)
            .map(Vec::len),
        Some(1)
    );
    // Manifest prompt tokens match `_tok` on each tier.
    assert_eq!(
        manifest
            .get("cli.claude")
            .and_then(|entry| entry.get("prompt_tokens"))
            .and_then(|tokens| tokens.get("stable"))
            .and_then(Value::as_u64),
        Some((token_count_text("# Finishing the job\nDone.\n")) as u64)
    );
}

#[test]
fn write_snapshot_writes_variant_only_where_schema_differs() {
    let dir = TempDir::new().expect("tempdir");
    let (prompts, mut tools) = base_fixture();
    tools.get_mut("cli.gpt").expect("gpt").insert(
        "write_file".to_string(),
        write_schema("Write a file, differently."),
    );
    write_snapshot(dir.path(), &prompts, &tools).expect("write");
    assert!(dir.path().join("tools/write_file.json").exists());
    // Exactly one surface carries the minority schema.
    let common = fs::read_to_string(dir.path().join("tools/write_file.json")).expect("common");
    let gpt_variant = dir.path().join("tools/write_file.cli.gpt.json");
    let claude_variant = dir.path().join("tools/write_file.cli.claude.json");
    assert!(gpt_variant.exists() != claude_variant.exists());
    if gpt_variant.exists() {
        assert_ne!(fs::read_to_string(&gpt_variant).expect("variant"), common);
    } else {
        assert_ne!(
            fs::read_to_string(&claude_variant).expect("variant"),
            common
        );
    }
}

#[test]
fn written_snapshot_files_use_lf_only() {
    let dir = TempDir::new().expect("tempdir");
    let (prompts, tools) = base_fixture();
    write_snapshot(dir.path(), &prompts, &tools).expect("write");
    let mut files = Vec::new();
    let mut stack = vec![dir.path().to_path_buf()];
    while let Some(next) = stack.pop() {
        for entry in fs::read_dir(next).expect("read") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push(path);
            }
        }
    }
    assert!(!files.is_empty());
    for path in files {
        let bytes = fs::read(&path).expect("bytes");
        assert!(!bytes.contains(&b'\r'), "CRLF in {}", path.display());
    }
}

#[test]
fn load_snapshot_resolves_variant_files() {
    let dir = TempDir::new().expect("tempdir");
    let (prompts, mut tools) = base_fixture();
    tools
        .get_mut("cli.gpt")
        .expect("gpt")
        .insert("write_file".to_string(), write_schema("GPT wording."));
    write_snapshot(dir.path(), &prompts, &tools).expect("write");
    let loaded = load_snapshot(dir.path()).expect("load");
    assert_eq!(
        loaded.tools["cli.claude"]["write_file"],
        write_schema("Write a file.")
    );
    assert_eq!(
        loaded.tools["cli.gpt"]["write_file"],
        write_schema("GPT wording.")
    );
    assert!(loaded.prompts["cli.claude"].contains("Finishing"));
}

#[test]
fn load_missing_manifest_is_empty() {
    let dir = TempDir::new().expect("tempdir");
    let loaded = load_snapshot(dir.path()).expect("load");
    assert!(loaded.prompts.is_empty());
    assert!(loaded.tools.is_empty());
}

// --- tool changes --------------------------------------------------------------

#[test]
fn tool_changes_reports_added_removed_and_description() {
    let base = BTreeMap::from([("gone".to_string(), write_schema("Gone."))]);
    let head = BTreeMap::from([("fresh".to_string(), write_schema("Fresh."))]);
    let lines = tool_changes(&base, &head);
    assert!(lines.iter().any(|line| line.contains("`fresh` **added**")));
    assert!(lines.iter().any(|line| line.contains("`gone` **removed**")));
    let base = BTreeMap::from([("write_file".to_string(), write_schema("Write a file."))]);
    let mut head_schema = write_schema("Write a file. Prefer patch. ");
    // Keep token math visible: longer description gains tokens.
    if let Value::Object(map) = &mut head_schema {
        map.insert(
            "description".to_string(),
            Value::String("Write a file. Prefer patch.".to_string()),
        );
    }
    let head = BTreeMap::from([("write_file".to_string(), head_schema)]);
    let lines = tool_changes(&base, &head);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].starts_with("- `write_file`: description +"));
}

#[test]
fn tool_changes_reports_param_edits_and_required() {
    let base = BTreeMap::from([(
        "tool".to_string(),
        json!({
            "description": "Same.",
            "parameters": {
                "properties": {
                    "keep": {"type": "string"},
                    "drop": {"type": "string"},
                    "edit": {"type": "string"},
                },
                "required": ["keep"],
            },
        }),
    )]);
    let head = BTreeMap::from([(
        "tool".to_string(),
        json!({
            "description": "Same.",
            "parameters": {
                "properties": {
                    "keep": {"type": "string"},
                    "edit": {"type": "integer"},
                    "add": {"type": "boolean"},
                },
                "required": ["keep", "add"],
            },
        }),
    )]);
    let lines = tool_changes(&base, &head);
    assert_eq!(lines.len(), 1);
    assert!(lines[0].contains("param added: `add`"));
    assert!(lines[0].contains("param removed: `drop`"));
    assert!(lines[0].contains("param changed: `edit`"));
    assert!(lines[0].contains("required list changed"));
    assert!(tool_changes(&base, &base).is_empty());
}

// --- hunks ---------------------------------------------------------------------

#[test]
fn hunks_mark_added_lines_with_plus() {
    let hunks = diff_hunks("a\nb\nc\n", "a\nB\nc\n", 80);
    assert!(hunks.contains("-b"));
    assert!(hunks.contains("+B"));
    assert!(hunks.contains("@@"));
    assert_eq!(diff_hunks("same\n", "same\n", 80), "");
}

#[test]
fn hunks_truncate_with_files_tab_note() {
    let base = (0..20)
        .map(|n| format!("line {n}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let head = (0..20)
        .map(|n| format!("changed {n}"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    let hunks = diff_hunks(&base, &head, 5);
    assert!(hunks.contains("... "));
    assert!(hunks.contains("see the Files tab"));
}

// --- summarize ------------------------------------------------------------------

#[test]
fn summary_names_the_surface_and_tool_that_changed() {
    let base_dir = TempDir::new().expect("base");
    let head_dir = TempDir::new().expect("head");
    let (prompts, tools) = base_fixture();
    write_snapshot(base_dir.path(), &prompts, &tools).expect("base write");
    copy_dir(base_dir.path(), head_dir.path());
    let prompt_path = head_dir.path().join("prompts/cli.claude.txt");
    let text = fs::read_to_string(&prompt_path).expect("prompt");
    fs::write(
        &prompt_path,
        text.replace("# Finishing the job", "# Finish every job"),
    )
    .expect("edit prompt");
    let tool_path = head_dir.path().join("tools/write_file.json");
    let text = fs::read_to_string(&tool_path).expect("tool");
    fs::write(
        &tool_path,
        text.replacen(
            "\"description\": \"",
            "\"description\": \"Prefer patch. ",
            1,
        ),
    )
    .expect("edit tool");
    let summary = summarize(base_dir.path(), head_dir.path()).expect("summarize");
    assert!(summary.contains("| cli.claude |"), "{summary}");
    assert!(summary.contains("+# Finish every job"), "{summary}");
    assert!(summary.contains("`write_file`: description +"), "{summary}");
    assert!(summarize(base_dir.path(), base_dir.path())
        .expect("same")
        .is_empty());
}

#[test]
fn summary_reports_introduced_snapshot() {
    let base = TempDir::new().expect("base");
    let head = TempDir::new().expect("head");
    let (prompts, tools) = base_fixture();
    write_snapshot(head.path(), &prompts, &tools).expect("write");
    let summary = summarize(base.path(), head.path()).expect("summarize");
    assert!(summary.starts_with("Prompt-surface snapshot introduced: 2 surfaces"));
    assert!(summary.contains("cli.claude"));
}

#[test]
fn summary_truncates_at_char_limit() {
    let base_dir = TempDir::new().expect("base");
    let head_dir = TempDir::new().expect("head");
    let (prompts, tools) = base_fixture();
    write_snapshot(base_dir.path(), &prompts, &tools).expect("base");
    copy_dir(base_dir.path(), head_dir.path());
    let prompt_path = head_dir.path().join("prompts/cli.claude.txt");
    let text = fs::read_to_string(&prompt_path).expect("prompt");
    fs::write(
        &prompt_path,
        text.replace("Finishing", "Finishing with a much longer tail"),
    )
    .expect("edit");
    let summary =
        summarize_with_limits(base_dir.path(), head_dir.path(), 80, 120).expect("summarize");
    assert!(summary.contains("... summary truncated"));
}

#[test]
fn write_summary_file_reports_changed() {
    let base_dir = TempDir::new().expect("base");
    let head_dir = TempDir::new().expect("head");
    let (prompts, tools) = base_fixture();
    write_snapshot(base_dir.path(), &prompts, &tools).expect("base");
    write_snapshot(head_dir.path(), &prompts, &tools).expect("head");
    let output = base_dir.path().join("summary.md");
    assert!(!write_summary_file(base_dir.path(), head_dir.path(), &output).expect("same"));
    assert!(fs::read_to_string(&output).expect("read").is_empty());
}
