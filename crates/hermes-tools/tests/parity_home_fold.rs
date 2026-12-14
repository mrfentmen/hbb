//! Parity oracles for `approval/detection/home_fold.py` @ a6d60ed (193 LOC).
//!
//! Upstream: `tests/approval/test_approval_hermes_home_spellings.py` (230 LOC)
//! and `tests/approval/test_approval_hermes_home_floor.py` (176 LOC). The
//! detector (`approval.detection.patterns.detect_dangerous_command`) is not
//! ported in this lane, so these tests drive the fold directly: a spelling is
//! "gated" exactly when the fold rewrites it to `~/.hermes/...`, and "clean"
//! when the fold leaves it without `~/.hermes`.

use std::env;
use std::sync::Mutex;

use hermes_constants::home::{
    OverrideToken, reset_hermes_home_override, set_hermes_home_override,
};
use hermes_tools::home_fold::{
    path_below, rewrite_resolved_hermes_home, rewrite_resolved_user_home,
};

static TEST_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard<'a> {
    key: &'a str,
    previous: Option<std::ffi::OsString>,
}

impl<'a> EnvGuard<'a> {
    fn set(key: &'a str, value: Option<&str>) -> Self {
        let previous = env::var_os(key);
        match value {
            Some(v) => env::set_var(key, v),
            None => env::remove_var(key),
        }
        EnvGuard { key, previous }
    }
}

impl Drop for EnvGuard<'_> {
    fn drop(&mut self) {
        match &self.previous {
            Some(v) => env::set_var(self.key, v),
            None => env::remove_var(self.key),
        }
    }
}

struct HermesHomeGuard {
    token: Option<OverrideToken>,
}

impl HermesHomeGuard {
    fn set(path: &str) -> Self {
        HermesHomeGuard {
            token: Some(set_hermes_home_override(Some(path))),
        }
    }
}

impl Drop for HermesHomeGuard {
    fn drop(&mut self) {
        if let Some(token) = self.token.take() {
            reset_hermes_home_override(token);
        }
    }
}

