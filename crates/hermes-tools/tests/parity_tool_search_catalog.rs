//! Parity oracles for the deferred-tool catalog, mirroring upstream
//! tests/tools/test_tool_search.py (retrieval + relevance floor),
//! tests/tools/test_tool_search_multiquery.py (stemming + ranking) and
//! tests/tools/test_tool_search_listing_layout.py (budgeted listing)
//! @ a6d60ed.
//!
//! The catalog reads the global registry upstream (patched in tests); the Rust
//! port exercises the same logic through the explicit `*_with` seams with a
//! `toolset_of` lookup, so these tests never touch the global singleton
//! except where the production wrapper is pinned on unregistered names.

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};

use hermes_tools::tool_search_catalog::{
    bm25_score, build_catalog, build_catalog_listing_with_form_with,
    build_catalog_with_lookup, classify_source_with, corpus_stats, entry_search_text,
    gate_token, hidden_declared_sources, hidden_declared_sources_with, listing_group_label,
    required_term_coverage, search_catalog, short_desc, short_desc_with_max, tokenize,
    BRIDGE_TOOL_NAMES, CATALOG_SUMMARY_MAX_CHARS, CHARS_PER_TOKEN, MIN_ANSWERABLE_TERMS_FOR_COVERAGE,
    MIN_QUERY_TERM_COVERAGE, TOOL_CALL_NAME, TOOL_DESCRIBE_NAME, TOOL_SEARCH_NAME,
};

fn td(name: &str, description: &str, props: Vec<&str>) -> Value {
    let mut properties = serde_json::Map::new();
    for p in props {
        properties.insert(p.to_string(), json!({"type": "string"}));
    }
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {"type": "object", "properties": properties},
        }
    })
}

fn lookup_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(n, ts)| (n.to_string(), ts.to_string()))
        .collect()
}

fn catalog_from(defs: &[Value], map: &HashMap<String, String>) -> Vec<hermes_tools::tool_search_catalog::CatalogEntry> {
    build_catalog_with_lookup(defs, &|n| map.get(n).cloned())
}

fn issue_defs() -> (Vec<Value>, HashMap<String, String>) {
    let defs = vec![
        td(
            "mq_linear_create_issue",
            "Create a new issue in a team.",
            vec!["title", "team"],
        ),
        td(
            "mq_linear_list_issues",
            "List issues in the workspace.",
            vec!["query"],
        ),
        td(
            "mq_slack_post_message",
            "Post a message to a channel.",
            vec!["channel", "text"],
        ),
    ];
    let map = lookup_of(&[
        ("mq_linear_create_issue", "mcp-mq-linear"),
        ("mq_linear_list_issues", "mcp-mq-linear"),
        ("mq_slack_post_message", "mcp-mq-slack"),
    ]);
    (defs, map)
}

// ── constants ────────────────────────────────────────────────────────────

#[test]
fn bridge_constants_have_expected_values() {
    assert_eq!(TOOL_SEARCH_NAME, "tool_search");
    assert_eq!(TOOL_DESCRIBE_NAME, "tool_describe");
    assert_eq!(TOOL_CALL_NAME, "tool_call");
    assert_eq!(BRIDGE_TOOL_NAMES, ["tool_search", "tool_describe", "tool_call"]);
    assert_eq!(CHARS_PER_TOKEN, 4.0);
    assert_eq!(CATALOG_SUMMARY_MAX_CHARS, 80);
    assert_eq!(MIN_QUERY_TERM_COVERAGE, 0.5);
    assert_eq!(MIN_ANSWERABLE_TERMS_FOR_COVERAGE, 4);
}

// ── stemming / tokenization ──────────────────────────────────────────────

#[test]
fn tokenize_stems_index_and_query_identically() {
    // Upstream: same stem on both sides is the whole contract.
    assert_eq!(tokenize("issues"), tokenize("issue"));
    assert_eq!(tokenize("creating messages"), tokenize("create message"));
    assert!(!tokenize("issues").is_empty());
}

#[test]
fn tokenize_splits_on_underscores_and_lowercases() {
    // `create_issue` indexes as ["creat","issu"], not one token.
    let toks = tokenize("Create_Issue");
    assert!(toks.len() >= 2);
    assert_eq!(toks, tokenize("create issue"));
    assert!(tokenize("").is_empty());
}

