//! Parity tests for `plugins/platforms/discord/adapter_config_readers.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_discord_prompt_timeout_config.py` (default/clamp/cap),
//! `tests/gateway/test_discord_component_auth.py` (admin-gate resolver), and the DM opt-in
//! contract guarded by `tests/gateway/test_discord_roles_dm_scope.py`. The config reader is the
//! same seam upstream tests patch: the raw config mapping is supplied as data.

use std::collections::BTreeSet;

use hermes_platforms::discord::{
    read_discord_prompt_timeout, read_dm_role_auth_guild, resolve_exec_approval_admin_gate,
    DISCORD_PROMPT_TIMEOUT_DEFAULT, DISCORD_PROMPT_TIMEOUT_MAX, DISCORD_PROMPT_TIMEOUT_MIN,
};
use serde_json::{json, Value};

// ---- approvals.discord_prompt_timeout -------------------------------------

#[test]
fn timeout_explicit_int_value() {
    let cfg = json!({"approvals": {"discord_prompt_timeout": 600}});
    assert_eq!(read_discord_prompt_timeout(Some(&cfg)), 600);
}

#[test]
fn timeout_numeric_string_accepted() {
    let cfg = json!({"approvals": {"discord_prompt_timeout": "450"}});
    assert_eq!(read_discord_prompt_timeout(Some(&cfg)), 450);
}

#[test]
fn timeout_malformed_value_falls_back_to_default() {
    let cfg = json!({"approvals": {"discord_prompt_timeout": "five minutes"}});
    assert_eq!(
        read_discord_prompt_timeout(Some(&cfg)),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
}

#[test]
fn timeout_missing_or_empty_falls_back_to_default() {
    assert_eq!(
        read_discord_prompt_timeout(None),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
    assert_eq!(
        read_discord_prompt_timeout(Some(&json!({}))),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
    let empty = json!({"approvals": {"discord_prompt_timeout": ""}});
    assert_eq!(
        read_discord_prompt_timeout(Some(&empty)),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
    // A root/section that is not a mapping is the upstream `except Exception` path.
    assert_eq!(
        read_discord_prompt_timeout(Some(&json!(["approvals"]))),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
    assert_eq!(
        read_discord_prompt_timeout(Some(&json!({"approvals": null}))),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
}

#[test]
fn timeout_clamped_to_minimum() {
    let cfg = json!({"approvals": {"discord_prompt_timeout": 5}});
    assert_eq!(
        read_discord_prompt_timeout(Some(&cfg)),
        DISCORD_PROMPT_TIMEOUT_MIN
    );
    let negative = json!({"approvals": {"discord_prompt_timeout": -1}});
    assert_eq!(
        read_discord_prompt_timeout(Some(&negative)),
        DISCORD_PROMPT_TIMEOUT_MIN
    );
}

#[test]
fn timeout_hour_long_value_and_safe_upper_bound() {
    let hour = json!({"approvals": {"discord_prompt_timeout": 3600}});
    assert_eq!(read_discord_prompt_timeout(Some(&hour)), 3600);
    let huge = json!({"approvals": {
        "discord_prompt_timeout": DISCORD_PROMPT_TIMEOUT_MAX + 1
    }});
    assert_eq!(
        read_discord_prompt_timeout(Some(&huge)),
        DISCORD_PROMPT_TIMEOUT_MAX
    );
}

#[test]
fn timeout_ignores_sibling_approval_keys() {
    // The profile config always carries `approvals.timeout`; it is a different setting.
    let cfg = json!({"approvals": {"timeout": 7200}});
    assert_eq!(
        read_discord_prompt_timeout(Some(&cfg)),
        DISCORD_PROMPT_TIMEOUT_DEFAULT
    );
}

// ---- discord.dm_role_auth_guild -------------------------------------------

#[test]
fn dm_guild_defaults_to_none() {
    assert_eq!(read_dm_role_auth_guild(None), None);
    assert_eq!(read_dm_role_auth_guild(Some(&json!({}))), None);
    let empty = json!({"discord": {"dm_role_auth_guild": ""}});
    assert_eq!(read_dm_role_auth_guild(Some(&empty)), None);
    let zero = json!({"discord": {"dm_role_auth_guild": 0}});
    assert_eq!(read_dm_role_auth_guild(Some(&zero)), None);
    let negative = json!({"discord": {"dm_role_auth_guild": -1}});
    assert_eq!(read_dm_role_auth_guild(Some(&negative)), None);
}

#[test]
fn dm_guild_accepts_int_and_numeric_string() {
    let int = json!({"discord": {"dm_role_auth_guild": 222222}});
    assert_eq!(read_dm_role_auth_guild(Some(&int)), Some(222_222));
    let string = json!({"discord": {"dm_role_auth_guild": "42"}});
    assert_eq!(read_dm_role_auth_guild(Some(&string)), Some(42));
    let padded = json!({"discord": {"dm_role_auth_guild": " 100 "}});
    assert_eq!(read_dm_role_auth_guild(Some(&padded)), Some(100));
}

#[test]
fn dm_guild_malformed_or_wrong_section_is_none() {
    let malformed = json!({"discord": {"dm_role_auth_guild": "public"}});
    assert_eq!(read_dm_role_auth_guild(Some(&malformed)), None);
    let wrong_section = json!({"approvals": {"dm_role_auth_guild": 42}});
    assert_eq!(read_dm_role_auth_guild(Some(&wrong_section)), None);
    let no_section = json!({"discord": null});
    assert_eq!(read_dm_role_auth_guild(Some(&no_section)), None);
}

// ---- require_admin_for_exec_approval / allow_admin_from --------------------

fn admin_ids(ids: &[&str]) -> BTreeSet<String> {
    ids.iter().map(|id| (*id).to_string()).collect()
}

#[test]
fn admin_gate_defaults_off() {
    assert_eq!(
        resolve_exec_approval_admin_gate(None),
        (false, BTreeSet::new())
    );
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&json!({}))),
        (false, BTreeSet::new())
    );
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&json!(["not", "a", "mapping"]))),
        (false, BTreeSet::new())
    );
    let explicit_off = json!({
        "require_admin_for_exec_approval": false,
        "allow_admin_from": ["111"]
    });
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&explicit_off)),
        (false, BTreeSet::new())
    );
}

