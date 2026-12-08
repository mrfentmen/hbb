//! Port of `tests/cron/test_cron_multiplex_served_profile_parity.py`:
//! cron settings resolve from the served profile, never the launch profile's
//! environ, both on the tick thread and under a fire-time secret scope.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};

use hermes_cron::env_settings::{build_profile_secret_scope, cron_env_setting, CronEnvSource};

struct EnvGuard {
    key: &'static str,
    old: Option<OsString>,
}

impl EnvGuard {
    fn set(key: &'static str, value: &str) -> Self {
        let old = std::env::var_os(key);
        std::env::set_var(key, value);
        Self { key, old }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.old {
            Some(value) => std::env::set_var(self.key, value),
            None => std::env::remove_var(self.key),
        }
    }
}

fn served_home(root: &Path, alpha_dotenv: &str) -> PathBuf {
    let alpha = root.join("profiles").join("alpha");
    fs::create_dir_all(&alpha).unwrap();
    fs::write(
        root.join(".env"),
        "HERMES_CRON_TIMEOUT=111\nHERMES_MODEL=default-model\n",
    )
    .unwrap();
    fs::write(alpha.join(".env"), alpha_dotenv).unwrap();
    alpha
}

#[test]
fn served_profile_setting_never_reads_default_profile_environ() {
    let tmp = tempfile::tempdir().unwrap();
    let alpha = served_home(tmp.path(), "HERMES_CRON_TIMEOUT=222\n");
    // The multiplexer process was launched with the default profile's .env.
    let _timeout = EnvGuard::set("HERMES_CRON_TIMEOUT", "111");
    let _model = EnvGuard::set("HERMES_MODEL", "default-model");

    assert_eq!(
        cron_env_setting("HERMES_CRON_TIMEOUT", "", CronEnvSource::Process),
        "111",
        "standalone reads its own environ"
    );

    // Bare tick thread: home override only, no installed secret scope.
    assert_eq!(
        cron_env_setting(
            "HERMES_CRON_TIMEOUT",
            "",
            CronEnvSource::ProfileHome(&alpha)
        ),
        "222"
    );
    assert_eq!(
        cron_env_setting("HERMES_MODEL", "", CronEnvSource::ProfileHome(&alpha)),
        "",
        "alpha has no HERMES_MODEL; default's must not leak"
    );

    // Fire: the scope installed by the multiplexer is authoritative.
    let scope = build_profile_secret_scope(&alpha);
    assert_eq!(
        cron_env_setting(
            "HERMES_CRON_TIMEOUT",
            "",
            CronEnvSource::SecretScope(&scope)
        ),
        "222"
    );
    assert_eq!(
        cron_env_setting("HERMES_MODEL", "", CronEnvSource::SecretScope(&scope)),
        "",
        "a scope miss never falls through to environ"
    );
    assert_eq!(
        cron_env_setting(
            "HERMES_MODEL",
            "fallback",
            CronEnvSource::SecretScope(&scope)
        ),
        "fallback"
    );
}

#[test]
fn served_profile_dotenv_templates_resolve_from_its_own_file() {
    let tmp = tempfile::tempdir().unwrap();
    let alpha = served_home(
        tmp.path(),
        "PROFILE_TIMEOUT_SECONDS=1800\n\
         HERMES_CRON_TIMEOUT=${PROFILE_TIMEOUT_SECONDS}\n\
         HERMES_MODEL=${HERMES_MODEL:-}\n\
         WITH_DEFAULT=${NO_SUCH_KEY:-fallback}\n",
    );
    let _model = EnvGuard::set("HERMES_MODEL", "default-model");
    let scope = build_profile_secret_scope(&alpha);

    for source in [
        CronEnvSource::ProfileHome(&alpha),
        CronEnvSource::SecretScope(&scope),
    ] {
        assert_eq!(
            cron_env_setting("HERMES_CRON_TIMEOUT", "", source),
            "1800",
            "an unscoped tick and the scoped fire must agree"
        );
        assert_eq!(cron_env_setting("HERMES_MODEL", "", source), "");
        assert_eq!(cron_env_setting("WITH_DEFAULT", "", source), "fallback");
    }
}

#[test]
fn empty_process_value_uses_default() {
    let _empty = EnvGuard::set("HBB_CRON_EMPTY_SETTING", "");
    assert_eq!(
        cron_env_setting("HBB_CRON_EMPTY_SETTING", "fallback", CronEnvSource::Process),
        "fallback"
    );
}
