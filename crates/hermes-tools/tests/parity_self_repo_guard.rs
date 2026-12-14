//! Parity oracles for `approval/detection/self_repo_guard.py` @ a6d60ed,
//! via the `tools/self_repo_guard.py` shim (34-line forwarder).
//!
//! Upstream tests: `tests/approval/test_self_repo_guard.py` (blocks / allows /
//! worktree / resolution / unparseable / block-message) and
//! `tests/tools/test_terminal_self_repo_guard.py` (terminal wiring +
//! `guard_active() == (os.name == "nt")`). Terminal wiring itself belongs to
//! the terminal tool; here we pin the guard contract the wiring relies on.

use std::path::Path;

use hermes_tools::self_repo_guard::{
    block_message_with_scratch, detect_self_repo_git_mutation, guard_active,
};
use tempfile::tempdir;

fn repo_root() -> tempfile::TempDir {
    tempdir().expect("scratch repo")
}

fn detect(command: &str, cwd: &Path, root: &Path) -> (bool, Option<String>) {
    detect_self_repo_git_mutation(command, Some(cwd), Some(root))
}

fn assert_blocked(command: &str, cwd: &Path, root: &Path) {
    let (hit, msg) = detect(command, cwd, root);
    assert!(hit, "expected block: {command}");
    let msg = msg.expect("block message");
    assert!(
        msg.contains(&root.to_string_lossy().to_string()),
        "message names root: {msg}"
    );
}

fn assert_allowed(command: &str, cwd: &Path, root: &Path) {
    let (hit, _) = detect(command, cwd, root);
    assert!(!hit, "expected allow: {command}");
}

// ── blocks: worktree mutations in the repo ──────────────────────────────

#[test]
fn blocks_core_mutations_in_repo() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    for sub in [
        "checkout main",
        "switch main",
        "bisect start",
        "reset --hard origin/main",
        "reset --har origin/main",
        "rebase origin/main",
        "merge origin/main",
        "pull",
        "restore .",
        "stash",
        "stash pop",
        "clean -fd",
        "cherry-pick abc123",
        "revert HEAD",
    ] {
        assert_blocked(&format!("git {sub}"), &root, &root);
    }
}

#[test]
fn blocks_from_subdirectory() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let sub = root.join("agent");
    std::fs::create_dir(&sub).unwrap();
    assert_blocked("git checkout main", &sub, &root);
}

#[test]
fn dash_c_targeting_repo_from_outside() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let outside = tempdir().unwrap();
    let out = outside.path().canonicalize().unwrap();
    assert_blocked(&format!("git -C {} checkout main", root.display()), &out, &root);
}

#[test]
fn cd_into_repo_then_checkout() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let outside = tempdir().unwrap();
    let out = outside.path().canonicalize().unwrap();
    assert_blocked(&format!("cd {} && git checkout main", root.display()), &out, &root);
}

#[test]
fn mutation_after_safe_command() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("git status; git reset --hard HEAD~1", &root, &root);
}

#[test]
fn wrappers_and_nested_shells() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    for c in [
        "sudo env GIT_PAGER=cat git checkout main",
        "sudo -u root git checkout main",
        "/usr/bin/git checkout main",
        "sh -c 'git checkout main'",
        "bash -lc 'git switch main'",
        "bash -o pipefail -c 'git checkout main'",
        "zsh -yc 'git checkout main'",
        "dash -c 'git checkout main'",
    ] {
        assert_blocked(c, &root, &root);
    }
}

#[test]
fn pr_checkout_clients_blocked() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("gh pr checkout 51020", &root, &root);
    assert_blocked("hub pr checkout 51020", &root, &root);
}

#[test]
fn explicit_work_tree_targeting_repo() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let git = root.join(".git");
    std::fs::create_dir_all(&git).unwrap();
    let outside = tempdir().unwrap();
    let out = outside.path().canonicalize().unwrap();
    assert_blocked(
        &format!(
            "git --git-dir={} --work-tree={} checkout main",
            git.display(),
            root.display()
        ),
        &out,
        &root,
    );
}

#[test]
fn mutation_in_command_substitution() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked(r#"echo "$(git checkout main)""#, &root, &root);
    assert_blocked("echo `git checkout main`", &root, &root);
}

#[test]
fn shell_heredoc_body_is_scanned() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("bash <<'EOF'\ngit checkout main\nEOF\n", &root, &root);
}

#[test]
fn heredoc_piped_to_bare_shell_is_scanned() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked(
        "cat <<'EOF' | bash\ngit checkout main\nEOF\n",
        &root,
        &root,
    );
    assert_blocked(
        "cat <<EOF | sudo bash -s\ngit reset --hard\nEOF\n",
        &root,
        &root,
    );
}

#[test]
fn unbalanced_quotes_fall_back_to_block() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("git checkout \"unterminated", &root, &root);
}

// ── allows: safe commands ───────────────────────────────────────────────

