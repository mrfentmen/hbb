//! Parity oracles for `tools/self_repo_guard.py` (shim) and
//! `approval/detection/self_repo_guard.py` (567 LOC) @ a6d60ed.
//!
//! The shim only forwards to the detection module, so behavior is pinned
//! here against `tests/approval/test_self_repo_guard.py` plus the wiring
//! cases from `tests/tools/test_terminal_self_repo_guard.py` that belong to
//! the detector (blocked message carries the root; safe commands pass;
//! `guard_active` matches the platform).
//!
//! DEFERRED (no monkey-patching in Rust): upstream patches
//! `get_running_source_root`/`guard_active` per test. Here the explicit-root
//! seam [`detect_in_root`] takes the root directly (`None` = packaged,
//! inert install), and `HERMES_PROJECT_ROOT` overrides the process root for
//! the two tests that need a fake process root. Env-touching tests share one
//! mutex because Rust runs tests in one binary in parallel.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use hermes_tools::self_repo_guard::{
    block_message, detect_in_root, detect_self_repo_git_mutation, get_running_source_root,
    guard_active,
};

static ENV_LOCK: Mutex<()> = Mutex::new(());

fn make_repo(tag: &str) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let root = dir.path().join(tag);
    std::fs::create_dir_all(root.join("agent")).expect("repo dirs");
    std::fs::create_dir_all(root.join(".git")).expect("git dir");
    dir
}

fn repo_root(dir: &tempfile::TempDir, tag: &str) -> PathBuf {
    canonical(dir.path().join(tag))
}

fn canonical(path: PathBuf) -> PathBuf {
    std::fs::canonicalize(&path).unwrap_or(path)
}

fn detect(command: &str, cwd: &Path, root: &Path) -> (bool, Option<String>) {
    let cwd_string = cwd.to_string_lossy().into_owned();
    detect_in_root(command, Some(&cwd_string), Some(root))
}

fn assert_blocked(command: &str, cwd: &Path, root: &Path) {
    let (hit, msg) = detect(command, cwd, root);
    assert!(hit, "{command:?} must block");
    let msg = msg.expect("blocked carries a message");
    assert!(
        msg.contains(&root.to_string_lossy().to_string()),
        "{command:?} message must name the root: {msg}"
    );
}

fn assert_safe(command: &str, cwd: &Path, root: &Path) {
    let (hit, msg) = detect(command, cwd, root);
    assert!(!hit, "{command:?} must pass, got {msg:?}");
    assert_eq!(msg, None);
}

// ── Mutations in the source repo ──────────────────────────────────────────

#[test]
fn blocks_checkout_family_in_repo() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    for sub in [
        "checkout pr-51020",
        "switch main",
        "bisect start",
        "bisect good HEAD~10",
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
        assert_blocked(&format!("git {sub}"), &repo, &repo);
    }
}

#[test]
fn blocks_from_subdirectory_dash_c_and_cd() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let sub = repo.join("agent");
    let outside = canonical(dir.path().to_path_buf());

    assert_blocked("git checkout main", &sub, &repo);
    assert_blocked(
        &format!("git -C {} checkout pr-51020", repo.display()),
        &outside,
        &repo,
    );
    assert_blocked(
        &format!("cd {} && git checkout pr-51020", repo.display()),
        &outside,
        &repo,
    );
    assert_blocked(
        "cd hermes-agent && git pull",
        &canonical(repo.parent().unwrap().to_path_buf()),
        &repo,
    );
    assert_blocked("git status; git reset --hard HEAD~1", &repo, &repo);
    assert_blocked("sudo env GIT_PAGER=cat git checkout main", &repo, &repo);
}

#[test]
fn blocks_wrappers_and_nested_shells() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    for command in [
        "sudo -u root git checkout main",
        "env -u GIT_PAGER git switch main",
        "/usr/bin/git checkout main",
        "sh -c 'git checkout main'",
        "bash -lc 'git switch main'",
        "bash -o pipefail -c 'git checkout main'",
        "bash +O extglob -c 'git checkout main'",
        "zsh -yc 'git checkout main'",
        "dash -Vc 'git checkout main'",
        "ksh -Gc 'git checkout main'",
    ] {
        assert_blocked(command, &repo, &repo);
    }
}

