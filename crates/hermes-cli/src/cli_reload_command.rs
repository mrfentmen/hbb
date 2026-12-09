//! `/reload [mcp|skills]`: bare reloads `.env`; `mcp` and `skills` run
//! the handlers folded in from `/reload-mcp` and `/reload-skills`.
//!
//! PARITY: `hermes_cli/cli_reload_command.py` @ a6d60ed (whole module).
//! The handlers and the `.env` reload count belong to the CLI/config
//! modules, so they enter as injected seams; the dispatch is this
//! module's.

/// The two folded-in handlers, each taking the normalized
/// `/reload <sub>` command line.
pub trait ReloadHandlers {
    fn confirm_and_reload_mcp(&self, cmd: &str);
    fn reload_skills(&self, cmd: &str);
}

/// Outcome of a `/reload` line: reloaded-`.env` count (bare), dispatched
/// subcommand, or the usage text to print (unknown subcommand).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReloadOutcome {
    EnvReloaded(usize),
    McpDispatched,
    SkillsDispatched,
    Usage(String),
}

/// Usage lines indented by two spaces, as upstream prints them.
///
/// PARITY: the `t("commands.reload_usage")` print in `run_reload_command`.
pub fn reload_usage(usage_lines: &[String]) -> String {
    usage_lines
        .iter()
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Run `/reload [subcommand]`.
///
/// PARITY: `run_reload_command` — bare reloads `.env` (the count renders
/// into the caller's `t('cli.reload.env_reloaded', count=...)` line);
/// `mcp` / `skills` dispatch `/reload <sub> [args...]`; anything else
/// prints the usage list.
pub fn run_reload_command(
    cmd: &str,
    handlers: &dyn ReloadHandlers,
    reload_env: &dyn Fn() -> usize,
    usage_lines: &[String],
) -> ReloadOutcome {
    let words: Vec<&str> = cmd.split_whitespace().collect();
    if words.len() < 2 {
        return ReloadOutcome::EnvReloaded(reload_env());
    }
    let sub = words[1].to_lowercase();
    let line = std::iter::once(format!("/reload {sub}"))
        .chain(words.iter().skip(2).map(|w| w.to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    match sub.as_str() {
        "mcp" => {
            handlers.confirm_and_reload_mcp(&line);
            ReloadOutcome::McpDispatched
        }
        "skills" => {
            handlers.reload_skills(&line);
            ReloadOutcome::SkillsDispatched
        }
        _ => ReloadOutcome::Usage(reload_usage(usage_lines)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        calls: RefCell<Vec<(String, String)>>,
    }

    impl ReloadHandlers for Recorder {
        fn confirm_and_reload_mcp(&self, cmd: &str) {
            self.calls.borrow_mut().push(("mcp".into(), cmd.into()));
        }
        fn reload_skills(&self, cmd: &str) {
            self.calls.borrow_mut().push(("skills".into(), cmd.into()));
        }
    }

    #[test]
    fn bare_reloads_env() {
        let rec = Recorder::default();
        let outcome = run_reload_command("/reload", &rec, &|| 3, &[]);
        assert_eq!(outcome, ReloadOutcome::EnvReloaded(3));
        assert!(rec.calls.borrow().is_empty());
    }

    #[test]
    fn subcommands_dispatch_normalized_line() {
        let rec = Recorder::default();
        assert_eq!(
            run_reload_command("/reload MCP --now", &rec, &|| 0, &[]),
            ReloadOutcome::McpDispatched
        );
        assert_eq!(
            run_reload_command("/reload skills", &rec, &|| 0, &[]),
            ReloadOutcome::SkillsDispatched
        );
        let calls = rec.calls.borrow();
        assert_eq!(calls[0], ("mcp".into(), "/reload mcp --now".into()));
        assert_eq!(calls[1], ("skills".into(), "/reload skills".into()));
    }

    #[test]
    fn unknown_subcommand_prints_usage() {
        let rec = Recorder::default();
        let usage = vec!["/reload".into(), "/reload mcp".into()];
        let outcome = run_reload_command("/reload everything", &rec, &|| 0, &usage);
        assert_eq!(outcome, ReloadOutcome::Usage("  /reload\n  /reload mcp".into()));
        assert!(rec.calls.borrow().is_empty());
    }
}