#[test]
fn allows_read_only_and_safe_variants() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    for cmd in [
        "git status",
        "git log --oneline -5",
        "git diff main...HEAD",
        "git stash list",
        "git stash show -p",
        "git stash create",
        "git reset --soft HEAD~1",
        "git reset --mixed HEAD~1",
        "git restore --staged pyproject.toml",
        "git clean --dry-run -fd",
        "git clean -nd",
        "git fetch origin main",
        "git worktree add /tmp/wt feature-branch",
        "ls -la",
        "grep -rn checkout tools/",
    ] {
        assert_allowed(cmd, &root, &root);
    }
}

#[test]
fn mutation_in_other_repo_is_allowed() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let other = tempdir().unwrap();
    let out = other.path().canonicalize().unwrap();
    std::fs::create_dir_all(&out).unwrap();
    assert_allowed("git checkout main", &out, &root);
}

#[test]
fn dash_c_redirects_out_of_repo() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let other = tempdir().unwrap();
    let out = other.path().canonicalize().unwrap();
    assert_allowed(
        &format!("git -C {} checkout main", out.display()),
        &root,
        &root,
    );
}

#[test]
fn cd_out_of_repo_then_checkout_is_allowed() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let other = tempdir().unwrap();
    let out = other.path().canonicalize().unwrap();
    assert_allowed(
        &format!("cd {} && git checkout main", out.display()),
        &root,
        &root,
    );
}

#[test]
fn quoted_git_text_is_not_executed() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    for c in [
        r#"echo "safe | git checkout main""#,
        "echo '$(git checkout main)'",
        "printf '%s\\n' 'git checkout main'",
    ] {
        assert_allowed(c, &root, &root);
    }
}

#[test]
fn data_heredoc_is_not_executed() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    for c in [
        "cat > script.sh <<'EOF'\ngit checkout main\nEOF\n",
        "cat <<'EOF' | grep '| bash'\ngit checkout main\nEOF\n",
        "cat <<'EOF' | bash -c 'echo hi'\ngit checkout main\nEOF\n",
        "cat <<'EOF' && bash\ngit checkout main\nEOF\n",
    ] {
        assert_allowed(c, &root, &root);
    }
}

#[test]
fn subshell_cd_does_not_leak() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let parent = root.parent().unwrap();
    assert_allowed(
        &format!("(cd {} && git status); git checkout main", root.display()),
        parent,
        &root,
    );
}

#[test]
fn pipeline_cd_does_not_leak() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let parent = root.parent().unwrap();
    assert_allowed(
        &format!("cd {} | cat; git checkout main", root.display()),
        parent,
        &root,
    );
}

#[test]
fn empty_command_is_allowed() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_allowed("", &root, &root);
}

#[test]
fn packaged_install_without_root_is_allowed() {
    // Upstream monkeypatches `get_running_source_root` to None: nothing to
    // protect, so even a worktree mutation passes through. An empty
    // `HERMES_PROJECT_ROOT` forces the same `None` here; other tests pass an
    // explicit root so they never read this variable.
    let key = "HERMES_PROJECT_ROOT";
    let old = std::env::var_os(key);
    std::env::set_var(key, "");
    let (hit, msg) = detect_self_repo_git_mutation("git checkout main", Some(Path::new("/tmp")), None);
    match old {
        Some(v) => std::env::set_var(key, v),
        None => std::env::remove_var(key),
    }
    assert!(!hit);
    assert!(msg.is_none());
}

// ── worktree targeting ──────────────────────────────────────────────────

#[test]
fn blocks_worktree_remove_of_root() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("git worktree remove .", &root, &root);
    let outside = tempdir().unwrap();
    let out = outside.path().canonicalize().unwrap();
    assert_blocked(
        &format!("git worktree remove {}", root.display()),
        &out,
        &root,
    );
}

#[test]
fn allows_other_worktrees_and_add() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let other = tempdir().unwrap();
    let o = other.path().canonicalize().unwrap();
    assert_allowed(
        &format!("git worktree add {} feature", o.join("wt").display()),
        &root,
        &root,
    );
    assert_allowed("git worktree list", &root, &root);
    assert_allowed(
        &format!("git worktree remove {}", o.join("other-wt").display()),
        &root,
        &root,
    );
}

// ── message + platform ──────────────────────────────────────────────────

#[test]
fn block_message_names_scratch_task() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    let scratch = tempdir().unwrap();
    let msg = block_message_with_scratch("git rebase", &root, scratch.path());
    assert!(msg.contains("git rebase"));
    assert!(msg.contains(&root.to_string_lossy().to_string()));
    assert!(msg.contains("<task>"));
    assert!(msg.contains(&scratch.path().to_string_lossy().to_string()));
}

#[test]
fn inline_git_alias_is_resolved() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("git -c alias.co=checkout co main", &root, &root);
}

#[test]
fn gh_non_checkout_subcommand_is_allowed() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_allowed("gh api /repos/example/pr/checkout", &root, &root);
}

#[test]
fn assignment_prefix_with_substitution_still_blocks() {
    let repo = repo_root();
    let root = repo.path().canonicalize().unwrap();
    assert_blocked("VAL=$(git rev-parse HEAD) git checkout main", &root, &root);
}

#[test]
fn guard_active_matches_windows_target() {
    assert_eq!(guard_active(), cfg!(target_os = "windows"));
}