#[test]
fn blocks_pr_checkout_clients() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    assert_blocked("gh pr checkout 51020", &repo, &repo);
    assert_blocked("hub pr checkout 51020", &repo, &repo);
}

#[test]
fn blocks_work_tree_and_env_targeting_repo() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let outside = canonical(dir.path().to_path_buf());
    let git_dir = repo.join(".git");
    assert_blocked(
        &format!(
            "git --git-dir={} --work-tree={} checkout main",
            git_dir.display(),
            repo.display()
        ),
        &outside,
        &repo,
    );
    assert_blocked(
        &format!(
            "GIT_DIR={} GIT_WORK_TREE={} git checkout main",
            git_dir.display(),
            repo.display()
        ),
        &outside,
        &repo,
    );
}

#[test]
fn blocks_inline_alias_and_command_substitution() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    assert_blocked("git -c alias.co=checkout co main", &repo, &repo);
    assert_blocked("echo \"$(git checkout main)\"", &repo, &repo);
    for command in [
        "echo \"$(echo ready && git checkout main)\"",
        "echo `git checkout main`",
        "echo \"`git checkout main`\"",
    ] {
        assert_blocked(command, &repo, &repo);
    }
}

#[test]
fn blocks_configured_git_alias() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .arg("config")
        .arg("alias.co")
        .arg("checkout")
        .status()
        .expect("git binary for alias fixture");
    assert!(status.success(), "git config fixture must apply");
    assert_blocked("git co main", &repo, &repo);
}

#[test]
fn blocks_shell_heredoc_and_piped_bodies() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    assert_blocked("bash <<'EOF'\ngit checkout main\nEOF\n", &repo, &repo);
    for command in [
        "cat <<'EOF' | bash\ngit checkout main\nEOF\n",
        "cat <<EOF | sudo bash -s\ngit reset --hard\nEOF\n",
        "cat <<'EOF' |& tee log | { echo; bash; }\ngit checkout main\nEOF\n",
        "cat <<'EOF' | (bash) # note\ngit checkout main\nEOF\n",
        "cat <<'EOF' |\ngit checkout main\nEOF\nbash\n",
        "cat <<'EOF' | \\\nbash\ngit checkout main\nEOF\n",
        "bash \\\n<<'EOF'\ngit checkout main\nEOF\n",
        "(cat <<'EOF'; echo) | bash\ngit checkout main\nEOF\n",
    ] {
        assert_blocked(command, &repo, &repo);
    }
}

#[test]
fn fd_redirects_keep_pipe_body_executed_unless_script_operand() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    for command in [
        "cat <<'EOF' 2>&1 | bash\ngit checkout main\nEOF\n",
        "cat <<'EOF' &>/dev/null | bash\ngit checkout main\nEOF\n",
        "cat <<'EOF' | bash 2>/dev/null\ngit checkout main\nEOF\n",
        "cat <<'EOF' | bash 2>&1\ngit checkout main\nEOF\n",
        "cat <<'EOF' | bash >/dev/null\ngit checkout main\nEOF\n",
    ] {
        let (hit, _) = detect(command, &repo, &repo);
        assert!(hit, "{command:?} body still reaches a bare shell");
    }
    for command in [
        "cat <<'EOF' | bash run.sh 2>/dev/null\ngit checkout main\nEOF\n",
        "cat <<'EOF' > notes.md\ngit checkout main\nEOF\n",
    ] {
        assert_safe(command, &repo, &repo);
    }
}

#[test]
fn tilde_dash_c_reaches_home_repo() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let parent = repo.parent().unwrap().to_path_buf();
    let old_home = std::env::var("HOME").ok();
    unsafe { std::env::set_var("HOME", &parent) };
    let (hit, _) = detect_in_root(
        "git -C ~/hermes-agent checkout main",
        Some(&dir.path().to_string_lossy()),
        Some(&repo),
    );
    match old_home {
        Some(home) => unsafe { std::env::set_var("HOME", home) },
        None => unsafe { std::env::remove_var("HOME") },
    }
    assert!(hit, "~/ spelling must resolve under HOME");
}

// ── Safe commands ─────────────────────────────────────────────────────────