#[test]
fn plural_query_finds_singular_tool_name() {
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    let names: Vec<_> = search_catalog(&catalog, "issues", 5, None)
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert!(names.contains(&"mq_linear_create_issue".to_string()));
    assert!(names.contains(&"mq_linear_list_issues".to_string()));
}

#[test]
fn rarest_query_token_gates_admission() {
    // 'slack' is in one tool, 'issue'/'linear' in two: only the slack tool comes back.
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    let names: Vec<_> = search_catalog(&catalog, "linear issue slack", 5, None)
        .iter()
        .map(|e| e.name.clone())
        .collect();
    assert_eq!(names, vec!["mq_slack_post_message".to_string()]);
}

#[test]
fn token_no_document_carries_admits_nothing() {
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    assert!(search_catalog(&catalog, "post gmail message", 5, None).is_empty());
}

#[test]
fn parallel_tokenize_search_is_deterministic() {
    let (defs, map) = issue_defs();
    let map = Arc::new(map);
    let defs = Arc::new(defs);
    let catalog = catalog_from(&defs, &map);
    let expected: Vec<(Vec<String>, Vec<String>)> = ["issues", "post slack message", "meetings"]
        .iter()
        .map(|q| {
            (
                tokenize(q),
                search_catalog(&catalog, q, 3, None)
                    .iter()
                    .map(|e| e.name.clone())
                    .collect(),
            )
        })
        .collect();
    let handles: Vec<_> = (0..32)
        .map(|i| {
            let defs = defs.clone();
            let map = map.clone();
            std::thread::spawn(move || {
                let queries = ["issues", "post slack message", "meetings"];
                let q = queries[i % queries.len()];
                let catalog = catalog_from(&defs, &map);
                (
                    tokenize(q),
                    search_catalog(&catalog, q, 3, None)
                        .iter()
                        .map(|e| e.name.clone())
                        .collect::<Vec<_>>(),
                )
            })
        })
        .collect();
    for (i, h) in handles.into_iter().enumerate() {
        let (toks, names) = h.join().expect("thread");
        assert_eq!((toks, names), expected[i % expected.len()]);
    }
}

