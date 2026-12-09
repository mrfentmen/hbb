//! `hermes_cli/subcommands/*` parser specs: name, help, description,
//! arguments, and the handler each attaches.
//!
//! PARITY: the `build_*_parser` modules @ a6d60ed (console, bundles,
//! checkpoints, completion, logout, dump, insights, status, moa,
//! monitoring, pets, prompt_size, vault, acp, memory), plus
//! `add_json_flag`, `add_accept_hooks_flag` and `add_yes_flag` in
//! `subcommands/_shared.py`.
//!
//! The Rust CLI (`cli.rs`) is M1-surface-only on purpose: commands
//! appear there only once implemented. Upstream these modules attach
//! argparse parsers; here each records the same surface as data (plus
//! a typed argument parse for the flags upstream argparse validates),
//! so the specs land without advertising commands in `hbb --help`
//! before their handlers exist. Parsers whose subcommands are wired by
//! another module's `register_cli` (bundles, checkpoints, pets, vault)
//! record that seam; the handler itself is not this row.

/// One argument of a subcommand parser.
#[derive(Debug, Clone, PartialEq)]
pub struct ArgSpec {
    pub name: String,
    pub help: String,
    pub required: bool,
    /// Allowed values when the argument is a choice (`choices=[...]`).
    pub choices: Vec<String>,
    /// Default when omitted (upstream `default=`).
    pub default: Option<String>,
    /// `store_true` flag (`--full`, `--deep`, `--json`, ...).
    pub is_flag: bool,
}

impl ArgSpec {
    fn option(name: &str, help: &str) -> Self {
        ArgSpec {
            name: name.into(),
            help: help.into(),
            required: false,
            choices: Vec::new(),
            default: None,
            is_flag: false,
        }
    }
    fn flag(name: &str, help: &str) -> Self {
        ArgSpec {
            is_flag: true,
            ..ArgSpec::option(name, help)
        }
    }
    fn choice(name: &str, help: &str, choices: &[&str], default: &str) -> Self {
        ArgSpec {
            choices: choices.iter().map(|c| c.to_string()).collect(),
            default: Some(default.into()),
            ..ArgSpec::option(name, help)
        }
    }
    fn with_default(name: &str, help: &str, default: &str) -> Self {
        ArgSpec {
            default: Some(default.into()),
            ..ArgSpec::option(name, help)
        }
    }
}

