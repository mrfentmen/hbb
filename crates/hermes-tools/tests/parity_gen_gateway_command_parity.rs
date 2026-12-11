//! Parity oracles for `scripts/gen_gateway_command_parity.py` @ a6d60ed (280 LOC).
//!
//! Mirrors upstream `tests/hermes_cli/test_gateway_command_parity.py` @ a6d60ed (43 LOC):
//! the committed table is generated from the code, every registry command has a row, the
//! per-session toggles read `control` with the gateway-handler note, and the ACP column is the
//! table `ROUTES` dispatches. Live collection (authority handlers, `command_verdict`,
//! `HermesCLI._slash_handler`, Ink/Desktop sources, sidecar scans) needs the Python tree, so
//! these tests drive the pure seams directly with the same shapes upstream uses.
//!
//! DEFERRED (unported subsystem): `_served_methods`, `_ink_commands`/`_desktop_specs`/
//! `_sidecar_live_session_methods` file reads, `ws_legacy_fallback` import, and `OUT` writes stay
//! in the script; the maps and sets below are the input seams (deferred — agent execution
//! disabled; CI runs `cargo test`).

use std::collections::{BTreeMap, BTreeSet};

use hermes_tools::gen_gateway_command_parity::{
    acp_cell, check, classic_cell, desktop_cell, gateway_cell, ink_cell,
    ink_table_from_files, parse_desktop_specs, parse_live_session_methods, port_note,
    render, rpc_cell, should_check, CommandDef, RpcFallback, Table, HEADER, OUT_REL, TOGGLES,
};

fn fallback() -> RpcFallback {
    RpcFallback::new(
        &["session.", "prompt.", "message."],
        &[
            "session.most_recent",
            "session.active_list",
            "session.events.stats",
            "session.foreign.list",
            "session.foreign.preview",
            "session.foreign.import",
        ],
    )
}

fn served() -> BTreeSet<String> {
    ["session.info", "session.mutate", "session.list", "prompt.submit"]
        .iter()
        .map(|m| m.to_string())
        .collect()
}

fn toggle_registry() -> Vec<CommandDef> {
    let mut commands: Vec<CommandDef> = TOGGLES
        .iter()
        .map(|name| CommandDef::new(name, &[], false, false, None))
        .collect();
    commands.push(CommandDef::new("usage", &[], false, false, None));
    commands.push(CommandDef::new("status", &[], false, false, None));
    commands
}

fn toggle_inputs() -> (
    BTreeMap<String, String>,
    BTreeMap<String, String>,
    BTreeMap<String, (String, String)>,
    BTreeMap<String, (String, String)>,
    BTreeSet<String>,
    BTreeSet<String>,
    BTreeMap<String, String>,
) {
    let mut verdicts = BTreeMap::new();
    let mut handlers = BTreeMap::new();
    for cmd in toggle_registry() {
        verdicts.insert(cmd.name.clone(), "control".to_string());
        handlers.insert(cmd.name.clone(), "on_toggle".to_string());
    }
    verdicts.insert("usage".to_string(), "refused".to_string());
    verdicts.insert("status".to_string(), "refused".to_string());
    handlers.insert("status".to_string(), "on_status".to_string());
    (
        verdicts,
        handlers,
        BTreeMap::new(),
        BTreeMap::new(),
        served(),
        BTreeSet::new(),
        BTreeMap::new(),
    )
}

// ── Upstream test 1: committed table matches every client verdict ───────────

#[test]
fn committed_parity_table_matches_every_client_verdict() {
    let commands = toggle_registry();
    let (verdicts, handlers, ink, specs, served, live, routes) = toggle_inputs();
    let fb = fallback();
    let table = Table {
        verdicts: &verdicts,
        handlers: &handlers,
        ink: &ink,
        specs: &specs,
        served: &served,
        live: &live,
        fallback: &fb,
        routes: &routes,
    };
    let rendered = render(&commands, &table);
    // The committed file equals the render; drift fails the gate.
    assert_eq!(check(&rendered, &rendered), 0);
    assert_eq!(check("stale", &rendered), 1);
    assert!(rendered.starts_with(HEADER));
    assert_eq!(
        OUT_REL,
        "website/docs/developer-guide/gateway-command-parity.md"
    );
    let rows: Vec<&str> = rendered
        .lines()
        .filter(|line| line.starts_with("| `/"))
        .collect();
    assert_eq!(rows.len(), commands.len());
    // Per-session settings run their gateway handler for a local session.
    for name in TOGGLES {
        let row = rows
            .iter()
            .find(|line| line.starts_with(&format!("| `/{name}`")))
            .unwrap_or_else(|| panic!("missing row for /{name}"));
        let gateway = row.split(" | ").nth(1).unwrap_or("");
        assert_eq!(gateway, "control", "{row}");
        assert!(
            row.contains("per-session setting (gateway handler)"),
            "{row}"
        );
    }
    // `usage` is refused upstream yet documented as a read of its bare form.
    let usage = rows
        .iter()
        .find(|line| line.starts_with("| `/usage`"))
        .expect("usage row");
    assert!(usage.contains("read (bare only (`reset` refused))"), "{usage}");
    // TUI reads carry the sidecar prefix in Notes.
    let status = rows
        .iter()
        .find(|line| line.starts_with("| `/status`"))
        .expect("status row");
    assert!(status.contains("TUI session: main's `Hermes TUI Status`"), "{status}");
}