#[test]
fn stem_is_deterministic_for_unique_tokens_across_threads() {
    // Unique tokens bypass any cache; parallel stems must equal the baseline.
    use hermes_tools::tool_search_catalog::stem_word;
    let words = ["issues", "creating", "meetings", "categories", "searching"];
    let baseline: Vec<Vec<String>> = (0..64)
        .map(|salt| {
            words
                .iter()
                .enumerate()
                .map(|(i, w)| stem_word(&format!("{w}x{salt}n{i}")))
                .collect()
        })
        .collect();
    let handles: Vec<_> = (0..64)
        .map(|salt| {
            std::thread::spawn(move || {
                words
                    .iter()
                    .enumerate()
                    .map(|(i, w)| stem_word(&format!("{w}x{salt}n{i}")))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    for (salt, h) in handles.into_iter().enumerate() {
        assert_eq!(h.join().expect("thread"), baseline[salt]);
    }
}

// ── ranking ──────────────────────────────────────────────────────────────

#[test]
fn exact_name_beats_longer_siblings() {
    let defs = vec![
        td("github_create_issue", "Create a new issue with a title and body.", vec![]),
        td("github_create_issue_comment", "Comment.", vec![]),
        td("github_create_issue_label", "Label.", vec![]),
    ];
    let map = lookup_of(&[
        ("github_create_issue", "mcp-github"),
        ("github_create_issue_comment", "mcp-github"),
        ("github_create_issue_label", "mcp-github"),
    ]);
    let catalog = catalog_from(&defs, &map);
    let hits = search_catalog(&catalog, "github_create_issue", 1, None);
    assert_eq!(hits, vec![catalog[0].clone()]);
}

#[test]
fn exact_short_name_beats_prefixed_names() {
    let defs = vec![
        td("list", "List one item.", vec![]),
        td("list_x", "List x.", vec![]),
        td("list_all_the_open_items", "List every open item.", vec![]),
    ];
    let catalog = catalog_from(&defs, &HashMap::new());
    let hits = search_catalog(&catalog, "list", 1, None);
    assert_eq!(hits, vec![catalog[0].clone()]);
}

#[test]
fn precomputed_corpus_stats_preserve_results() {
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    let expected = search_catalog(&catalog, "create issues", 3, None);
    let stats = corpus_stats(&catalog);
    let actual = search_catalog(&catalog, "create issues", 3, Some(&stats));
    assert_eq!(actual, expected);
}

#[test]
fn search_respects_limit() {
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    let hits = search_catalog(&catalog, "linear issue", 1, None);
    assert!(hits.len() <= 1);
}

#[test]
fn empty_inputs_return_empty() {
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    assert!(search_catalog(&catalog, "", 5, None).is_empty());
    assert!(search_catalog(&catalog, "   ", 5, None).is_empty());
    assert!(search_catalog(&catalog, "issues", 0, None).is_empty());
    let empty: Vec<hermes_tools::tool_search_catalog::CatalogEntry> = Vec::new();
    assert!(search_catalog(&empty, "issues", 5, None).is_empty());
}

// ── relevance floor ──────────────────────────────────────────────────────

fn relevance_catalog() -> (Vec<Value>, HashMap<String, String>) {
    let defs = vec![
        td(
            "github_rerun_failed_workflow_run_jobs",
            "Re-run failed jobs in a workflow run",
            vec!["run_id"],
        ),
        td(
            "github_create_issue",
            "Open a new issue in a GitHub repository",
            vec!["title", "body"],
        ),
        td(
            "github_list_issues",
            "List issues in a repository",
            vec!["repo"],
        ),
        td(
            "slack_send_message",
            "Post a message into a Slack channel",
            vec!["channel", "text"],
        ),
        td(
            "gist_save_snippet",
            "Save a shell command snippet as a gist",
            vec!["content"],
        ),
        td("codeql_scan", "Scan code for vulnerabilities and execute analysis", vec!["repo"]),
    ];
    (defs, HashMap::new())
}

#[test]
fn incidental_single_term_match_is_filtered() {
    let (defs, map) = relevance_catalog();
    let catalog = catalog_from(&defs, &map);
    assert!(search_catalog(&catalog, "run shell command execute code", 5, None).is_empty());
}

#[test]
fn short_queries_are_untouched() {
    let (defs, map) = relevance_catalog();
    let catalog = catalog_from(&defs, &map);
    let hits = search_catalog(&catalog, "list issues", 5, None);
    assert!(hits.iter().any(|h| h.name == "github_list_issues"));
    let hits = search_catalog(&catalog, "send message", 5, None);
    assert!(hits.iter().any(|h| h.name == "slack_send_message"));
}

#[test]
fn long_query_with_real_coverage_still_matches() {
    let (defs, map) = relevance_catalog();
    let catalog = catalog_from(&defs, &map);
    let hits = search_catalog(&catalog, "create issue github repository title", 5, None);
    assert!(!hits.is_empty());
    assert_eq!(hits[0].name, "github_create_issue");
    assert!(!hits.iter().any(|h| h.name == "github_rerun_failed_workflow_run_jobs"));
}

#[test]
fn exact_name_match_bypasses_coverage() {
    let (defs, map) = relevance_catalog();
    let catalog = catalog_from(&defs, &map);
    let hits = search_catalog(&catalog, "github_create_issue", 5, None);
    assert!(!hits.is_empty());
    assert_eq!(hits[0].name, "github_create_issue");
}

// ── coverage + gate + bm25 units ─────────────────────────────────────────

#[test]
fn required_term_coverage_has_floor_and_half_rate() {
    assert_eq!(required_term_coverage(0), 1);
    assert_eq!(required_term_coverage(3), 1);
    assert_eq!(required_term_coverage(4), 2);
    assert_eq!(required_term_coverage(5), 3);
    assert_eq!(required_term_coverage(6), 3);
}

#[test]
fn gate_token_picks_highest_idf() {
    // 'rare' appears once, 'common' everywhere: the gate is the rare word.
    let defs = vec![
        td("a_tool", "common word here", vec![]),
        td("b_tool", "common word here", vec![]),
        td("c_tool", "common word rare here", vec![]),
    ];
    let catalog = catalog_from(&defs, &HashMap::new());
    let stats = corpus_stats(&catalog);
    let gate = gate_token(&tokenize("common rare"), &stats.doc_freq, stats.n_docs);
    assert_eq!(gate, tokenize("rare")[0]);
}

#[test]
fn bm25_scores_matches_above_zero_and_misses_at_zero() {
    let defs = vec![td("alpha_tool", "alpha beta gamma", vec![])];
    let catalog = catalog_from(&defs, &HashMap::new());
    let stats = corpus_stats(&catalog);
    let hit = bm25_score(
        &tokenize("alpha"),
        &catalog[0].tokens,
        &stats.doc_lengths,
        stats.avg_dl,
        &stats.doc_freq,
        stats.n_docs,
    );
    assert!(hit > 0.0);
    let miss = bm25_score(
        &tokenize("zzzqqq"),
        &catalog[0].tokens,
        &stats.doc_lengths,
        stats.avg_dl,
        &stats.doc_freq,
        stats.n_docs,
    );
    assert_eq!(miss, 0.0);
}

#[test]
fn corpus_stats_count_tokens_and_docs() {
    let (defs, map) = issue_defs();
    let catalog = catalog_from(&defs, &map);
    let stats = corpus_stats(&catalog);
    assert_eq!(stats.n_docs, 3);
    assert_eq!(stats.doc_lengths.len(), 3);
    assert!(stats.avg_dl > 0.0);
    assert!(!stats.doc_freq.is_empty());
}

// ── search text / classification ─────────────────────────────────────────

#[test]
fn entry_search_text_drops_mcp_prefix_and_adds_source_label() {
    let def = td("mcp__linear__get_issue", "Get an issue.", vec!["id"]);
    let text = entry_search_text(&def, "linear");
    assert!(!text.split_whitespace().any(|w| w == "mcp__"));
    assert!(text.contains("linear"));
    assert!(text.contains("Get an issue."));
    assert!(text.contains("id"));
    // Label already in the name words is not duplicated.
    let dup = entry_search_text(&td("linear_list", "List.", vec![]), "linear");
    assert_eq!(dup.split_whitespace().filter(|w| *w == "linear").count(), 1);
}

#[test]
fn classify_source_sorts_mcp_plugin_other() {
    let map = lookup_of(&[("a", "mcp-github"), ("b", "kanban")]);
    assert_eq!(
        classify_source_with("a", &|n| map.get(n).cloned()),
        ("mcp".to_string(), "mcp-github".to_string())
    );
    assert_eq!(
        classify_source_with("b", &|n| map.get(n).cloned()),
        ("plugin".to_string(), "kanban".to_string())
    );
    assert_eq!(
        classify_source_with("missing", &|n| map.get(n).cloned()),
        ("other".to_string(), String::new())
    );
}

#[test]
fn build_catalog_skips_nameless_and_indexes_source_label() {
    let defs = vec![
        td("", "No name.", vec![]),
        td("create_issue", "Make an issue.", vec![]),
    ];
    let map = lookup_of(&[("create_issue", "mcp-linear")]);
    let catalog = catalog_from(&defs, &map);
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].source, "mcp");
    assert_eq!(catalog[0].source_name, "mcp-linear");
    // The human label is indexed, so a service-name query reaches the tool.
    let hits = search_catalog(&catalog, "linear", 5, None);
    assert_eq!(hits.len(), 1);
    // The `mcp__` prefix is never indexed.
    let prefixed = vec![td("mcp__linear__get_issue", "Get.", vec![])];
    let cat2 = catalog_from(&prefixed, &HashMap::new());
    assert!(search_catalog(&cat2, "mcp", 5, None).is_empty());
}

#[test]
fn production_build_catalog_handles_unregistered_names() {
    // Unregistered names classify as other without touching the singleton.
    let defs = vec![td("tsc_unique_unregistered_xyz", "Probe.", vec![])];
    let catalog = build_catalog(&defs);
    assert_eq!(catalog.len(), 1);
    assert_eq!(catalog[0].source, "other");
    assert!(catalog[0].tokens.contains(&tokenize("probe")[0]));
}

// ── short descriptions ───────────────────────────────────────────────────

#[test]
fn short_desc_keeps_first_sentence_only() {
    assert_eq!(short_desc("Do the thing. Then do more."), "Do the thing.");
    assert_eq!(short_desc("Bang! Next."), "Bang!");
    assert_eq!(short_desc("Really? Yes."), "Really?");
}

#[test]
fn short_desc_ignores_abbreviations() {
    assert_eq!(short_desc("Use e.g. this tool. Then more."), "Use e.g. this tool.");
    assert_eq!(short_desc("Such i.e. cases. Next."), "Such i.e. cases.");
    assert_eq!(short_desc("And etc. things. Next."), "And etc. things.");
}

#[test]
fn short_desc_clips_on_word_boundary_with_ellipsis() {
    let long = format!("{} extra words here.", "w".repeat(200));
    let line = short_desc(&long);
    assert!(line.ends_with('…'));
    assert!(line.chars().count() <= CATALOG_SUMMARY_MAX_CHARS + 1);
    assert!(!line.ends_with(" …"));
    // No trailing cut punctuation before the ellipsis.
    let without_ellipsis = line.strip_suffix('…').unwrap_or(&line);
    assert!(!without_ellipsis.ends_with(|c| c == ',' || c == ';' || c == ':' || c == ' '));
}

#[test]
fn short_desc_with_max_honors_cap() {
    assert_eq!(short_desc_with_max("One. Two.", 4), "One.");
    assert_eq!(short_desc(""), "");
    assert_eq!(short_desc("No sentence end"), "No sentence end");
}

// ── group labels ─────────────────────────────────────────────────────────

#[test]
fn listing_group_label_strips_mcp_prefix() {
    assert_eq!(listing_group_label("mcp-github"), "github");
    assert_eq!(listing_group_label("kanban"), "kanban");
    assert_eq!(listing_group_label(""), "other");
}

// ── hidden declared sources ──────────────────────────────────────────────

#[test]
fn hidden_declared_sources_filters_to_fully_hidden_declared_servers() {
    let entries = vec![
        ("mcp-gamma".to_string(), Some(false)),
        ("mcp-gamma".to_string(), Some(false)),
        ("mcp-beta".to_string(), Some(false)),
        ("mcp-alpha".to_string(), Some(true)),
        ("mcp-alpha".to_string(), Some(false)),
        ("mcp-nocheck".to_string(), None),
        ("plugin-x".to_string(), Some(false)),
    ];
    let rows = hidden_declared_sources_with(
        &entries,
        &|s| s == "gamma" || s == "beta" || s == "alpha" || s == "nocheck",
        &|s| {
            if s == "beta" {
                None
            } else {
                Some(format!("{s} is down"))
            }
        },
    );
    // alpha has an available tool, nocheck has no check (available), beta has
    // no details: only gamma survives.
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].name, "gamma");
    assert_eq!(rows[0].tool_count, Some(2));
    assert_eq!(rows[0].unavailable, "gamma is down");
    // Undeclared servers never surface even when fully hidden.
    let rows2 = hidden_declared_sources_with(
        &[("mcp-gamma".to_string(), Some(false))],
        &|_| false,
        &|s| Some(format!("{s} down")),
    );
    assert!(rows2.is_empty());
}