fn tmp_dir(name: &str) -> String {
    let dir = std::env::temp_dir().join(format!(
        "hermes_home_fold_{}_{}",
        std::process::id(),
        name
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create tmp");
    dir.to_string_lossy().into_owned()
}

// Upstream `TestSpellingsOfTheHermesHome` (native forms were always gated).
#[test]
fn native_hermes_home_folds_to_tilde_hermes() {
    let _lock = TEST_LOCK.lock().unwrap();
    let home = tmp_dir("native");
    let _hermes = HermesHomeGuard::set(&home);
    let _home = EnvGuard::set("HOME", Some("/home/tester"));
    let folded = rewrite_resolved_hermes_home(&format!("sed -i s/a/b/ {home}/config.yaml"));
    assert!(
        folded.contains("~/.hermes/config.yaml"),
        "unfolded: {folded}"
    );
}

// Upstream `windows_default_home` fixture: every shell spelling of the
// Windows default HERMES_HOME folds.
#[test]
fn every_spelling_of_windows_default_home_folds() {
    let _lock = TEST_LOCK.lock().unwrap();
    let profile = r"C:\Users\tester";
    let local = r"C:\Users\tester\AppData\Local";
    let hermes = r"C:\Users\tester\AppData\Local\hermes";
    let _home = EnvGuard::set("HOME", Some(profile));
    let _user = EnvGuard::set("USERPROFILE", Some(profile));
    let _local = EnvGuard::set("LOCALAPPDATA", Some(local));
    let _app = EnvGuard::set("APPDATA", Some(r"C:\Users\tester\AppData\Roaming"));
    let _hermes = HermesHomeGuard::set(hermes);
    for target in [
        "/c/Users/tester/AppData/Local/hermes/config.yaml",
        "/C/Users/tester/AppData/Local/hermes/config.yaml",
        "~/AppData/Local/hermes/config.yaml",
        "$HOME/AppData/Local/hermes/config.yaml",
        "${HOME}/AppData/Local/hermes/config.yaml",
        "$LOCALAPPDATA/hermes/config.yaml",
        "${LOCALAPPDATA}/hermes/config.yaml",
        "${USERPROFILE}/AppData/Local/hermes/config.yaml",
        r"%LOCALAPPDATA%\hermes\config.yaml",
    ] {
        let folded = rewrite_resolved_hermes_home(&format!("sed -i s/a/b/ {target}"));
        assert!(
            folded.contains("~/.hermes/config.yaml"),
            "unfolded {target}: {folded}"
        );
    }
}

// Upstream `TestUnrelatedPathsStaySafe`: siblings never become Hermes policy.
#[test]
fn sibling_config_yaml_does_not_fold() {
    let _lock = TEST_LOCK.lock().unwrap();
    let profile = r"C:\Users\tester";
    let _home = EnvGuard::set("HOME", Some(profile));
    let _user = EnvGuard::set("USERPROFILE", Some(profile));
    let _local = EnvGuard::set("LOCALAPPDATA", Some(r"C:\Users\tester\AppData\Local"));
    let _hermes = HermesHomeGuard::set(r"C:\Users\tester\AppData\Local\hermes");
    for target in [
        "/c/Users/tester/projects/app/config.yaml",
        "~/projects/app/config.yaml",
        "$LOCALAPPDATA/other/config.yaml",
        "/c/Users/tester/AppData/Local/hermes2/config.yaml",
    ] {
        let folded = rewrite_resolved_hermes_home(&format!("sed -i s/a/b/ {target}"));
        assert!(
            !folded.contains("~/.hermes/"),
            "sibling folded {target}: {folded}"
        );
    }
}

// Upstream `TestShellEscapedSpaceInWindowsHome`.
#[test]
fn escaped_profile_space_still_folds() {
    let _lock = TEST_LOCK.lock().unwrap();
    let profile = r"C:\Users\John Smith";
    let _home = EnvGuard::set("HOME", Some(profile));
    let _user = EnvGuard::set("USERPROFILE", Some(profile));
    let _local = EnvGuard::set("LOCALAPPDATA", Some(r"C:\Users\John Smith\AppData\Local"));
    let _hermes = HermesHomeGuard::set(r"C:\Users\John Smith\AppData\Local\hermes");
    let folded = rewrite_resolved_hermes_home(
        r"sed -i s/a/b/ /c/Users/John\ Smith/AppData/Local/hermes/config.yaml",
    );
    assert!(folded.contains("~/.hermes/config.yaml"), "{folded}");
    let clean = rewrite_resolved_hermes_home(
        r"sed -i s/a/b/ /c/Users/John\ Smith/AppData/Local/hermes2/config.yaml",
    );
    assert!(!clean.contains("~/.hermes/"), "{clean}");
}

// Upstream `test_a_custom_home_under_the_user_home_is_gated_on_any_os`.
#[test]
fn custom_home_under_user_home_folds_on_any_os() {
    let _lock = TEST_LOCK.lock().unwrap();
    let _home = EnvGuard::set("HOME", Some("/home/tester"));
    let _hermes = HermesHomeGuard::set("/home/tester/hermes-data");
    let folded = rewrite_resolved_hermes_home("sed -i s/a/b/ ~/hermes-data/config.yaml");
    assert!(folded.contains("~/.hermes/config.yaml"), "{folded}");
    let folded = rewrite_resolved_hermes_home("sed -i s/a/b/ $HOME/hermes-data/config.yaml");
    assert!(folded.contains("~/.hermes/config.yaml"), "{folded}");
    let clean = rewrite_resolved_hermes_home("sed -i s/a/b/ ~/hermes-data-old/config.yaml");
    assert!(!clean.contains("~/.hermes/"), "{clean}");
}

// Upstream floor: the bare Hermes home word folds so `mv $HERMES_HOME` is seen.
#[test]
fn bare_hermes_home_word_folds() {
    let _lock = TEST_LOCK.lock().unwrap();
    let home = tmp_dir("bare");
    let _hermes = HermesHomeGuard::set(&home);
    let folded = rewrite_resolved_hermes_home(&format!("mv {home} /tmp/x"));
    assert!(folded.contains("~/.hermes"), "{folded}");
    let clean = rewrite_resolved_hermes_home(&format!("mv {home}2 /tmp/x"));
    assert!(
        !clean.contains("~/.hermes/") && !clean.contains("~/.hermes "),
        "{clean}"
    );
}

// Upstream `TestEscapedSpaceFailsClosed`: an escaped space right after the
// home continues the name, so the sibling stays unfolded.
#[test]
fn escaped_space_after_home_continues_name() {
    let _lock = TEST_LOCK.lock().unwrap();
    let _home = EnvGuard::set("HOME", Some("/home/tester"));
    let _hermes = HermesHomeGuard::set("/home/tester/hermes data");
    let clean =
        rewrite_resolved_hermes_home(r"mv /home/tester/hermes\ data\ backup /home/tester/backup");
    assert!(!clean.contains("~/.hermes"), "{clean}");
    let folded =
        rewrite_resolved_hermes_home(r"sed -i s/a/b/ /home/tester/hermes\ data/config.yaml");
    assert!(folded.contains("~/.hermes/config.yaml"), "{folded}");
}

// Upstream child-name escapes still fold the home prefix.
#[test]
fn escaped_space_in_child_name_folds_home() {
    let _lock = TEST_LOCK.lock().unwrap();
    let _home = EnvGuard::set("HOME", Some("/home/tester"));
    let _hermes = HermesHomeGuard::set("/home/tester/.hermes");
    let folded = rewrite_resolved_user_home(r"rm /home/tester/My\ Documents/a.txt");
    assert!(folded.contains("~/My"), "{folded}");
}

// Depth-1 home `/root` must fold (upstream `_home_prefix_fold_regex` docs).
#[test]
fn depth_one_home_folds_with_separator() {
    let _lock = TEST_LOCK.lock().unwrap();
    let _home = EnvGuard::set("HOME", Some("/root"));
    let folded = rewrite_resolved_user_home("/root/.ssh/authorized_keys");
    assert!(folded.contains("~/.ssh/authorized_keys"), "{folded}");
    let clean = rewrite_resolved_user_home("root/file");
    assert!(!clean.contains("~/"), "{clean}");
}

// Upstream `TestPathBelowCaseFold` on a POSIX host: different case does not nest.
#[cfg(not(windows))]
#[test]
fn path_below_is_case_sensitive_on_posix() {
    assert_eq!(
        path_below(
            r"c:\users\tester",
            r"C:\Users\tester\AppData\Local\hermes"
        ),
        None
    );
    assert_eq!(
        path_below("/home/tester", "/home/tester/hermes-data"),
        Some("hermes-data".to_string())
    );
    assert_eq!(path_below("/home/tester", "/home/other/x"), None);
}

#[cfg(windows)]
#[test]
fn path_below_folds_case_on_windows() {
    assert_eq!(
        path_below(
            r"c:\users\tester",
            r"C:\Users\tester\AppData\Local\hermes"
        ),
        Some("AppData/Local/hermes".to_string())
    );
}
