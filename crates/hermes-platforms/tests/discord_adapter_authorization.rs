//! PARITY evidence for `plugins/platforms/discord/adapter_authorization.py` @ a6d60ed:
//! the author classification (including flagless webhooks) and fresh membership
//! re-authorization from `tests/plugins/platforms/test_discord_reauthorize_allowed_roles.py`.
//! Executable check deferred to CI (RULES §0.1); this file is the evidence.

use hermes_platforms::platforms::discord::adapter_authorization as authz;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::time::Duration;

fn config_with(value: authz::GateValue) -> authz::DiscordPlatformConfig {
    let mut extra = BTreeMap::new();
    extra.insert(authz::ALLOWED_ROLES_KEY.to_string(), value);
    authz::DiscordPlatformConfig { extra }
}

fn source(chat_type: &str, scope_id: Option<&str>, user_id: &str) -> authz::AuthSource {
    authz::AuthSource {
        chat_type: chat_type.to_string(),
        scope_id: scope_id.map(str::to_string),
        user_id: user_id.to_string(),
    }
}

fn member(role_ids: &[u64]) -> authz::GuildMember {
    authz::GuildMember {
        id: 42,
        guild_id: 222_222,
        role_ids: role_ids.to_vec(),
    }
}

/// State mutation the fake transport applies at fetch time, to prove the
/// post-I/O re-check rather than just the entry-time verdict.
#[derive(Clone, Copy)]
enum OnFetch {
    Nothing,
    SwapClient(u64),
    RevokeRoles,
}

struct FakeAuthority {
    config: RefCell<authz::DiscordPlatformConfig>,
    env: RefCell<BTreeMap<String, String>>,
    dm_guild: Option<i64>,
    client_id: Cell<Option<u64>>,
    result: RefCell<Result<authz::GuildMember, authz::FetchError>>,
    fetch_calls: Cell<usize>,
    last_timeout: Cell<Option<Duration>>,
    on_fetch: Cell<OnFetch>,
}

fn authority(
    roles: authz::GateValue,
    result: Result<authz::GuildMember, authz::FetchError>,
) -> FakeAuthority {
    FakeAuthority {
        config: RefCell::new(config_with(roles)),
        env: RefCell::new(BTreeMap::new()),
        dm_guild: None,
        client_id: Cell::new(Some(7)),
        result: RefCell::new(result),
        fetch_calls: Cell::new(0),
        last_timeout: Cell::new(None),
        on_fetch: Cell::new(OnFetch::Nothing),
    }
}

impl authz::NativeRoleAuthority for FakeAuthority {
    fn current_policy(&self, source: &authz::AuthSource) -> authz::AuthorizationPolicy {
        let config = self.config.borrow();
        let env = self.env.borrow();
        authz::resolve_policy(
            &config,
            &|key| env.get(key).cloned(),
            self.dm_guild,
            source,
        )
    }

    fn client_id(&self) -> Option<u64> {
        self.client_id.get()
    }

    fn fetch_member(
        &self,
        _guild_id: u64,
        _user_id: u64,
        timeout: Duration,
    ) -> Result<authz::GuildMember, authz::FetchError> {
        self.fetch_calls.set(self.fetch_calls.get() + 1);
        self.last_timeout.set(Some(timeout));
        match self.on_fetch.get() {
            OnFetch::Nothing => {}
            OnFetch::SwapClient(id) => self.client_id.set(Some(id)),
            OnFetch::RevokeRoles => {
                self.config.borrow_mut().extra.insert(
                    authz::ALLOWED_ROLES_KEY.to_string(),
                    authz::GateValue::Text("9".into()),
                );
            }
        }
        self.result.borrow().clone()
    }
}