#[test]
fn hidden_declared_sources_sorted_by_server() {
    let entries = vec![
        ("mcp-zulu".to_string(), Some(false)),
        ("mcp-alpha".to_string(), Some(false)),
    ];
    let rows = hidden_declared_sources_with(
        &entries,
        &|_| true,
        &|s| Some(format!("{s} down")),
    );
    assert_eq!(rows.iter().map(|r| r.name.clone()).collect::<Vec<_>>(), vec!["alpha", "zulu"]);
}

#[test]
fn production_hidden_declared_sources_is_empty_without_platform() {
    // Platform declaration/liveness crates are unported; the wrapper fails open.
    assert!(hidden_declared_sources().is_empty());
}

// ── budgeted listing ─────────────────────────────────────────────────────

fn listing_toolset(name: &str) -> Option<String> {
    if let Some(rest) = name.strip_prefix("layouthuge_op_") {
        let _ = rest;
        Some("mcp-layouthuge".to_string())
    } else if name.starts_with("layoutsmall_") {
        Some("mcp-layoutsmall".to_string())
    } else if name.starts_with("layoutpair_") {
        Some("mcp-layoutpair".to_string())
    } else if name.starts_with("layoutsolo_") {
        Some("mcp-layoutsolo".to_string())
    } else {
        None
    }
}