#[test]
fn admin_gate_on_parses_admins() {
    let csv = json!({
        "require_admin_for_exec_approval": true,
        "allow_admin_from": "111, 222"
    });
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&csv)),
        (true, admin_ids(&["111", "222"]))
    );

    // The list form normalizes identically, and the toggle accepts Python's truthy strings.
    let list = json!({
        "require_admin_for_exec_approval": "true",
        "allow_admin_from": [111, 222]
    });
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&list)),
        (true, admin_ids(&["111", "222"]))
    );
    let yes = json!({
        "require_admin_for_exec_approval": " YES ",
        "allow_admin_from": 111
    });
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&yes)),
        (true, admin_ids(&["111"]))
    );
    let one = json!({
        "require_admin_for_exec_approval": 1,
        "allow_admin_from": "111,, 222 ,"
    });
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&one)),
        (true, admin_ids(&["111", "222"]))
    );
}

#[test]
fn admin_gate_on_with_no_admins_fails_closed() {
    let missing = json!({"require_admin_for_exec_approval": true});
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&missing)),
        (true, BTreeSet::new())
    );
    let empty = json!({
        "require_admin_for_exec_approval": true,
        "allow_admin_from": ""
    });
    assert_eq!(
        resolve_exec_approval_admin_gate(Some(&empty)),
        (true, BTreeSet::new())
    );
}

#[test]
fn admin_gate_false_like_toggle_strings_stay_off() {
    for toggle in ["false", "no", "0", "off", " TRUEish "] {
        let extra = json!({
            "require_admin_for_exec_approval": toggle,
            "allow_admin_from": ["111"]
        });
        assert_eq!(
            resolve_exec_approval_admin_gate(Some(&extra)),
            (false, BTreeSet::new())
        );
    }
}

#[test]
fn readers_are_reexported_from_the_discord_adapter_module() {
    // Upstream tests import these from `plugins.platforms.discord.adapter`.
    let cfg: Value = json!({
        "discord": {"dm_role_auth_guild": 42},
        "approvals": {"discord_prompt_timeout": 600}
    });
    assert_eq!(
        hermes_platforms::discord::read_dm_role_auth_guild(Some(&cfg)),
        Some(42)
    );
    assert_eq!(
        hermes_platforms::discord::read_discord_prompt_timeout(Some(&cfg)),
        600
    );
    assert_eq!(
        hermes_platforms::discord_config_readers::read_discord_prompt_timeout(Some(&cfg)),
        600
    );
}