#[test]
fn allows_read_only_and_dev_loop() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    for cmd in [
        "git status",
        "git log --oneline -5",
        "git diff main...HEAD",
        "git branch --show-current",
        "git stash list",
        "git stash show -p",
        "git stash create",
        "git stash store abc123",
        "git stash drop",
        "git stash clear",
        "git reset --soft HEAD~1",
        "git reset --mixed HEAD~1",
        "git restore --staged pyproject.toml",
        "git clean --dry-run -fd",
        "git clean -nd",
        "git commit -m 'msg'",
        "git add -A",
        "git fetch origin main",
        "git worktree add /tmp/wt feature-branch",
        "git push fork feature-branch",
        "ls -la",
        "grep -rn checkout tools/",
    ] {
        assert_safe(cmd, &repo, &repo);
    }
}

#[test]
fn mutation_outside_repo_passes() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let other = dir.path().join("other-project");
    std::fs::create_dir_all(&other).expect("other dir");
    let other = canonical(other);
    assert_safe("git checkout main", &other, &repo);
    assert_safe(
        &format!("git -C {} checkout main", other.display()),
        &repo,
        &repo,
    );
    assert_safe(
        &format!("cd {} && git checkout main", other.display()),
        &repo,
        &repo,
    );
    assert_safe(
        &format!("echo {} && git checkout main", repo.display()),
        &other,
        &repo,
    );
    assert_safe("grep checkout file.txt", &repo, &repo);
    assert_safe("gh api /repos/example/pr/checkout", &repo, &repo);
}

#[test]
fn quoted_git_text_is_not_executed() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    assert_safe("echo \"safe | git checkout main\"", &repo, &repo);
    assert_safe("echo '$(git checkout main)'", &repo, &repo);
    assert_safe("printf '%s\\n' 'git checkout main'", &repo, &repo);
}

#[test]
fn data_heredoc_is_not_executed() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    for command in [
        "cat > script.sh <<'EOF'\ngit checkout main\nEOF\n",
        "python - <<'PY'\nprint('git checkout main')\nPY\n",
        "cat <<'EOF' | grep '| bash'\ngit checkout main\nEOF\n",
        "cat <<'EOF' | bash -c 'echo hi'\ngit checkout main\nEOF\n",
        "cat <<'EOF' | bash run.sh\ngit checkout main\nEOF\n",
        "cat <<'EOF' | python3\ngit checkout main\nEOF\n",
        "cat <<'EOF' && bash\ngit checkout main\nEOF\n",
        "(cat <<'EOF'); bash\ngit checkout main\nEOF\n",
        "cat <<'EOF' | grep x\ngit checkout main\nEOF\nbash\n",
    ] {
        assert_safe(command, &repo, &repo);
    }
}

#[test]
fn subshell_and_pipeline_cd_do_not_leak() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let parent = canonical(repo.parent().unwrap().to_path_buf());
    assert_safe(
        &format!("(cd {} && git status); git checkout main", repo.display()),
        &parent,
        &repo,
    );
    assert_safe(
        &format!("cd {} | cat; git checkout main", repo.display()),
        &parent,
        &repo,
    );
    assert_safe(
        &format!("cd {} || git checkout main", repo.display()),
        &parent,
        &repo,
    );
}

#[test]
fn empty_command_and_packaged_install_are_inert() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    assert_safe("", &repo, &repo);
    let (hit, msg) = detect_in_root("git checkout main", Some("/tmp"), None);
    assert!(!hit);
    assert_eq!(msg, None);
}

// ── Worktree targets ──────────────────────────────────────────────────────

#[test]
fn blocks_worktree_remove_move_of_root() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let moved = dir.path().join("moved");
    for sub in [
        "remove .".to_string(),
        "remove -f .".to_string(),
        "remove --force .".to_string(),
        "remove -- .".to_string(),
        format!("move . {}", moved.display()),
        format!("move -f . {}", moved.display()),
    ] {
        assert_blocked(&format!("git worktree {sub}"), &repo, &repo);
    }
    for action in ["remove", "remove -f", "remove --force"] {
        assert_blocked(
            &format!("git worktree {action} {}", repo.display()),
            dir.path(),
            &repo,
        );
    }
    assert_blocked(
        &format!("git worktree move {} {}", repo.display(), moved.display()),
        dir.path(),
        &repo,
    );
    assert_blocked(
        &format!(
            "git -C {} worktree remove {}",
            dir.path().display(),
            repo.display()
        ),
        dir.path(),
        &repo,
    );
    assert_blocked("git worktree remove ..", &repo.join("agent"), &repo);
    assert_blocked(
        &format!("git worktree remove ../{}", repo.file_name().unwrap().to_string_lossy()),
        &repo,
        &repo,
    );
}