#[test]
fn collapsing_one_huge_server_leaves_the_others_their_descriptions() {
    let mut defs: Vec<Value> = (0..800)
        .map(|i| td(&format!("layouthuge_op_{i:04}"), "Do a huge-server thing.", vec![]))
        .collect();
    defs.push(td("layoutsmall_render", "Render the current scene to a file.", vec![]));
    defs.push(td("layoutsmall_inspect", "Summarize the objects in the scene.", vec![]));
    let (text, form) =
        build_catalog_listing_with_form_with(&defs, &[], &listing_toolset, 1000);
    let text = text.expect("fits in mixed form");
    assert_eq!(form, "mixed");
    assert!(text.contains("layouthuge (800 tools — names not listed"));
    assert!(text
        .split('\n')
        .any(|l| l == "- layoutsmall_render: Render the current scene to a file."));
    assert!(!text.contains("layouthuge_op_0000"));
}

#[test]
fn single_tool_groups_render_without_a_count_heading() {
    let defs = vec![
        td("layoutpair_b", "Second paired tool.", vec![]),
        td("layoutpair_a", "First paired tool.", vec![]),
        td("layoutsolo_only", "The only solo tool.", vec![]),
    ];
    let (text, form) =
        build_catalog_listing_with_form_with(&defs, &[], &listing_toolset, 4000);
    let text = text.expect("fits");
    assert_eq!(form, "full");
    let lines: Vec<&str> = text.split('\n').collect();
    assert_eq!(
        lines[1..],
        [
            "- layoutsolo_only: The only solo tool.",
            "layoutpair tools (2):",
            "- layoutpair_a: First paired tool.",
            "- layoutpair_b: Second paired tool.",
        ]
    );
}

