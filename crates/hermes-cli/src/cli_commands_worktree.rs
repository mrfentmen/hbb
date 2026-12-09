//! ``/worktree new``'s step into the tree it just created.
//!
//! PARITY: `hermes_cli/cli_commands_worktree.py` @ a6d60ed (whole
//! module).
//!
//! A gateway refusal (e.g. `session_busy`) moved nothing: the fresh
//! tree is removed now instead of sitting unlisted until quit, and
//! an earlier active tree stays active. A chdir failure after the
//! gateway accepted the move leaves only this process behind, so it
//! is reported as that.
//!
//! The gateway session store move, the active-worktree registry and
//! the i18n `t()` belong to other lanes; they enter as the injected
//! [`WorktreeMove`] seam. The refusal/cleanup/restore decision and
//! the English copy (upstream `locales/en.yaml`) are this module's.

/// The worktree-move doors (`gateway_session_store.move_cli_workspace`,
/// the `cli` facade's worktree registry, `gateway_connection`).
pub trait WorktreeMove {
    /// Move the session's tools into the fresh tree, then this
    /// process (`move_cli_workspace`). `Err(GatewayRefusal)` is a
    /// gateway refusal; `Err(OsError)` is a chdir failure (upstream
    /// `OSError`).
    fn move_cli_workspace(&self, wt_path: &str) -> Result<(), MoveError>;
    /// Whether a gateway connection serves this CLI
    /// (`gateway_connection(cli) is not None`).
    fn on_gateway(&self) -> bool;
    /// Remove the fresh tree (`_cleanup_worktree(wt_info)`).
    fn cleanup_worktree(&self, wt_path: &str);
    /// The currently active worktree, if any (`_active_worktree`).
    fn active_worktree(&self) -> Option<String>;
    /// Restore the active worktree (`_active_worktree = active`).
    fn set_active_worktree(&self, wt: Option<String>);
}

/// Why the move failed, as upstream distinguishes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveError {
    /// A gateway refusal (`GatewayClientError`); carries the refusal
    /// text (`refusal_text(e)`).
    GatewayRefusal(String),
    /// A chdir failure after (or without) the gateway move (`OSError`).
    OsError(String),
}

/// `worktree.enter_failed` (upstream `locales/en.yaml`:
/// `"⚠ Created worktree but could not enter it: {error}"`).
pub fn enter_failed_copy(error: &str) -> String {
    format!("⚠ Created worktree but could not enter it: {error}")
}

/// `cli.session.cwd_enter_failed` (upstream `locales/en.yaml`:
/// `"⚠ Could not enter session's working directory {path}: {error}"`).
pub fn cwd_enter_failed_copy(path: &str, error: &str) -> String {
    format!("⚠ Could not enter session's working directory {path}: {error}")
}

/// Move the session into the fresh tree; `true` when the session's
/// tools now run there.
///
/// PARITY: `enter_new_worktree` — a gateway refusal prints the
/// refusal, removes the fresh tree, restores the earlier active
/// tree and returns `false`; an `OSError` on a local session prints
/// the enter-failed line and returns `false` (nothing moved, the
/// tree stays); an `OSError` after the gateway accepted the move
/// prints the cwd-enter-failed line and still returns `true` (the
/// session's tools moved; only this process is left behind).
pub fn enter_new_worktree(move_: &dyn WorktreeMove, wt_path: &str) -> bool {
    match move_.move_cli_workspace(wt_path) {
        Ok(()) => true,
        Err(MoveError::GatewayRefusal(error)) => {
            println!("  {}", enter_failed_copy(&error));
            let active = move_.active_worktree();
            move_.cleanup_worktree(wt_path);
            move_.set_active_worktree(active);
            false
        }
        Err(MoveError::OsError(error)) => {
            if !move_.on_gateway() {
                println!("  {}", enter_failed_copy(&error));
                return false;
            }
            println!("  {}", cwd_enter_failed_copy(wt_path, &error));
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeMove {
        result: Result<(), MoveError>,
        gateway: bool,
        active: RefCell<Option<String>>,
        cleaned: RefCell<Vec<String>>,
    }

    impl FakeMove {
        fn new(result: Result<(), MoveError>, gateway: bool, active: Option<&str>) -> Self {
            FakeMove {
                result,
                gateway,
                active: RefCell::new(active.map(|s| s.to_string())),
                cleaned: RefCell::new(Vec::new()),
            }
        }
    }

    impl WorktreeMove for FakeMove {
        fn move_cli_workspace(&self, _wt_path: &str) -> Result<(), MoveError> {
            self.result.clone()
        }
        fn on_gateway(&self) -> bool {
            self.gateway
        }
        fn cleanup_worktree(&self, wt_path: &str) {
            self.cleaned.borrow_mut().push(wt_path.to_string());
        }
        fn active_worktree(&self) -> Option<String> {
            self.active.borrow().clone()
        }
        fn set_active_worktree(&self, wt: Option<String>) {
            *self.active.borrow_mut() = wt;
        }
    }

    #[test]
    fn successful_move_enters_tree() {
        let m = FakeMove::new(Ok(()), false, None);
        assert!(enter_new_worktree(&m, "/tmp/wt"));
        assert!(m.cleaned.borrow().is_empty());
    }

    #[test]
    fn gateway_refusal_removes_fresh_tree_and_restores_active_one() {
        let m = FakeMove::new(
            Err(MoveError::GatewayRefusal("session_busy".to_string())),
            true,
            Some("/tmp/old-wt"),
        );
        assert!(!enter_new_worktree(&m, "/tmp/wt"));
        assert_eq!(m.cleaned.borrow().as_slice(), ["/tmp/wt"]);
        assert_eq!(m.active.borrow().as_deref(), Some("/tmp/old-wt"));
    }

    #[test]
    fn local_os_error_moves_nothing_and_keeps_tree() {
        let m = FakeMove::new(
            Err(MoveError::OsError("No such file or directory".to_string())),
            false,
            None,
        );
        assert!(!enter_new_worktree(&m, "/tmp/wt"));
        assert!(m.cleaned.borrow().is_empty());
    }

    #[test]
    fn gateway_os_error_means_tools_moved_process_left_behind() {
        let m = FakeMove::new(
            Err(MoveError::OsError("Permission denied".to_string())),
            true,
            None,
        );
        // The gateway accepted the move: the session's tools run in
        // the tree even though this process could not chdir.
        assert!(enter_new_worktree(&m, "/tmp/wt"));
        assert!(m.cleaned.borrow().is_empty());
    }

    #[test]
    fn copy_templates_match_en_locale() {
        assert_eq!(
            enter_failed_copy("session_busy"),
            "⚠ Created worktree but could not enter it: session_busy"
        );
        assert_eq!(
            cwd_enter_failed_copy("/tmp/wt", "Permission denied"),
            "⚠ Could not enter session's working directory /tmp/wt: Permission denied"
        );
    }

}