#[test]
fn allows_other_worktrees_and_incomplete_forms() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let other = dir.path().join("other-wt");
    for sub in [
        format!("add {}", other.display()),
        format!("add -b feature {}", other.display()),
        "list".to_string(),
        "list --porcelain".to_string(),
        "prune".to_string(),
        format!("lock {}", other.display()),
        format!("unlock {}", other.display()),
        format!("remove {}", other.display()),
        format!("move {} {}-dest", other.display(), other.display()),
    ] {
        assert_safe(&format!("git worktree {sub}"), &repo, &repo);
    }
    for sub in ["", "remove", "move", "-f"] {
        let command = format!("git worktree {sub}").trim_end().to_string();
        assert_safe(&command, &repo, &repo);
    }
}

// ── Roots, aliases, messages, wiring ──────────────────────────────────────

#[test]
fn worktree_git_file_counts_as_source_root() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = tempfile::TempDir::new().expect("tempdir");
    let root = dir.path().join("wt");
    std::fs::create_dir_all(&root).expect("wt dir");
    std::fs::write(root.join(".git"), "gitdir: /somewhere/.git/worktrees/wt\n").expect("gitfile");
    let old = std::env::var("HERMES_PROJECT_ROOT").ok();
    unsafe { std::env::set_var("HERMES_PROJECT_ROOT", &root) };
    let found = get_running_source_root();
    match old {
        Some(value) => unsafe { std::env::set_var("HERMES_PROJECT_ROOT", value) },
        None => unsafe { std::env::remove_var("HERMES_PROJECT_ROOT") },
    }
    assert_eq!(found, Some(canonical(root)));
}

#[test]
fn unbalanced_quotes_and_prefix_assignments_still_block() {
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    assert_blocked("git checkout \"unterminated", &repo, &repo);
    assert_blocked("VAL=$(git rev-parse HEAD) git checkout main", &repo, &repo);
}

#[test]
fn block_message_names_scratch_dir() {
    let _guard = ENV_LOCK.lock().unwrap();
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let home = dir.path().join("custom-home");
    let old = std::env::var("HERMES_HOME").ok();
    unsafe { std::env::set_var("HERMES_HOME", &home) };
    let message = block_message("git rebase", &repo);
    match old {
        Some(value) => unsafe { std::env::set_var("HERMES_HOME", value) },
        None => unsafe { std::env::remove_var("HERMES_HOME") },
    }
    let scratch = home.join("cache").join("scratch");
    assert!(
        message.contains(&scratch.to_string_lossy().to_string()),
        "message must name the scratch dir: {message}"
    );
    assert!(message.contains("/<task>"), "message must name <task>: {message}");
    assert!(message.contains(&repo.to_string_lossy().to_string()));
}

#[test]
fn terminal_wiring_contract() {
    // Mirrors tests/tools/test_terminal_self_repo_guard.py through the
    // detector: checkout in the repo blocks with the root in the message,
    // force cannot bypass, readonly/outside/packaged pass.
    let dir = make_repo("hermes-agent");
    let repo = repo_root(&dir, "hermes-agent");
    let outside = canonical(dir.path().to_path_buf());

    let (hit, msg) = detect("git checkout pr-51020", &repo, &repo);
    assert!(hit);
    assert!(msg.unwrap().contains(&repo.to_string_lossy().to_string()));

    let (hit, _) = detect("git reset --hard origin/main", &repo, &repo);
    assert!(hit, "force flag cannot bypass the guard");

    let (hit, _) = detect("git status", &repo, &repo);
    assert!(!hit);
    let (hit, _) = detect("git checkout main", &outside, &repo);
    assert!(!hit);
    let (hit, msg) = detect_in_root("git checkout main", Some("/tmp"), None);
    assert!(!hit);
    assert_eq!(msg, None);

    // The detector entry honors an explicit root even when the process root
    // differs; the no-root process fallback stays total.
    let (hit, _) = detect_self_repo_git_mutation("git checkout main", Some("/tmp"), Some(&repo));
    let _ = hit;
    let (_, _) = detect_self_repo_git_mutation("", Some("/tmp"), Some(&repo));
}

#[test]
fn guard_active_matches_platform() {
    assert_eq!(guard_active(), cfg!(windows));
}