#[test]
fn is_automated_message_counts_bot_and_flagless_webhook() {
    use authz::{Author, Message};
    assert!(authz::is_automated_message(&Message {
        author: Some(Author { bot: true }),
        webhook_id: None,
    }));
    assert!(authz::is_automated_message(&Message {
        author: Some(Author { bot: false }),
        webhook_id: Some(123),
    }));
    // The bug this module fixes: bot-only checks admit a flagless webhook.
    assert!(authz::is_automated_message(&Message {
        author: None,
        webhook_id: Some(123),
    }));
    assert!(!authz::is_automated_message(&Message {
        author: Some(Author { bot: false }),
        webhook_id: None,
    }));
    assert!(!authz::is_automated_message(&Message {
        author: None,
        webhook_id: None,
    }));
}

#[test]
fn allowed_role_authorizes_group_member() {
    let a = authority(authz::GateValue::List(vec!["2".into()]), Ok(member(&[2])));
    assert!(authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
    assert_eq!(a.fetch_calls.get(), 1);
    assert_eq!(a.last_timeout.get(), Some(authz::FETCH_TIMEOUT));
}

#[test]
fn member_without_an_allowed_role_is_denied() {
    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[3])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}

#[test]
fn scoped_env_allowlist_beats_config_extra() {
    let a = authority(authz::GateValue::List(vec!["2".into()]), Ok(member(&[2])));
    a.env
        .borrow_mut()
        .insert(authz::ALLOWED_ROLES_ENV.to_string(), "9".into());
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));

    // A JSON list literal written by `hermes config set` is decoded as ingress does.
    let a = authority(authz::GateValue::List(vec!["2".into()]), Ok(member(&[3])));
    a.env.borrow_mut().insert(
        authz::ALLOWED_ROLES_ENV.to_string(),
        r#"["3", "9"]"#.to_string(),
    );
    assert!(authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}

#[test]
fn missing_policy_or_malformed_ids_fail_closed() {
    let cases = [
        authority(authz::GateValue::Text("".into()), Ok(member(&[2]))),
        authority(authz::GateValue::Text("x".into()), Ok(member(&[2]))),
    ];
    for a in &cases {
        assert!(!authz::reauthorize_native_roles(
            a,
            &source("group", Some("222222"), "42")
        ));
    }

    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", None, "42")
    ));
    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("not-a-guild"), "42")
    ));
    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "not-a-user")
    ));

    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    a.client_id.set(None);
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}

#[test]
fn fetch_errors_and_mismatched_member_fail_closed() {
    for err in [
        authz::FetchError::Http,
        authz::FetchError::Timeout,
        authz::FetchError::Io,
    ] {
        let a = authority(authz::GateValue::Text("2".into()), Err(err));
        assert!(!authz::reauthorize_native_roles(
            &a,
            &source("group", Some("222222"), "42")
        ));
    }

    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    a.result.borrow_mut().as_mut().unwrap().id = 7;
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));

    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    a.result.borrow_mut().as_mut().unwrap().guild_id = 999;
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}

#[test]
fn role_revoked_during_fetch_is_denied() {
    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    a.on_fetch.set(OnFetch::RevokeRoles);
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}

#[test]
fn client_swap_during_fetch_is_denied() {
    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    a.on_fetch.set(OnFetch::SwapClient(99));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}

#[test]
fn dm_role_auth_uses_the_opted_in_guild_not_scope_id() {
    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    a.dm_guild = Some(222_222);
    // scope_id is a DM channel id here; the DM path ignores it.
    assert!(authz::reauthorize_native_roles(
        &a,
        &source("dm", Some("555"), "42")
    ));

    let a = authority(authz::GateValue::Text("2".into()), Ok(member(&[2])));
    assert!(!authz::reauthorize_native_roles(
        &a,
        &source("dm", Some("222222"), "42")
    ));
}

#[test]
fn roles_are_a_set_of_digit_only_values() {
    let a = authority(
        authz::GateValue::Text(r#"["2", "2", "x", "3"]"#.into()),
        Ok(member(&[3])),
    );
    assert!(authz::reauthorize_native_roles(
        &a,
        &source("group", Some("222222"), "42")
    ));
}