/// One `hermes_cli/subcommands/*` parser module, as data.
#[derive(Debug, Clone, PartialEq)]
pub struct SubcommandSpec {
    /// The `add_parser("...")` name.
    pub name: &'static str,
    pub help: &'static str,
    pub description: &'static str,
    pub args: Vec<ArgSpec>,
    /// The `set_defaults(func=...)` handler, or the `register_cli` seam
    /// another module wires on top of this parser.
    pub handler: SubcommandHandler,
    /// Nested subparser names (`dest=...`), in declaration order.
    pub nested: Vec<(&'static str, &'static [&'static str])>,
}

/// What invoking the subcommand runs upstream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubcommandHandler {
    /// `set_defaults(func=cmd_<name>)` — a `main.py` handler fn.
    Cmd(&'static str),
    /// `set_defaults(func=lambda args: cmd_completion(args, parser))`.
    CompletionWithParser,
    /// Another module's `register_cli(parser)` wires the subcommands;
    /// this row attaches only the parser shell + default handler.
    RegisterCli(&'static str),
    /// `pets.py`: `register_cli` failures are swallowed (debug log only).
    RegisterCliBestEffort(&'static str),
}

fn spec(
    name: &'static str,
    help: &'static str,
    description: &'static str,
    args: Vec<ArgSpec>,
    handler: SubcommandHandler,
) -> SubcommandSpec {
    SubcommandSpec {
        name,
        help,
        description,
        args,
        handler,
        nested: Vec::new(),
    }
}

/// `console`: the safe REPL, not a raw shell. Handler: `cmd_console`.
pub fn console() -> SubcommandSpec {
    spec(
        "console",
        "Open the safe Hermes command console",
        "Open a curated Hermes command REPL. This is not a raw shell and \
         does not expose the full Hermes CLI.",
        vec![],
        SubcommandHandler::Cmd("cmd_console"),
    )
}

/// `bundles`: subcommands wired by `hermes_cli.bundles.register_cli`;
/// default handler `bundles_command`.
pub fn bundles() -> SubcommandSpec {
    spec(
        "bundles",
        "Create, list, and manage skill bundles (aliases for multiple skills)",
        "Skill bundles let you load several skills under one slash \
         command. `/<bundle>` from the CLI or gateway loads every \
         referenced skill at once.",
        vec![],
        SubcommandHandler::RegisterCli("hermes_cli.bundles.register_cli + bundles_command"),
    )
}

/// `checkpoints`: subcommands wired by `hermes_cli.checkpoints.register_cli`.
pub fn checkpoints() -> SubcommandSpec {
    spec(
        "checkpoints",
        "Inspect / prune / clear ~/.hermes/checkpoints/",
        "Manage the filesystem checkpoint store — the shadow git \
         repo hermes uses to snapshot working directories before \
         write_file/patch/terminal calls. Lets you see how much \
         space checkpoints occupy, force a prune, or wipe the base.",
        vec![],
        SubcommandHandler::RegisterCli("hermes_cli.checkpoints.register_cli"),
    )
}

/// `completion`: one optional `shell` choice, default `bash`.
pub fn completion() -> SubcommandSpec {
    spec(
        "completion",
        "Print shell completion script (bash, zsh, or fish)",
        "",
        vec![ArgSpec::choice(
            "shell",
            "Shell type (default: bash)",
            &["bash", "zsh", "fish"],
            "bash",
        )],
        SubcommandHandler::CompletionWithParser,
    )
}

/// `logout`: `--provider` restricted to the three OAuth providers.
pub fn logout() -> SubcommandSpec {
    let mut provider = ArgSpec::choice(
        "--provider",
        "Provider to log out from (default: active provider)",
        &["nous", "openai-codex", "xai-oauth"],
        "",
    );
    provider.default = None;
    spec(
        "logout",
        "Clear authentication for an inference provider",
        "Remove stored credentials and reset provider config",
        vec![provider],
        SubcommandHandler::Cmd("cmd_logout"),
    )
}

/// `dump`: `--show-keys` store_true flag.
pub fn dump() -> SubcommandSpec {
    spec(
        "dump",
        "Dump setup summary for support/debugging",
        "Output a compact, plain-text summary of your Hermes setup \
         that can be copy-pasted into Discord/GitHub for support context",
        vec![ArgSpec::flag(
            "--show-keys",
            "Show redacted API key prefixes (first/last 4 chars) instead of just set/not set",
        )],
        SubcommandHandler::Cmd("cmd_dump"),
    )
}

/// `insights`: `--days` int default 30, optional `--source` filter.
pub fn insights() -> SubcommandSpec {
    spec(
        "insights",
        "Show usage insights and analytics",
        "Analyze session history to show token usage, costs, tool patterns, and activity trends",
        vec![
            ArgSpec::with_default("--days", "Number of days to analyze (default: 30)", "30"),
            ArgSpec::option("--source", "Filter by platform (cli, telegram, discord, etc.)"),
        ],
        SubcommandHandler::Cmd("cmd_insights"),
    )
}

/// `status`: `--full`/`--all` and `--deep` flags.
pub fn status() -> SubcommandSpec {
    spec(
        "status",
        "Show status of all components",
        "Display status of Hermes Agent components",
        vec![
            ArgSpec::flag(
                "--full",
                "Show every section (keys redacted) instead of the one-screen summary",
            ),
            ArgSpec::flag("--deep", "Run deep checks (implies --full; may take longer)"),
        ],
        SubcommandHandler::Cmd("cmd_status"),
    )
}

/// `moa`: nested `list|ls`, `configure|config [name]`, `delete|rm <name>`;
/// handler `cmd_moa`.
pub fn moa() -> SubcommandSpec {
    let mut moa = spec(
        "moa",
        "Configure Mixture of Agents provider/model slots",
        "Configure the provider/model set used by /moa <prompt>.",
        vec![],
        SubcommandHandler::Cmd("cmd_moa"),
    );
    moa.nested = vec![
        ("list", &["ls"]),
        ("configure", &["config"]),
        ("delete", &["rm"]),
    ];
    moa
}

/// `monitoring`: nested `status` action; handler `cmd_monitoring`.
pub fn monitoring() -> SubcommandSpec {
    let mut monitoring = spec(
        "monitoring",
        "Inspect gateway monitoring (health & diagnostics export)",
        "Gateway monitoring: service health metrics plus redacted \
         diagnostics, exported over OTLP to an operator-configured \
         endpoint. Content-free by construction — no prompts, messages, \
         tool args/results, or usage analytics. Configure under \
         monitoring.* in config.yaml.",
        vec![],
        SubcommandHandler::Cmd("cmd_monitoring"),
    );
    monitoring.nested = vec![("status", &[])];
    monitoring
}

/// `pets`: subcommands wired by `hermes_cli.pets.register_cli`, failures
/// swallowed at debug level.
pub fn pets() -> SubcommandSpec {
    spec(
        "pets",
        "Browse, install, and select petdex animated pets",
        "Petdex (https://github.com/crafter-station/petdex) is a public \
         gallery of animated sprite pets for coding agents. Install one \
         and Hermes shows it reacting to agent activity across the CLI, \
         TUI, and desktop app.",
        vec![],
        SubcommandHandler::RegisterCliBestEffort("hermes_cli.pets.register_cli"),
    )
}

/// `prompt-size`: `--platform` default `cli`, plus the shared `--json`
/// flag (`add_json_flag`).
pub fn prompt_size() -> SubcommandSpec {
    spec(
        "prompt-size",
        "Show a byte breakdown of the system prompt + tool schemas",
        "Report the fixed prompt budget for a fresh session: system \
         prompt total, skills index, memory, user profile, and tool-schema \
         JSON. Runs offline (no API call).",
        vec![
            ArgSpec::with_default(
                "--platform",
                "Platform to simulate (cli, telegram, discord, ...). Default: cli",
                "cli",
            ),
            ArgSpec::flag("--json", "Emit the breakdown as JSON"),
        ],
        SubcommandHandler::Cmd("cmd_prompt_size"),
    )
}

/// `vault`: subcommands wired by `hermes_cli.vault.register_cli`;
/// default handler `vault_command`.
pub fn vault() -> SubcommandSpec {
    spec(
        "vault",
        "Manage the local encrypted autofill vault (add/list/rm credentials)",
        "Store login credentials in a locally encrypted vault. The agent \
         sees handles and login identifiers (metadata); passwords are \
         injected server-side by browser_vault on the exact origin \
         they were saved for and never enter the conversation.",
        vec![],
        SubcommandHandler::RegisterCli("hermes_cli.vault.register_cli + vault_command"),
    )
}

/// `acp`: the ACP server mode flags; handler `cmd_acp`. Carries the
/// shared `--accept-hooks` flag (`add_accept_hooks_flag`).
pub fn acp() -> SubcommandSpec {
    spec(
        "acp",
        "Run Hermes Agent as an ACP (Agent Client Protocol) server",
        "Start Hermes Agent in ACP mode for editor integration (VS Code, Zed, JetBrains)",
        vec![
            ArgSpec::flag(
                "--accept-hooks",
                "Auto-approve unseen shell hooks without a TTY prompt \
                 (equivalent to HERMES_ACCEPT_HOOKS=1 / hooks_auto_accept: true).",
            ),
            ArgSpec::flag(
                "--version",
                "Print Hermes ACP version and exit",
            ),
            ArgSpec::flag(
                "--check",
                "Verify ACP dependencies and adapter imports, then exit",
            ),
            ArgSpec::flag(
                "--setup",
                "Run interactive Hermes provider/model setup for ACP terminal auth",
            ),
            ArgSpec::flag(
                "--setup-browser",
                "Install PM's pinned Chromium for browser_exec (idempotent).",
            ),
            ArgSpec::flag(
                "--yes",
                "Accept all prompts (used by --setup-browser to skip the \
                 ~400 MB Chromium download confirmation).",
            ),
        ],
        SubcommandHandler::Cmd("cmd_acp"),
    )
}

/// `memory`: nested `setup|status|off|reset`; handler `cmd_memory`.
/// `reset` carries the shared `--yes/-y` flag (`add_yes_flag`) and a
/// `--target` choice defaulting to `all`.
pub fn memory() -> SubcommandSpec {
    let mut memory = spec(
        "memory",
        "Configure external memory provider",
        "Set up and manage external memory provider plugins.\n\n\
         Catalog providers (e.g. honcho, hindsight, supermemory,\n\
         mem0, openviking, holographic): hermes plugins install <name>.\n\n\
         Only one external provider can be active at a time.\n\
         Built-in memory (MEMORY.md/USER.md) is always active.",
        vec![],
        SubcommandHandler::Cmd("cmd_memory"),
    );
    memory.nested = vec![
        ("setup", &[]),
        ("status", &[]),
        ("off", &[]),
        ("reset", &[]),
    ];
    memory
}

/// `memory reset`'s arguments: the shared `--yes/-y` flag plus the
/// `--target` choice (`all` default).
pub fn memory_reset_args() -> Vec<ArgSpec> {
    vec![
        ArgSpec::flag("--yes", "Skip confirmation prompt"),
        ArgSpec::choice("--target", "Which store to reset: 'all' (default), 'memory', or 'user'", &["all", "memory", "user"], "all"),
    ]
}

/// `memory setup`'s optional provider argument ("Provider to
/// configure directly (e.g. honcho), skipping the picker").
pub fn memory_setup_provider_arg() -> ArgSpec {
    ArgSpec::option(
        "provider",
        "Provider to configure directly (e.g. honcho), skipping the picker",
    )
}

/// Every subcommand spec above, in upstream module order.
pub fn all() -> Vec<SubcommandSpec> {
    vec![
        console(),
        bundles(),
        checkpoints(),
        completion(),
        logout(),
        dump(),
        insights(),
        status(),
        moa(),
        monitoring(),
        pets(),
        prompt_size(),
        vault(),
        acp(),
        memory(),
    ]
}

/// Validate one flag/choice value the way argparse would: unknown flags
/// and out-of-choices values are errors; omitted options take defaults.
///
/// PARITY: the `choices=` / `default=` validation in each
/// `build_*_parser` (argparse exit code 2 upstream; here `Err`).
pub fn validate_value(spec: &SubcommandSpec, arg: &str, value: &str) -> Result<(), String> {
    let known = spec.args.iter().find(|a| a.name == arg);
    let Some(arg) = known else {
        return Err(format!("unrecognized arguments: {arg}"));
    };
    if !arg.choices.is_empty() && !arg.choices.iter().any(|c| c == value) {
        return Err(format!(
            "invalid choice: {value:?} (choose from {})",
            arg.choices.join(", ")
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fifteen_specs_present_with_handlers() {
        let specs = all();
        let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
        assert_eq!(
            names,
            [
                "console", "bundles", "checkpoints", "completion", "logout", "dump",
                "insights", "status", "moa", "monitoring", "pets", "prompt-size", "vault",
                "acp", "memory"
            ]
        );
        assert_eq!(
            specs.iter().filter(|s| matches!(s.handler, SubcommandHandler::Cmd(_))).count(),
            10
        );
    }

    #[test]
    fn completion_shell_defaults_to_bash_and_rejects_others() {
        let spec = completion();
        let shell = &spec.args[0];
        assert_eq!(shell.choices, ["bash", "zsh", "fish"]);
        assert_eq!(shell.default.as_deref(), Some("bash"));
        assert!(validate_value(&spec, "shell", "fish").is_ok());
        assert!(validate_value(&spec, "shell", "powershell").is_err());
    }

    #[test]
    fn logout_provider_choices_match_upstream() {
        let spec = logout();
        let provider = &spec.args[0];
        assert_eq!(provider.choices, ["nous", "openai-codex", "xai-oauth"]);
        assert!(provider.default.is_none());
        assert!(validate_value(&spec, "--provider", "nous").is_ok());
        assert!(validate_value(&spec, "--provider", "anthropic").is_err());
        assert!(validate_value(&spec, "--bogus", "x").is_err());
    }

    #[test]
    fn flag_and_default_args_recorded() {
        let dump = dump();
        assert!(dump.args[0].is_flag);
        let insights = insights();
        assert_eq!(insights.args[0].default.as_deref(), Some("30"));
        let status = status();
        assert!(status.args.iter().all(|a| a.is_flag));
        let prompt_size = prompt_size();
        assert_eq!(prompt_size.args[0].default.as_deref(), Some("cli"));
        assert!(prompt_size.args[1].is_flag);
        assert_eq!(prompt_size.args[1].name, "--json");
    }

    #[test]
    fn moa_and_monitoring_nested_subcommands() {
        let moa = moa();
        assert_eq!(
            moa.nested,
            vec![("list", &["ls"][..]), ("configure", &["config"][..]), ("delete", &["rm"][..])]
        );
        assert_eq!(monitoring().nested, vec![("status", &[][..])]);
    }

    #[test]
    fn register_cli_seams_recorded_not_invented() {
        assert!(matches!(bundles().handler, SubcommandHandler::RegisterCli(_)));
        assert!(matches!(checkpoints().handler, SubcommandHandler::RegisterCli(_)));
        assert!(matches!(vault().handler, SubcommandHandler::RegisterCli(_)));
        assert!(matches!(pets().handler, SubcommandHandler::RegisterCliBestEffort(_)));
        assert!(matches!(completion().handler, SubcommandHandler::CompletionWithParser));
    }
    #[test]
    fn acp_flags_match_upstream_parser() {
        let acp = acp();
        assert!(matches!(acp.handler, SubcommandHandler::Cmd("cmd_acp")));
        let names: Vec<&str> = acp.args.iter().map(|a| a.name.as_str()).collect();
        assert_eq!(names, ["--accept-hooks", "--version", "--check", "--setup", "--setup-browser", "--yes"]);
        assert!(acp.args.iter().all(|a| a.is_flag));
        assert!(acp.description.contains("VS Code, Zed, JetBrains"));
    }

    #[test]
    fn memory_nested_and_reset_args_match_upstream() {
        let memory = memory();
        assert!(matches!(memory.handler, SubcommandHandler::Cmd("cmd_memory")));
        assert_eq!(
            memory.nested,
            vec![
                ("setup", &[][..]),
                ("status", &[][..]),
                ("off", &[][..]),
                ("reset", &[][..])
            ]
        );
        assert!(memory.description.contains("hermes plugins install <name>"));
        assert!(memory.description.contains("Built-in memory (MEMORY.md/USER.md) is always active."));
        let reset = memory_reset_args();
        assert!(reset[0].is_flag && reset[0].name == "--yes");
        assert_eq!(reset[1].choices, ["all", "memory", "user"]);
        assert_eq!(reset[1].default.as_deref(), Some("all"));
        assert!(validate_value(&memory, "--target", "user").is_err());
        let provider = memory_setup_provider_arg();
        assert!(!provider.required && provider.default.is_none());
    }
}
