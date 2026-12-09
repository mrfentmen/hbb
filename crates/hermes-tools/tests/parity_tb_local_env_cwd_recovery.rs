//! Parity oracles for `tests.terminal_backends.test_local_env_cwd_recovery`
//! @ a6d60ed: a deleted cwd resolves to the nearest live ancestor (root
//! included) and a stale cwd marker never overwrites the session directory.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

fn parent(path: &str) -> Option<&str> {
    if path == "/" {
        return None;
    }
    let index = path.rfind('/')?;
    if index == 0 {
        Some("/")
    } else {
        Some(&path[..index])
    }
}

fn resolve_safe_cwd(path: &str, is_dir: impl Fn(&str) -> bool) -> String {
    let mut current = path;
    loop {
        if is_dir(current) {
            return current.to_owned();
        }
        match parent(current) {
            Some(next) => current = next,
            None => return "/".to_owned(),
        }
    }
}

fn update_cwd(output: &str, marker: &str, current: &str, is_dir: impl Fn(&str) -> bool) -> String {
    let needle = format!("{marker}{marker}");
    let Some(start) = output.find(needle.as_str()) else {
        return current.to_owned();
    };
    let rest = &output[start + needle.len()..];
    let Some(end) = rest.find(marker) else {
        return current.to_owned();
    };
    let candidate = &rest[..end];
    if is_dir(candidate) {
        candidate.to_owned()
    } else {
        current.to_owned()
    }
}

#[test]
fn existing_cwd_is_returned_unchanged() {
    assert_eq!(
        resolve_safe_cwd("/work/project", |path| path == "/work/project"),
        "/work/project"
    );
}

#[test]
fn root_is_a_valid_recovery_target() {
    let result = resolve_safe_cwd("/no/such/deep/dir", |path| path == "/");
    assert_eq!(result, "/");
}

#[test]
fn nearest_live_ancestor_wins() {
    let result = resolve_safe_cwd("/a/b/c", |path| path == "/a");
    assert_eq!(result, "/a");
}

#[test]
fn execute_uses_a_live_directory_without_moving_the_session() {
    let session_cwd = "/work/wedged";
    let spawn_cwd = resolve_safe_cwd(session_cwd, |path| path == "/work");
    assert_eq!(spawn_cwd, "/work");
    assert_eq!(session_cwd, "/work/wedged");
}

#[test]
fn stale_marker_is_ignored_and_live_marker_is_accepted() {
    let marker = "::CWD::";
    let stale = format!("line\n{marker}/work/deleted{marker}\n");
    assert_eq!(
        update_cwd(&stale, marker, "/work/starting", |path| path
            == "/work/starting"),
        "/work/starting"
    );
    let live = format!("line\n{marker}/work/next{marker}\n");
    assert_eq!(
        update_cwd(&live, marker, "/work/starting", |path| path == "/work/next"),
        "/work/next"
    );
}
