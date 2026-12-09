//! `/backup snapshot|export|import`: one slash command over the
//! state-snapshot and profile-archive handlers.
//!
//! PARITY: `hermes_cli/cli_backup_command.py` @ a6d60ed (whole module).
//! The handlers (`_handle_snapshot_command` and friends) belong to the
//! CLI object, so they enter as an injected [`BackupHandlers`] seam; the
//! dispatch — bare or unknown prints the usage lines, known subcommands
//! re-dispatch in their old `/<name> args` shape — is this module's.

/// The three folded-in handlers, each taking the command line in its old
/// `/<name> args` shape.
pub trait BackupHandlers {
    fn handle_snapshot(&self, cmd: &str);
    fn handle_export(&self, cmd: &str);
    fn handle_import(&self, cmd: &str);
}

/// What a bare or unknown `/backup` prints instead of dispatching.
///
/// PARITY: the `t("commands.backup_usage")` lines, each prefixed with two
/// spaces and joined by newlines (upstream prints them one by one).
pub fn backup_usage(usage_lines: &[String]) -> String {
    usage_lines
        .iter()
        .map(|line| format!("  {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Run `/backup <subcommand> [args]`; bare or unknown prints the three
/// subcommands.
///
/// PARITY: `run_backup_command` — subcommand matched case-insensitively
/// after the `/backup` word; the re-dispatched line is
/// `"/<sub>"` plus the remaining words rejoined with single spaces.
pub fn run_backup_command(
    cmd: &str,
    handlers: &dyn BackupHandlers,
    usage_lines: &[String],
) -> String {
    let mut words = cmd.splitn(3, char::is_whitespace).filter(|w| !w.is_empty());
    // `cmd.split(maxsplit=2)`: word 0 is "/backup", word 1 the subcommand,
    // word 2 the untouched remainder.
    let all: Vec<&str> = cmd.split_whitespace().collect();
    let _ = &mut words;
    let sub = all.get(1).map(|w| w.to_lowercase()).unwrap_or_default();
    let rest: Vec<&str> = all.iter().skip(2).copied().collect();
    let line = std::iter::once(format!("/{sub}"))
        .chain(rest.iter().map(|w| w.to_string()))
        .collect::<Vec<_>>()
        .join(" ");
    match sub.as_str() {
        "snapshot" => handlers.handle_snapshot(&line),
        "export" => handlers.handle_export(&line),
        "import" => handlers.handle_import(&line),
        _ => return backup_usage(usage_lines),
    }
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Recorder {
        calls: RefCell<Vec<(String, String)>>,
    }

    impl BackupHandlers for Recorder {
        fn handle_snapshot(&self, cmd: &str) {
            self.calls.borrow_mut().push(("snapshot".into(), cmd.into()));
        }
        fn handle_export(&self, cmd: &str) {
            self.calls.borrow_mut().push(("export".into(), cmd.into()));
        }
        fn handle_import(&self, cmd: &str) {
            self.calls.borrow_mut().push(("import".into(), cmd.into()));
        }
    }

    #[test]
    fn dispatches_each_subcommand_in_old_shape() {
        let rec = Recorder::default();
        run_backup_command("/backup snapshot my label", &rec, &[]);
        run_backup_command("/backup EXPORT --force", &rec, &[]);
        run_backup_command("/backup import", &rec, &[]);
        let calls = rec.calls.borrow();
        assert_eq!(calls[0], ("snapshot".into(), "/snapshot my label".into()));
        assert_eq!(calls[1], ("export".into(), "/export --force".into()));
        assert_eq!(calls[2], ("import".into(), "/import".into()));
    }

    #[test]
    fn bare_and_unknown_print_usage() {
        let rec = Recorder::default();
        let usage = vec!["/backup snapshot".into(), "/backup export".into()];
        assert_eq!(run_backup_command("/backup", &rec, &usage), "  /backup snapshot\n  /backup export");
        assert_eq!(run_backup_command("/backup frobnicate x", &rec, &usage), "  /backup snapshot\n  /backup export");
        assert!(rec.calls.borrow().is_empty());
    }
}
