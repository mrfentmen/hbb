//! Parity oracles for `tools/gen_serve_handler_ledger.py` @ a6d60ed (228 LOC).
//!
//! Mirrors upstream `tests/hermes_cli/test_serve_handler_ledger.py` @ a6d60ed
//! (48 LOC): the ledger has one row per live serve handler, and RPC rows
//! follow the `/api/ws` dispatch tables. Live `_facts()` collection needs the
//! Python FastAPI app, so these tests drive [`Facts`] directly with the same
//! synthetic dispatch-table fixture upstream uses, plus route/namespace facts
//! covering the HTTP, DECISIONS, sorting, render, and doc paths.
//!
//! DEFERRED (unported subsystem): `_collect`/`_facts` subprocess collection,
//! `_surface_gates` FastAPI inspection, and file writes stay in the script;
//! [`Facts`] is the input seam. Checks that ran against the live app upstream
//! run here against equivalent synthetic facts (deferred — agent execution
//! disabled; CI runs `cargo test`).

use std::collections::{BTreeMap, BTreeSet};

use hermes_tools::gen_serve_handler_ledger::{
    apply_doc_block, check, doc_heading, facts_from_str, http_row, ledger_counts, render,
    render_doc, rows, DECISIONS, DECISION_VALUES, DOC_END, DOC_NOTE, DOC_START, Facts, RouteFacts,
};

fn dispatch_facts() -> Facts {
    Facts {
        routes: Vec::new(),
        legacy: vec![
            "pet.get".to_string(),
            "session.title".to_string(),
            "session.list".to_string(),
            "connectors.connect".to_string(),
        ],
        served: vec!["session.list".to_string(), "connectors.connect".to_string()],
        namespaces: Vec::new(),
        account_owned_fallback: vec!["connectors.connect".to_string()],
        refused: vec!["session.title".to_string()],
    }
}

fn full_facts() -> Facts {
    Facts {
        routes: vec![
            RouteFacts {
                path: "/api/profiles".to_string(),
                kind: "http".to_string(),
                methods: vec!["POST".to_string()],
                source: "hermes_cli.web_server:create_profile".to_string(),
                gates: Vec::new(),
            },
            RouteFacts {
                path: "/api/ws".to_string(),
                kind: "websocket".to_string(),
                methods: vec!["WS".to_string()],
                source: "hermes_cli.web_server:ws".to_string(),
                gates: Vec::new(),
            },
        ],
        legacy: vec![
            "pet.get".to_string(),
            "session.title".to_string(),
            "session.list".to_string(),
            "connectors.connect".to_string(),
            "profiles.create".to_string(),
        ],
        served: vec![
            "session.list".to_string(),
            "connectors.connect".to_string(),
            "profiles.create".to_string(),
        ],
        namespaces: vec!["plugin.example.echo".to_string()],
        account_owned_fallback: vec!["connectors.connect".to_string()],
        refused: vec!["session.title".to_string()],
    }
}

// ── Upstream test 2, verbatim fixture ─────────────────────────────────────

#[test]
fn rpc_rows_follow_the_ws_dispatch_tables() {
    let facts = dispatch_facts();
    let table = rows(&facts);
    let by_name: BTreeMap<String, &hermes_tools::gen_serve_handler_ledger::LedgerRow> =
        table.iter().map(|row| (row.handler.clone(), row)).collect();
    assert_eq!(by_name["session.list"].decision, "authority");
    assert!(
        by_name["pet.get"]
            .current_path
            .starts_with("legacy fallback"),
        "pet.get path: {}",
        by_name["pet.get"].current_path
    );
    assert!(
        by_name["session.title"]
            .current_path
            .starts_with("authority refuses (-32601)"),
        "session.title path: {}",
        by_name["session.title"].current_path
    );
    assert!(
        by_name["connectors.connect"]
            .current_path
            .contains("account-owned: legacy fallback"),
        "connectors.connect path: {}",
        by_name["connectors.connect"].current_path
    );
    let undecided: BTreeSet<&str> = ["pet.get", "session.title", "connectors.connect"]
        .into_iter()
        .map(|m| by_name[m].decision.as_str())
        .collect();
    assert_eq!(undecided, BTreeSet::from(["undecided"]));
    for row in by_name.values() {
        assert!(
            DECISION_VALUES.contains(&row.decision.as_str()),
            "decision {:?} not in {DECISION_VALUES:?}",
            row.decision
        );
    }
}

// ── Upstream test 1, adapted to synthetic facts ───────────────────────────