// ── Upstream test 2: ACP column is the table ACP dispatch reads ─────────────

#[test]
fn acp_column_is_the_table_acp_dispatch_reads() {
    let mut routes = BTreeMap::new();
    routes.insert("undo".to_string(), "session.mutate rewind".to_string());
    assert_eq!(acp_cell("undo", "refused", &routes), "session.mutate rewind");
    routes.insert("undo".to_string(), "moved route".to_string());
    assert_eq!(acp_cell("undo", "refused", &routes), "moved route");
    routes.remove("undo");
    assert_eq!(acp_cell("undo", "refused", &routes), "slash.exec: refused");
    assert_eq!(acp_cell("undo", "read", &routes), "slash.exec");
}

// ── gateway_cell verdict matrix ─────────────────────────────────────────────

#[test]
fn gateway_verdicts_follow_read_forms() {
    assert_eq!(gateway_cell("status", "read"), "read");
    assert_eq!(
        gateway_cell("memory", "read"),
        "read (bare / `pending`)"
    );
    assert_eq!(
        gateway_cell("usage", "refused"),
        "read (bare only (`reset` refused))"
    );
    assert_eq!(gateway_cell("status", "refused"), "refused");
    assert_eq!(gateway_cell("fast", "control"), "control");
    assert_eq!(gateway_cell("unknown-cmd", "bogus"), "refused");
}

// ── classic_cell + port_note ────────────────────────────────────────────────

#[test]
fn classic_and_notes_name_the_cli_handler() {
    let start = CommandDef::new("start", &[], true, false, Some("messaging"));
    assert_eq!(
        classic_cell(&start, None),
        "messaging-only: unknown command"
    );
    assert_eq!(port_note(&start, &classic_cell(&start, None)), "messaging-only");
    let history = CommandDef::new("history", &[], false, true, None);
    assert_eq!(
        classic_cell(&history, Some("on_history")),
        "HermesCLI.on_history"
    );
    assert_eq!(
        port_note(&history, "HermesCLI.on_history"),
        "client-local (cli_only)"
    );
    let unknown = CommandDef::new("zzz", &[], false, false, None);
    assert_eq!(classic_cell(&unknown, None), "unknown command");
    let save = CommandDef::new("save", &[], false, false, None);
    assert!(port_note(&save, "HermesCLI.on_save").contains("gateway host"));
    let status = CommandDef::new("status", &[], false, false, None);
    assert_eq!(
        port_note(&status, "HermesCLI.on_status"),
        "TUI session: main's `Hermes TUI Status`"
    );
}

// ── Ink table parsing and cells ─────────────────────────────────────────────

const INK_TS: &str = "header\n  {\n    name: 'plain'\n  },\n  {\n    name: 'calls'\n    rpc('session.info')\n  },\n  {\n    name: 'canon'\n    isCanonical\n  },\n  {\n    name: 'pref'\n    rpc('session.info')\n    saveDisplayPref(\n  },\n  {\n    name: 'voice'\n    aliases: ['v']\n    request('session.info')\n    notAvailable', 'voice tts')\n  },\n  {\n    name: 'gated'\n    rpc('prompt.submit')\n    canonical.controls.notAvailable\n  },\n";

#[test]
fn ink_table_parses_names_and_aliases_first_wins() {
    let table = ink_table_from_files(&[INK_TS]);
    assert_eq!(table["plain"].0, "plain");
    assert_eq!(table["v"].0, "voice");
    assert!(table["calls"].1.contains("session.info"));
}

#[test]
fn ink_cells_follow_block_routes() {
    let table = ink_table_from_files(&[INK_TS]);
    let served = served();
    let live = BTreeSet::new();
    let fb = fallback();
    let plain = CommandDef::new("plain", &[], false, false, None);
    assert_eq!(
        ink_cell(&plain, "read", &table, &served, &live, &fb),
        "local"
    );
    let canon = CommandDef::new("canon", &[], false, false, None);
    assert_eq!(
        ink_cell(&canon, "read", &table, &served, &live, &fb),
        "canonical route"
    );
    let pref = CommandDef::new("pref", &[], false, false, None);
    assert_eq!(
        ink_cell(&pref, "read", &table, &served, &live, &fb),
        "session.info (preference not saved)"
    );
    let voice = CommandDef::new("voice", &["v"], false, false, None);
    assert_eq!(
        ink_cell(&voice, "read", &table, &served, &live, &fb),
        "session.info; `tts` refused"
    );
    let gated = CommandDef::new("gated", &[], false, false, None);
    assert_eq!(
        ink_cell(&gated, "refused", &table, &served, &live, &fb),
        "refused: not available yet"
    );
    let missing = CommandDef::new("nope", &[], false, false, None);
    assert_eq!(
        ink_cell(&missing, "refused", &table, &served, &live, &fb),
        "slash.exec: refused"
    );
    assert_eq!(
        ink_cell(&missing, "read", &table, &served, &live, &fb),
        "slash.exec"
    );
}

