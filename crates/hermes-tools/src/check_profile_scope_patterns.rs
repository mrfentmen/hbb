//! Advisory lint: profile-scope hazard patterns on the lines a change adds.
//!
//! PARITY: `scripts/check_profile_scope_patterns.py` @ a6d60ed, over the
//! validated pattern set in `scripts/ci/profile_scope_patterns.json` (20
//! patterns, ids P05-P33 with gaps exactly as upstream).
//!
//! One Hermes process may serve many profiles, so `os.environ` and module
//! globals hold only the launch profile's values. Each pattern is a call-site
//! shape that turned out profile-sensitive at least once. The lint is advisory
//! by construction: it reports `file:line  <id>/<class>  why` per hit and the
//! exit status is always [`ADVISORY_EXIT_CODE`] (0), because most patterns have
//! legitimate sites.
//!
//! DOCUMENTED DIVERGENCES:
//! - Patterns are embedded from the JSON @ a6d60ed instead of read from disk
//!   at runtime; match semantics are the same.
//! - Python `re.MULTILINE` is `(?m)` on content patterns via fancy-regex (the
//!   std `regex` crate has no lookaround, and P25/P32 need it); path gates are
//!   compiled without it, exactly like upstream.
//! - `original_path` strips only the leading `hermes_agent/` package prefix,
//!   the only move the two path-gated patterns depend on. Full MOVES-table
//!   inversion lives in the Python compat layer.
//! - The git-diff plumbing (`added_lines_vs_base`, `_read`, `run`, the CLI) is
//!   not ported: the caller supplies texts and this crate ports file gating,
//!   text scanning, and advisory formatting.

use fancy_regex::Regex;
use once_cell::sync::Lazy;

/// Advisory exit status: findings never fail a change.
pub const ADVISORY_EXIT_CODE: i32 = 0;

const SUFFIXES: &[&str] = &[".py", ".ts", ".tsx"];
const SKIP_PREFIXES: &[&str] = &[
    "tests/",
    "website/",
    "skills/",
    "optional-skills/",
    "evals/",
    "scripts/",
    ".worktrees/",
];

struct Pattern {
    id: &'static str,
    class: &'static str,
    regex: &'static str,
    path_regex: Option<&'static str>,
    why: &'static str,
    scope_hint: &'static str,
}