#[test]
fn ledger_lists_every_live_handler_once() {
    let facts = full_facts();
    let table = rows(&facts);
    let live: BTreeSet<&str> = table.iter().map(|row| row.handler.as_str()).collect();
    let listed: Vec<&str> = table.iter().map(|row| row.handler.as_str()).collect();
    assert_eq!(listed.len(), live.len(), "duplicate handlers listed");
    let mut sorted_live: Vec<&str> = live.iter().copied().collect();
    sorted_live.sort();
    let mut sorted_listed = listed.clone();
    sorted_listed.sort();
    assert_eq!(sorted_listed, sorted_live);
    // Union of legacy and served, plus routes and namespaces, all listed.
    for method in facts.legacy.iter().chain(facts.served.iter()) {
        assert!(live.contains(method.as_str()), "missing rpc {method}");
    }
    for name in &facts.namespaces {
        assert!(live.contains(name.as_str()), "missing namespace {name}");
    }
    // DECISIONS names a handler that still exists.
    for (handler, _, _) in DECISIONS {
        assert!(live.contains(handler), "DECISIONS names removed {handler}");
    }
    for (decision, _) in DECISIONS.iter().map(|(_, d, r)| (*d, *r)) {
        assert!(
            DECISION_VALUES.contains(&decision),
            "DECISIONS decision {decision:?} not in {DECISION_VALUES:?}"
        );
    }
}