// ── rpc_cell fallback ladder ────────────────────────────────────────────────

#[test]
fn rpc_broken_and_sidecar_paths_match_upstream() {
    let fb = fallback();
    let served = served();
    let broken: BTreeSet<String> = ["session.list".to_string()].into_iter().collect();
    assert_eq!(
        rpc_cell(&broken, &BTreeSet::new(), &BTreeSet::new(), &fb),
        "**broken**: session.list (-32601)"
    );
    let live: BTreeSet<String> = ["tui.live".to_string()].into_iter().collect();
    let unbound: BTreeSet<String> = ["tui.live".to_string()].into_iter().collect();
    assert_eq!(
        rpc_cell(&unbound, &BTreeSet::new(), &live, &fb),
        "**broken**: tui.live (4001 session not found)"
    );
    let mixed: BTreeSet<String> = ["session.info".to_string(), "sidecar.only".to_string()]
        .into_iter()
        .collect();
    assert_eq!(
        rpc_cell(&mixed, &served, &BTreeSet::new(), &fb),
        "session.info; sidecar: sidecar.only"
    );
}

#[test]
fn live_session_scan_finds_threaded_handlers() {
    let texts = ["x = _rpc(\"session.title\", live_session=True)\n"];
    let live = parse_live_session_methods(&texts);
    assert!(live.contains("session.title"));
}

// ── Desktop specs and cells ─────────────────────────────────────────────────

const DESKTOP_TS: &str = "const DESKTOP_COMMAND_SPECS = [\n  {name: '/a', surface: rpc('session.info')},\n  {name: '/b', aliases: ['/bee'], surface: rpc('missing.verb')},\n  {name: '/c', surface: exec()},\n  {name: '/d', surface: action('review')},\n  {name: '/e', surface: picker()},\n]\n";

#[test]
fn desktop_cells_follow_specs_then_registry_dump() {
    let specs = parse_desktop_specs(DESKTOP_TS);
    assert_eq!(specs["/a"], ("rpc".to_string(), "session.info".to_string()));
    assert_eq!(specs["/bee"], ("rpc".to_string(), "missing.verb".to_string()));
    let served = served();
    let a = CommandDef::new("a", &[], false, false, None);
    assert_eq!(desktop_cell(&a, "read", &specs, &served), "rpc session.info");
    let b = CommandDef::new("b", &["bee"], false, false, None);
    assert_eq!(
        desktop_cell(&b, "read", &specs, &served),
        "slash.exec (rpc fallback)"
    );
    assert_eq!(
        desktop_cell(&b, "refused", &specs, &served),
        "slash.exec: refused"
    );
    let c = CommandDef::new("c", &[], false, false, None);
    assert_eq!(desktop_cell(&c, "read", &specs, &served), "slash.exec");
    let d = CommandDef::new("d", &[], false, false, None);
    assert_eq!(desktop_cell(&d, "read", &specs, &served), "action: review");
    let hidden = CommandDef::new("z", &[], false, false, Some("hidden"));
    assert_eq!(
        desktop_cell(&hidden, "refused", &specs, &served),
        "slash.exec: refused"
    );
    let reason = CommandDef::new("y", &[], false, false, Some("messaging"));
    assert_eq!(
        desktop_cell(&reason, "read", &specs, &served),
        "unavailable: messaging"
    );
}

// ── render shape: sorting, aliases, escaping, summary, argv ─────────────────

#[test]
fn render_sorts_aliases_escapes_and_counts() {
    let commands = vec![
        CommandDef::new("b", &["bee"], false, false, None),
        CommandDef::new("a|x", &[], false, false, None),
    ];
    let verdicts = BTreeMap::new();
    let handlers = BTreeMap::new();
    let ink = BTreeMap::new();
    let specs = BTreeMap::new();
    let served = BTreeSet::new();
    let live = BTreeSet::new();
    let fb = fallback();
    let routes = BTreeMap::new();
    let table = Table {
        verdicts: &verdicts,
        handlers: &handlers,
        ink: &ink,
        specs: &specs,
        served: &served,
        live: &live,
        fallback: &fb,
        routes: &routes,
    };
    let rendered = render(&commands, &table);
    let rows: Vec<&str> = rendered
        .lines()
        .filter(|line| line.starts_with("| `/"))
        .collect();
    assert_eq!(rows.len(), 2);
    assert!(rows[0].starts_with("| `/a\\|x`"), "{row}", row = rows[0]);
    assert!(rows[1].starts_with("| `/b` (`/bee`)"), "{row}", row = rows[1]);
    assert!(rendered.contains("2 registry commands: 2 refused."));
    assert!(should_check(&["prog", "--check"]));
    assert!(!should_check(&["prog"]));
}