/// PARITY: `scripts/ci/profile_scope_patterns.json` @ a6d60ed, order kept.
const PATTERNS: &[Pattern] = &[
    Pattern {
        id: "P05",
        class: "C2",
        regex: r#"subprocess\.(Popen|run|check_output)\([^)]*env\s*=\s*(os\.environ|dict\(os\.environ|\{\*\*os\.environ)|env\s*=\s*os\.environ\.copy\(\)|spawn\([^)]*env:\s*process\.env|env\s*=\s*dict\(os\.environ\)|\{\*\*os\.environ\}"#,
        path_regex: None,
        why: "Children inherit the launch process's HERMES_HOME and secrets: MCP stdio servers got the default vault, WhatsApp bridge.js ran the default's dm_policy, brv curated into the default's cloud account, execute_code skill scripts read the default's OAuth tokens. Four spawn sites fixed one at a time.",
        scope_hint: "Also grep the named builders: _build_child_env, _bridge_env, _brv_child_env, build_subprocess_env( without scrub/scope. Assert HERMES_HOME and profile-varying vars from INSIDE a real child.",
    },
    Pattern {
        id: "P06",
        class: "C5",
        regex: r#"os\.getenv\(\s*["'](DISCORD|TELEGRAM|SLACK|MATRIX|WHATSAPP|FEISHU|SIGNAL|TEAMS|LINE|WECOM|YUANBAO|HINDSIGHT|BRV|A2A|WEIXIN)_|os\.environ\.get\(\s*["'](DISCORD|TELEGRAM|SLACK|MATRIX|WHATSAPP|FEISHU|SIGNAL|TEAMS|LINE|WECOM|YUANBAO|HINDSIGHT|BRV|A2A|WEIXIN)_"#,
        path_regex: None,
        why: "Raw env is the launch profile's. A secondary that omits a key must get the adapter default, not the launch profile's value (Matrix notices/session_scope, Discord everyone-mentions, Slack ignored channels all inherited). MindDragon probe still lists TELEGRAM_WEBHOOK_HOST and run_config_loaders.py:64,93 as open.",
        scope_hint: "plugins/platforms/*, plugins/memory/*, gateway/run_config_loaders.py, gateway/platforms/*. Replace with gateway.platforms._shared.extra_or_secret(extra, key, ENV, default) or get_scoped_secret.",
    },
    Pattern {
        id: "P08",
        class: "C5",
        regex: r#"configured\s*=\s*extra\.get\(|if\s+configured\s+is\s+not\s+None:\s*return|extra\.get\(["'][a-z_]+["']\)\s*(if|or)\s*.*os\.getenv"#,
        path_regex: None,
        why: "Materialized defaults (telegram.reactions: false) are always present in YAML, so a YAML-first reader makes the documented env switch a permanent no-op.",
        scope_hint: "Any 'YAML first, env fallback' reader in an adapter. Order must be explicit scoped env -> own YAML -> default; add the single-profile control test (env=false beats materialized YAML true).",
    },
    Pattern {
        id: "P10",
        class: "C6",
        regex: r#"if\s+not\s+(get_hermes_home_override|current_secret_scope|_served_profile_homes)\b|profile\s*(==|!=)\s*["']main["']|agent:main\b"#,
        path_regex: None,
        why: "The launch profile has its own contract (env-only TERMINAL_ENV=ssh, root files writable, a profile literally named 'main'); tests only asserted secondary isolation and the launch turn collapsed to file-only policy / the default namespace.",
        scope_hint: "Launch-profile branches that treat 'no override' as 'no scope needed'; reserved-name checks.",
    },
    Pattern {
        id: "P11",
        class: "C4",
        regex: r#"^(_active_sessions|_DB_CACHE|_servers|_backends|_session_owner_homes|_trust[a-z_]*|_parallel[a-z_]*|_cooldown[a-z_]*)\s*[:=]\s*(\{\}|dict\(|\{\s*$)|\.setdefault\((task_id|session_id|server_name|name)\b"#,
        path_regex: None,
        why: "Two profiles legitimately share session names, DISPLAY numbers and MCP server names; the first profile's entry wins and B's release stops A's driver. #108935 keyed 36 caches and still missed browser_exec/computer_use.",
        scope_hint: "Module-level dicts keyed by session_id / task_id / server_name / display alone. Key must include hermes_home_key() or (scope, name) when a profile override is active; release must use the same key.",
    },
    Pattern {
        id: "P13",
        class: "C4",
        regex: r#"def _connection_identity\(|def _same_server_route\(|config_fingerprint\("#,
        path_regex: None,
        why: "Identical-looking configs authenticated as different accounts were adopted across profiles; whoami flipped between two Google accounts inside one WhatsApp session.",
        scope_hint: "MCP connection sharing across profiles: identity must include every credential source, including ones stored outside the config dict (OAuth token files under <profile>/mcp-tokens, client_cert/client_key).",
    },
    Pattern {
        id: "P17",
        class: "C8",
        regex: r#"DEFAULT_CONFIG\[["']\w+["']\]\[["']\w+["']\]|\.get\(["'](auto_migrate|auto_multiplex_migration|notify_in_gateway|dispatch_in_gateway)["']"#,
        path_regex: None,
        why: "DEFAULT_CONFIG declared gateway.auto_migrate while the guard read gateway.auto_multiplex_migration, and 'hermes config set' pointed operators at the dead spelling; hermes webhook subscribe never wrote the 'profile' key the runtime required (100% 404 on /p/<profile>/).",
        scope_hint: "For every new DEFAULT_CONFIG key, one test: the effective config exposes exactly the key the reader consumes (grep the reader's .get() spelling). Also: a runtime that requires a key (webhook route 'profile') needs the CLI that writes the file to expose it.",
    },
    Pattern {
        id: "P18",
        class: "C9",
        regex: r#"systemd_install\(|_installed_service\(|_service_op\(|launchd_install\(|User="#,
        path_regex: None,
        why: "Migration passed preflight, uninstalled the secondaries, then raised 'Refusing to install ... as root' with nothing catching it: host left with no gateway and the flag on. Unattended hermes update folded per-UNIX-user system units into one process.",
        scope_hint: "Pass run_as_user read from the unit being replaced; represent every installed unit (user AND system) not a scalar; unresolved User= stays None and blocks the unattended path; wrap install/start after destructive steps in rollback via the manifest; treat flag-on + manifest + no live default as 'interrupted', not 'already multiplexing'.",
    },
    Pattern {
        id: "P19",
        class: "C10",
        regex: r#"copytree\([^)]*symlinks\s*=\s*True|shutil\.copytree\(.*profiles|old_dir\.rename\(|_check_gateway_running\(\s*old_dir"#,
        path_regex: None,
        why: "--clone-all stripped the SOURCE's Telegram token through a preserved symlink; the hot-serve rescan adopted a half-copied clone with the source's bots; rename left a ghost the multiplexer re-scaffolded and served.",
        scope_hint: "Profile create/clone/rename/delete: materialize symlinked .env/config.yaml/auth.json before editing; build in profiles/.<name>.staging-<pid> and publish with one rename; under a live multiplexer unroute before mutating (a served secondary has no gateway.pid of its own).",
    },
    Pattern {
        id: "P21",
        class: "C3",
        regex: r#"def _spawn_side_agent\(|def _profile_build_scope\(|prompt\.(background|btw)|preview\.restart|_build_branch_agent\("#,
        path_regex: None,
        why: "Side workers bound HERMES_HOME only: they picked the launch terminal backend (local instead of the secondary's docker) and shared the parent's state.db handle so parent close() closed it under a running background turn.",
        scope_hint: "Every secondary entrypoint must enter _session_profile_runtime_scope (home -> secrets -> terminal, same composition as a prompt turn) and hold its own registry reference on the DB.",
    },
    Pattern {
        id: "P22",
        class: "C3",
        regex: r#"scan_skill_commands\(|get_skill_bundles\(|resolve_bundle_command_key\(|_profile_skill_command\(|_is_profile_skill_command\(|def _dispatch_(skill|bundle)\("#,
        path_regex: None,
        why: "The router bound the profile and said 'skill exists', the dispatcher scanned the launch home and answered 4018 'not a skill command' for every secondary-only skill.",
        scope_hint: "command.dispatch's whole stage loop (quick -> plugin -> bundle -> skill) and slash.exec bundle routing must run under the session's profile home; use the home-keyed get_skill_commands().",
    },
    Pattern {
        id: "P23",
        class: "C1",
        regex: r#"@_profile_scoped_rpc|@_profile_scoped\b|def _profile_scoped_rpc\(|_profile_home\(\s*profile"#,
        path_regex: None,
        why: "Desktop 'Test connection' and the REST MCP list/test/auth sites resolved ${GITHUB_PERSONAL_ACCESS_TOKEN} from the launch process, sending the default's bearer to a secondary's server (HTTP 400 loop, tools missing).",
        scope_hint: "A decorator that only sets the HERMES_HOME override is insufficient for anything that expands ${VAR} refs, builds MCP clients, or spawns terminals; bind secret scope (after hydrating external secret sources) and terminal scope too.",
    },
    Pattern {
        id: "P25",
        class: "C12",
        regex: r#"fetch\(\s*[`'"]/api/(gateway|status|mcp|cron|sessions)[^`'"]*[`'"]\s*[,)]|apiFetch\([^)]*\)(?!.*profile)|profilePickConnectionId\(|resolveNewChatOwnerRoute\("#,
        path_regex: None,
        why: "A pooled local backend routed lifecycle to the ambient profile (served profiles showed stopped); tab-strip + on a named local profile minted a session with no owner metadata so session.control.read failed closed.",
        scope_hint: "apps/desktop/src and web/src: every lifecycle/status/settings request against a pooled local backend must carry ?profile= (or the profile param) and every new-session tile must record an owner route.",
    },
    Pattern {
        id: "P27",
        class: "C11",
        regex: r#"def start\(self\).*\n(?:.*\n){0,15}?.*(recover_interrupted|record_ticker_heartbeat)|record_ticker_heartbeat\("#,
        path_regex: None,
        why: "A corrupt executions.db killed the ticker thread before the guarded loop; gateway stayed up, heartbeat frozen, no jobs, no error marker.",
        scope_hint: "cron/scheduler_provider.py and the Desktop desktop-cron-ticker: all pre-loop work inside the BaseException guard; publish the profile list only after the gate filtered it; housekeeping respawns a dead ticker.",
    },
    Pattern {
        id: "P28",
        class: "C1",
        regex: r#"filter_media_delivery_paths\(|_extract_response_content\(|_docker_sandbox_dir_candidates\(|_parse_docker_volume_mounts\("#,
        path_regex: None,
        why: "A secondary's MEDIA:/output/x.png was validated against the default's Docker mounts and dropped (or the default's same-named decoy delivered).",
        scope_hint: "Delivery-side call sites run AFTER the turn's _profile_scope_for_source exited; wrap them in _media_delivery_scope (home + terminal policy).",
    },
    Pattern {
        id: "P29",
        class: "C1",
        regex: r#"no_cache_check_fn\(|_run_check_fn_uncached\(|unresolved_scope\s*="#,
        path_regex: None,
        why: "The uncached check_fn branch passed unresolved_scope=False at gateway boot under multiplex, logging a traceback that tripped a deployment's post-update health gate and rolled it back.",
        scope_hint: "tools/registry.py: classify UnscopedSecretError from current_secret_scope() at the catch site, never from a branch hint; boot-time probes with no scope are DEBUG, not WARNING+traceback.",
    },
    Pattern {
        id: "P30",
        class: "C1",
        regex: r#"_hydrate_profile_secret_sources\(|_applied_homes|secrets\.command"#,
        path_regex: None,
        why: "One failing secrets.command helper pinned an empty snapshot for the gateway lifetime, so the secondary ran credential-less until restart.",
        scope_hint: "Mark a home hydrated only when every source succeeded; each attempt replaces the prior snapshot; revoke stale snapshots.",
    },
    Pattern {
        id: "P31",
        class: "C6",
        regex: r#"f"agent:\{|["']agent:["']\s*\+|session_key\s*=\s*f"[a-z]+:"#,
        path_regex: None,
        why: "Rows for a served profile land in the root store; browser/computer_use caches never saw the namespace because turns pass the bare session id.",
        scope_hint: "Every adapter-built session key carries the agent:<profile>: namespace (profile 'main' is 'agent:main~'); adapters derive keys through _source_session_key / _event_session_key (P32), never a hand-built prefix.",
    },
    Pattern {
        id: "P32",
        class: "C4",
        regex: r#"\bbuild_session_key\(|\bSessionSource\("#,
        path_regex: Some(r#"^(gateway|plugins)/platforms/(?!base\.py$).+\.py$"#),
        why: "Yuanbao keyed its per-group queue and RecallGuard with the free build_session_key() (no profile) while handle_message keyed under agent:<owner>: - two derivations of one identity, one lane shared across bots (#88715).",
        scope_hint: "Inside an adapter derive every key through self._source_session_key(source) / self._event_session_key(event) (owner-profile namespace, runner-seeded isolation flags) and build sources with self.build_source(...) so the transport provenance is kept; only platforms/base.py owns the free calls.",
    },
    Pattern {
        id: "P33",
        class: "C1",
        regex: r#"^_?[A-Z][A-Z0-9_]*\s*(?::[^=\n]+)?=\s*(?:_float_env|_int_env|_bool_env|_env_float|_env_int|_env_bool)\(|^_?[A-Z][A-Z0-9_]*\s*(?::[^=\n]+)?=\s*(?:float|int|str|bool)?\(?\s*os\.(?:environ\.get|getenv)\(\s*["']HERMES_"#,
        path_regex: Some(r#"^(gateway|hermes_cli|agent|tools|browser|speech|approval|bots|cron|tui_gateway)/.+\.py$"#),
        why: "_RECONNECT_ATTENTION_AFTER_SECONDS captured the bridged env once at import: a multiplexed secondary escalated at the launch profile's threshold and `hermes config set agent.reconnect_attention_after` was ignored until restart (#115635).",
        scope_hint: "A module-level CONSTANT = <env read> of a HERMES_* var that gateway/run.py bridges from config.yaml (_AGENT_ENV_BRIDGE, _SESSIONS_ENV_BRIDGE, _DISPLAY_ENV_BRIDGE, HERMES_REDACT_SECRETS, HERMES_TIMEZONE) freezes the LAUNCH profile's value for the process. Resolve at call time from load_config_readonly() under the bound scope (gateway/run.py::_reconnect_attention_after_secs), or key a cache by hermes_home_key() (agent/redact.py::_REDACT_ENABLED_BY_HOME).",
    },
];

/// Public pattern metadata for inventory checks.
///
/// PARITY: `load_patterns` returns every entry with `scope_hint` and `why`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PatternMeta {
    pub id: &'static str,
    pub class: &'static str,
    pub why: &'static str,
    pub scope_hint: &'static str,
}

/// Every pattern id, class, why, and scope hint, in JSON order.
pub fn pattern_table() -> Vec<PatternMeta> {
    PATTERNS
        .iter()
        .map(|p| PatternMeta {
            id: p.id,
            class: p.class,
            why: p.why,
            scope_hint: p.scope_hint,
        })
        .collect()
}

struct Compiled {
    id: &'static str,
    class: &'static str,
    why: &'static str,
    scope_hint: &'static str,
    rx: Regex,
    path_rx: Option<Regex>,
}

static COMPILED: Lazy<Vec<Compiled>> = Lazy::new(|| {
    PATTERNS
        .iter()
        .map(|p| Compiled {
            id: p.id,
            class: p.class,
            why: p.why,
            scope_hint: p.scope_hint,
            rx: Regex::new(&format!("(?m){}", p.regex)).expect("profile-scope pattern"),
            path_rx: p
                .path_regex
                .map(|s| Regex::new(s).expect("profile-scope path gate")),
        })
        .collect()
});

/// One advisory hit: `path:line  id/class  why` plus the source snippet.
///
/// PARITY: the `Finding` dataclass (`path`, `line`, `pattern_id`,
/// `pattern_class`, `why`, `scope_hint`, `text` with the stripped line
/// truncated to 160 chars).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub line: usize,
    pub pattern_id: &'static str,
    pub pattern_class: &'static str,
    pub why: &'static str,
    pub scope_hint: &'static str,
    pub text: String,
}