#[test]
fn ledger_render_round_trip_matches_rows() {
    let facts = full_facts();
    let table = rows(&facts);
    let committed = render(&facts);
    let parsed: serde_json::Value = serde_json::from_str(&committed).unwrap();
    assert_eq!(parsed["generated_by"], "scripts/gen_serve_handler_ledger.py");
    assert_eq!(parsed["refs"], "#145171 (EP-1)");
    let decisions: Vec<&str> = parsed["decisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert_eq!(decisions, DECISION_VALUES);
    let handlers = parsed["handlers"].as_array().unwrap();
    assert_eq!(handlers.len(), table.len());
    for (json_row, row) in handlers.iter().zip(table.iter()) {
        assert_eq!(json_row["handler"], row.handler.as_str());
        assert_eq!(json_row["kind"], row.kind.as_str());
        assert_eq!(json_row["current_path"], row.current_path.as_str());
        assert_eq!(json_row["decision"], row.decision.as_str());
        assert_eq!(json_row["ref"], row.ref_.as_str());
    }
    // Byte shape: sorted header keys, handlers appended after refs.
    let order = ["\"counts\"", "\"decisions\"", "\"generated_by\"", "\"refs\"", "\"handlers\""];
    let mut pos = 0;
    for key in order {
        let at = committed[pos..].find(key).unwrap_or_else(|| panic!("{key} missing"));
        pos += at + key.len();
    }
    // Rows are compact single-line objects with sorted keys.
    let first_row_line = committed
        .lines()
        .find(|line| line.starts_with("  {"))
        .expect("no compact row line");
    let key_order = ["\"current_path\"", "\"decision\"", "\"handler\"", "\"kind\"", "\"ref\""];
    let mut row_pos = 0;
    for key in key_order {
        let at = first_row_line[row_pos..]
            .find(key)
            .unwrap_or_else(|| panic!("{key} missing in {first_row_line}"));
        row_pos += at + key.len();
    }
    // Header counts equal the row buckets.
    let expected = ledger_counts(&table);
    let counts = parsed["counts"].as_object().unwrap();
    assert_eq!(counts.len(), expected.len());
    for (kind, bucket) in &expected {
        let kinds = counts.get(kind).unwrap().as_object().unwrap();
        assert_eq!(kinds.len(), bucket.len());
        for (decision, n) in bucket {
            assert_eq!(kinds.get(decision).unwrap().as_u64().unwrap(), *n as u64);
        }
    }
    assert!(check(&committed, &seeded_doc(&facts), &facts).is_empty());
}

fn seeded_doc(facts: &Facts) -> String {
    let inner = format!("prefix\n{DOC_START}\nold\n{DOC_END}\nsuffix\n");
    apply_doc_block(&inner, &render_doc(facts)).unwrap()
}

#[test]
fn method_list_in_doc_stays_in_sync() {
    let facts = full_facts();
    let committed_doc = seeded_doc(&facts);
    assert!(
        committed_doc.contains(&render_doc(&facts)),
        "doc missing current method list"
    );
    assert!(check(&render(&facts), &committed_doc, &facts).is_empty());
}

// ── HTTP rows ─────────────────────────────────────────────────────────────

#[test]
fn http_row_carries_surface_gates() {
    let route = RouteFacts {
        path: "/api/x".to_string(),
        kind: "http".to_string(),
        methods: vec!["GET".to_string()],
        source: "mod:ep".to_string(),
        gates: vec!["admin".to_string(), "profiles".to_string()],
    };
    let dispatch = http_row(&route);
    assert_eq!(dispatch.current_path, "mod:ep; surface: admin, profiles");
    assert_eq!(dispatch.decision, "undecided");
    assert_eq!(dispatch.ref_, "");
}

#[test]
fn decisions_override_mechanical_defaults() {
    let table = rows(&full_facts());
    let by_name: BTreeMap<&str, _> = table.iter().map(|row| (row.handler.as_str(), row)).collect();
    assert_eq!(by_name["POST /api/profiles"].decision, "keep-host-wide");
    assert_eq!(by_name["POST /api/profiles"].ref_, "");
    // Served verb, yet reviewed host-wide.
    assert_eq!(by_name["profiles.create"].decision, "keep-host-wide");
}

#[test]
fn non_rpc_rows_sort_before_rpc_rows_by_handler() {
    let table = rows(&full_facts());
    let handlers: Vec<&str> = table.iter().map(|row| row.handler.as_str()).collect();
    let first_rpc = handlers.iter().position(|h| !h.contains(' ')).unwrap();
    assert!(table[..first_rpc].iter().all(|row| row.kind != "rpc"));
    assert!(table[first_rpc..].iter().all(|row| row.kind == "rpc"));
    let http_part: Vec<&str> = handlers[..first_rpc].to_vec();
    let mut sorted = http_part.clone();
    sorted.sort();
    assert_eq!(http_part, sorted);
    let rpc_part: Vec<&str> = handlers[first_rpc..].to_vec();
    let mut rpc_sorted = rpc_part.clone();
    rpc_sorted.sort();
    assert_eq!(rpc_part, rpc_sorted);
}

// ── Namespaces and doc groups ─────────────────────────────────────────────

#[test]
fn namespace_rows_are_authority_after_their_own_verbs() {
    let table = rows(&full_facts());
    let row = table
        .iter()
        .find(|row| row.handler == "plugin.example.echo")
        .unwrap();
    assert_eq!(row.kind, "rpc");
    assert_eq!(
        row.current_path,
        "authority (after its own verbs); standalone: unknown method"
    );
    assert_eq!(row.decision, "authority");
}

#[test]
fn render_doc_groups_every_rpc_row() {
    let facts = full_facts();
    let doc = render_doc(&facts);
    assert!(doc.starts_with(DOC_START));
    assert!(doc.ends_with(DOC_END));
    assert!(doc.contains(DOC_NOTE));
    // Every RPC row lands under its first-match heading.
    for row in rows(&facts).iter().filter(|row| row.kind == "rpc") {
        let heading = doc_heading(&row.current_path);
        let section: String = format!("**{heading}**");
        assert!(doc.contains(&section), "missing {heading} for {}", row.handler);
        assert!(doc.contains(&format!("`{}`", row.handler)));
    }
    // HTTP handlers never leak into the method list.
    assert!(!doc.contains("POST /api/profiles"));
    assert!(!doc.contains("WS /api/ws"));
}

// ── check / doc splice ────────────────────────────────────────────────────

#[test]
fn check_names_stale_outputs() {
    let facts = full_facts();
    let good_ledger = render(&facts);
    let good_doc = seeded_doc(&facts);
    assert!(check(&good_ledger, &good_doc, &facts).is_empty());
    assert_eq!(
        check("stale", &good_doc, &facts),
        vec!["tests/hermes_cli/serve_handler_ledger.json"]
    );
    assert_eq!(
        check(&good_ledger, "stale", &facts),
        vec!["website/docs/developer-guide/programmatic-integration.md"]
    );
}

#[test]
fn apply_doc_block_returns_none_without_markers() {
    let facts = full_facts();
    assert!(apply_doc_block("no markers here", &render_doc(&facts)).is_none());
    let only_start = format!("{DOC_START}\nbody without end");
    assert!(apply_doc_block(&only_start, &render_doc(&facts)).is_none());
}

// ── facts seam ────────────────────────────────────────────────────────────

#[test]
fn facts_from_str_parses_collect_shape() {
    let text = serde_json::json!({
        "routes": [
            {"path": "/api/a", "kind": "http", "methods": ["GET"], "source": "m:e", "gates": ["g"]},
        ],
        "legacy": ["a"],
        "served": ["a"],
        "account_owned_fallback": [],
        "refused": [],
    })
    .to_string();
    let facts = facts_from_str(&text).unwrap();
    assert!(facts.namespaces.is_empty());
    assert_eq!(facts.routes.len(), 1);
    assert_eq!(facts.routes[0].gates, vec!["g".to_string()]);
    let with_ns = serde_json::json!({
        "routes": [],
        "legacy": [],
        "served": [],
        "namespaces": ["plugin.example.echo"],
        "account_owned_fallback": [],
        "refused": [],
    })
    .to_string();
    assert_eq!(
        facts_from_str(&with_ns).unwrap().namespaces,
        vec!["plugin.example.echo".to_string()]
    );
    assert!(facts_from_str("not json").is_err());
    assert!(facts_from_str("{\"routes\": {}}").is_err());
}