#[test]
fn empty_listing_is_none() {
    let (text, form) = build_catalog_listing_with_form_with(&[], &[], &|_| None, 4000);
    assert!(text.is_none());
    assert_eq!(form, "none");
}

#[test]
fn listing_is_byte_stable_and_sorted() {
    let defs = vec![
        td("zeta_tool", "Zeta.", vec![]),
        td("alpha_tool", "Alpha.", vec![]),
    ];
    let toolset = |_: &str| Some("mcp-demo".to_string());
    let (a, fa) = build_catalog_listing_with_form_with(&defs, &[], &toolset, 4000);
    let (b, fb) = build_catalog_listing_with_form_with(&defs, &[], &toolset, 4000);
    assert_eq!((a.clone(), fa.clone()), (b.clone(), fb.clone()));
    let text = a.expect("fits");
    // Tools sorted within the group.
    let alpha_pos = text.find("alpha_tool").expect("alpha");
    let zeta_pos = text.find("zeta_tool").expect("zeta");
    assert!(alpha_pos < zeta_pos);
}

#[test]
fn listing_renders_hidden_servers_after_available_groups() {
    use hermes_tools::tool_search_catalog::HiddenSourceRow;
    let defs = vec![td("zeta_tool", "Zeta.", vec![])];
    let toolset = |_: &str| Some("mcp-zeta".to_string());
    let hidden = vec![HiddenSourceRow {
        name: "aaa-hidden".to_string(),
        tool_count: Some(3),
        unavailable: "backend is down".to_string(),
    }];
    let (text, form) =
        build_catalog_listing_with_form_with(&defs, &hidden, &toolset, 4000);
    let text = text.expect("fits");
    assert_eq!(form, "full");
    let hidden_pos = text.find("aaa-hidden (3 tools unavailable: backend is down)").expect("hidden");
    let avail_pos = text.find("zeta_tool").expect("available");
    // Sorted labels: hidden "aaa-hidden" sorts before available "zeta".
    assert!(hidden_pos < avail_pos);
}