/// Whether a repo-relative path is linted.
///
/// PARITY: `_lint_path` (`.py`/`.ts`/`.tsx` suffixes, skip prefixes,
/// `/tests/` segments, `node_modules` anywhere).
pub fn lint_path(rel: &str) -> bool {
    SUFFIXES.iter().any(|s| rel.ends_with(s))
        && !SKIP_PREFIXES.iter().any(|p| rel.starts_with(p))
        && !rel.contains("/tests/")
        && !rel.contains("node_modules")
}

/// The path a file had before any move, for path-gated patterns.
///
/// PARITY: `original_path` for the only move the gates depend on: the
/// `hermes_agent/` package prefix. A moved adapter still matches P32 and a
/// moved seam still does not.
pub fn original_path(rel: &str) -> &str {
    rel.strip_prefix("hermes_agent/").unwrap_or(rel)
}

/// Findings for `text`; `lines` restricts to those 1-based line numbers
/// (`None` = whole file). Multi-line patterns anchor on the match start line.
///
/// PARITY: `scan_text`.
pub fn scan_text(rel: &str, text: &str, lines: Option<&[usize]>) -> Vec<Finding> {
    let original = original_path(rel);
    let src_lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for c in COMPILED.iter() {
        if let Some(path_rx) = &c.path_rx {
            if !path_rx.is_match(original).unwrap_or(false) {
                continue;
            }
        }
        let mut iter = c.rx.captures_iter(text);
        while let Some(Ok(caps)) = iter.next() {
            let Some(m) = caps.get(0) else { continue };
            let line_no =
                text.as_bytes()[..m.start()].iter().filter(|&&b| b == b'\n').count() + 1;
            if let Some(only) = lines {
                if !only.contains(&line_no) {
                    continue;
                }
            }
            let snippet: String = src_lines
                .get(line_no - 1)
                .map(|s| s.trim().chars().take(160).collect())
                .unwrap_or_default();
            out.push(Finding {
                path: rel.to_string(),
                line: line_no,
                pattern_id: c.id,
                pattern_class: c.class,
                why: c.why,
                scope_hint: c.scope_hint,
                text: snippet,
            });
        }
    }
    out
}

/// The stdout text of the advisory report.
///
/// PARITY: `main`'s prints (`0 findings` vs the `ADVISORY` header plus one
/// `path:line  id/class  why` / `| text` / `hint:` block per finding).
/// The process exit stays [`ADVISORY_EXIT_CODE`].
pub fn format_advisory(findings: &[Finding]) -> String {
    if findings.is_empty() {
        return "profile-scope patterns: 0 findings\n".to_string();
    }
    let mut s = format!(
        "profile-scope patterns: {} finding(s) \u{2014} ADVISORY, read each against its scope hint (root AGENTS.md \u{a7} Rules that apply everywhere; scripts/ci/profile_scope_patterns.json)\n",
        findings.len()
    );
    for f in findings {
        s.push_str(&format!(
            "{}:{}  {}/{}  {}\n",
            f.path, f.line, f.pattern_id, f.pattern_class, f.why
        ));
        s.push_str(&format!("    | {}\n", f.text));
        s.push_str(&format!("    hint: {}\n", f.scope_hint));
    }
    s
}
