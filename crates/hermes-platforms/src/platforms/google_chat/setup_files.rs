//! Port of `plugins/platforms/google_chat/setup_files.py` (pinned `a6d60ed`, 133 LOC).
//!
//! The in-chat `/setup-files` OAuth flow: status, `start`, `revoke`, and
//! pasted auth code / failed-redirect URL. Upstream receives the adapter, the
//! OAuth helper and `t()` from the gateway; here the caller supplies them as
//! `GoogleChatSetupAdapter` methods. The command dispatch, sender-key
//! normalization, reply shapes, per-user credential eviction and helper
//! failure handling are ported verbatim in behavior.
//!
//! Divergences (no new dependency): this crate has no async runtime, so the
//! coroutine is a plain function; no logger seam is exposed because log lines
//! are not part of the reply contract; the English catalog is embedded in
//! `English` instead of reading `locales/en.yaml` at runtime. A gateway that
//! has an active locale can implement `t` itself and keep these key names.

use std::collections::HashMap;
use std::path::PathBuf;

/// i18n keys used by the flow (`platform.google_chat.setup_files.*`).
pub mod key {
    pub const NOT_CONFIGURED: &str = "platform.google_chat.setup_files.not_configured";
    pub const START_INSTRUCTIONS: &str = "platform.google_chat.setup_files.start_instructions";
    pub const START_FAILED: &str = "platform.google_chat.setup_files.start_failed";
    pub const EXCHANGE_FAILED: &str = "platform.google_chat.setup_files.exchange_failed";
    pub const REVOKE_COMPLETED: &str = "platform.google_chat.setup_files.revoke_completed";
    pub const REVOKED: &str = "platform.google_chat.setup_files.revoked";
    pub const HELPER_ERROR: &str = "platform.google_chat.setup_files.helper_error";
    pub const REVOKE_ERROR: &str = "platform.google_chat.setup_files.revoke_error";
    pub const WHO_SHARED: &str = "platform.google_chat.setup_files.who_shared";
    pub const ACTIVE: &str = "platform.google_chat.setup_files.active";
    pub const NOT_AUTHORIZED_YET: &str = "platform.google_chat.setup_files.not_authorized_yet";
    pub const NO_CLIENT_CREDENTIALS: &str =
        "platform.google_chat.setup_files.no_client_credentials";
    pub const DONE_OUTPUT: &str = "platform.google_chat.setup_files.done_output";
    pub const AUTHORIZED: &str = "platform.google_chat.setup_files.authorized";
    pub const EXCHANGED_NOT_LOADED: &str =
        "platform.google_chat.setup_files.exchanged_not_loaded";
}

/// Upstream's two helper failure signals: `SystemExit` (the helpers' printed
/// failure path) and a raised exception (`Error`, carrying the message).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HelperFailure {
    SystemExit,
    Error(String),
}

/// The adapter + OAuth + i18n seams the flow consumes. All methods are real
/// operations; tests supply their own implementation, production wires the
/// real adapter and helper.
pub trait GoogleChatSetupAdapter<C, A> {
    /// Upstream `adapter._create_message(chat_id, {"text": text, "thread": …})`.
    fn create_message(
        &self,
        chat_id: &str,
        thread_id: Option<&str>,
        text: &str,
    ) -> Result<(), String>;
    /// Upstream `t(key, **vars)`, resolved at reply time.
    fn t(&self, key: &str, vars: &[(&str, &str)]) -> String;
    fn client_secret_present(&self) -> bool;
    fn token_path(&self, sender_key: Option<&str>) -> PathBuf;
    fn load_user_credentials(&self, sender_key: Option<&str>) -> Option<C>;
    fn build_user_chat_service(&self, creds: &C) -> Result<A, String>;
    /// Captured stdout of the helper, or its failure signal.
    fn get_auth_url(&self, sender_key: Option<&str>) -> Result<String, HelperFailure>;
    fn exchange_auth_code(
        &self,
        code: &str,
        sender_key: Option<&str>,
    ) -> Result<String, HelperFailure>;
    fn revoke(&self, sender_key: Option<&str>) -> Result<String, HelperFailure>;
    /// Upstream `_set_user_creds`: `None` creds evict only the given slot;
    /// `None` sender key writes/evicts the legacy shared slot.
    fn set_user_creds(&mut self, sender_key: Option<&str>, creds: Option<C>, api: Option<A>);
}

/// Adapter-side credential state, mirroring the three upstream slots.
#[derive(Debug, Default)]
pub struct UserCredentialSlots<C, A> {
    pub legacy_credentials: Option<C>,
    pub legacy_api: Option<A>,
    pub credentials_by_email: HashMap<String, C>,
    pub api_by_email: HashMap<String, A>,
}

impl<C, A> UserCredentialSlots<C, A> {
    pub fn set_user_creds(&mut self, sender_key: Option<&str>, creds: Option<C>, api: Option<A>) {
        match sender_key {
            None => {
                self.legacy_credentials = creds;
                self.legacy_api = api;
            }
            Some(key) => match creds {
                None => {
                    self.credentials_by_email.remove(key);
                    self.api_by_email.remove(key);
                }
                Some(creds) => {
                    self.credentials_by_email.insert(key.to_string(), creds);
                    if let Some(api) = api {
                        self.api_by_email.insert(key.to_string(), api);
                    }
                }
            },
        }
    }
}

/// The pinned English catalog (`locales/en.yaml`), for callers without a
/// locale service. Placeholders use upstream's `{name}` spelling.
pub struct English;

impl English {
    pub fn translate(key: &str, vars: &[(&str, &str)]) -> String {
        let text = match key {
            key::NOT_CONFIGURED => r#"🔧 Native attachment delivery is **not configured**.
**Step 1 (one-time, on the host):** create OAuth client credentials at https://console.cloud.google.com/apis/credentials → *Create credentials* → *OAuth client ID* → *Desktop app*. Download the JSON. Then on the host run:
```
python -m plugins.platforms.google_chat.oauth --client-secret /path/to/client_secret.json
```
**Step 2:** come back here and send `/setup-files start`."#,
            key::START_INSTRUCTIONS => r#"1. Open this URL in your browser and authorize:
{auth_url}

2. After clicking *Allow*, your browser will fail to load `http://localhost:1/?...&code=...`. That's expected.

3. Copy the entire failed URL from the browser's URL bar and paste it back here as: `/setup-files <PASTE_URL>` (or just the `code=...` value).

Tip: the URL contains your access grant — keep it private."#,
            key::START_FAILED => "❌ Couldn't generate the OAuth URL. Check the gateway logs and verify the client_secret.json is valid.",
            key::EXCHANGE_FAILED => "❌ Token exchange failed. The code may have expired or the URL is malformed. Send `/setup-files start` to get a fresh OAuth URL.",
            key::REVOKE_COMPLETED => "Revoke completed (some steps may have been skipped).",
            key::REVOKED => "Revoked.",
            key::HELPER_ERROR => "❌ Error: {error}",
            key::REVOKE_ERROR => "❌ Error revoking: {error}",
            key::WHO_SHARED => "shared (legacy)",
            key::ACTIVE => "✅ Native attachment delivery is **active** for `{who}`.\nToken: `{token_path}`\nSend `/setup-files revoke` to disable.",
            key::NOT_AUTHORIZED_YET => "🔧 Client credentials are stored but you haven't authorized yet. Send `/setup-files start` to begin.",
            key::NO_CLIENT_CREDENTIALS => "⚠️ No client credentials stored for this profile. Send `/setup-files` (no args) for setup instructions.",
            key::DONE_OUTPUT => "✅ Done.\n```\n{output}\n```",
            key::AUTHORIZED => "✅ Authorized! Native attachment delivery is now active. Try asking me to send you a PDF.",
            key::EXCHANGED_NOT_LOADED => "⚠️ Token exchanged but the gateway couldn't load the new credentials in-memory. Restart the gateway and the token at `{token_path}` will be picked up.\nHelper output:\n```\n{output}\n```",
            _ => key,
        };
        render(text, vars)
    }
}

fn render(template: &str, vars: &[(&str, &str)]) -> String {
    vars.iter().fold(template.to_string(), |out, (name, value)| {
        out.replace(&format!("{{{name}}}"), value)
    })
}

fn send_reply<C, A>(
    adapter: &dyn GoogleChatSetupAdapter<C, A>,
    chat_id: &str,
    thread_id: Option<&str>,
    text: &str,
) {
    // Upstream swallows send failures and only logs them at debug level.
    let _ = adapter.create_message(chat_id, thread_id, text);
}

/// Run the in-chat OAuth setup flow. Returns `true` when the message is consumed.
///
/// `raw_text` is the stripped `/setup-files[ arg]` message; the adapter checks
/// the prefix (and sender authorization) before calling this, as upstream does.
pub fn handle_setup_files_command<C, A>(
    adapter: &mut dyn GoogleChatSetupAdapter<C, A>,
    chat_id: &str,
    thread_id: Option<&str>,
    raw_text: &str,
    sender_email: Option<&str>,
) -> bool {
    // Same normalization as the token-path sanitizer, so cache lookups agree.
    let sender_key = sender_email.and_then(|email| {
        let key = email.trim().to_lowercase();
        (!key.is_empty()).then_some(key)
    });
    let mut parts = raw_text.splitn(2, char::is_whitespace);
    let _command = parts.next();
    let arg = parts.next().unwrap_or("").trim();
    let thread = thread_id.filter(|id| !id.is_empty());
    let key = sender_key.as_deref();

    if arg.is_empty() {
        let token_path = adapter.token_path(key);
        let creds = if token_path.exists() {
            adapter.load_user_credentials(key)
        } else {
            None
        };
        let text = if creds.is_some() {
            let who = sender_key
                .clone()
                .unwrap_or_else(|| adapter.t(key::WHO_SHARED, &[]));
            let path = token_path.to_string_lossy();
            adapter.t(key::ACTIVE, &[("who", &who), ("token_path", path.as_ref())])
        } else if !adapter.client_secret_present() {
            adapter.t(key::NOT_CONFIGURED, &[])
        } else {
            adapter.t(key::NOT_AUTHORIZED_YET, &[])
        };
        send_reply(adapter, chat_id, thread, &text);
        return true;
    }

    if arg == "start" {
        if !adapter.client_secret_present() {
            let text = adapter.t(key::NO_CLIENT_CREDENTIALS, &[]);
            send_reply(adapter, chat_id, thread, &text);
            return true;
        }
        let text = match adapter.get_auth_url(key) {
            Ok(output) => {
                let auth_url = output.trim().lines().last().unwrap_or("").to_string();
                adapter.t(key::START_INSTRUCTIONS, &[("auth_url", &auth_url)])
            }
            Err(HelperFailure::SystemExit) => adapter.t(key::START_FAILED, &[]),
            Err(HelperFailure::Error(err)) => adapter.t(key::HELPER_ERROR, &[("error", &err)]),
        };
        send_reply(adapter, chat_id, thread, &text);
        return true;
    }

    if arg == "revoke" {
        let output = match adapter.revoke(key) {
            Ok(output) => {
                let output = output.trim();
                if output.is_empty() {
                    adapter.t(key::REVOKED, &[])
                } else {
                    output.to_string()
                }
            }
            // Upstream's `_EXITED`: the helper called sys.exit and the step
            // tolerates it; credentials are still evicted.
            Err(HelperFailure::SystemExit) => adapter.t(key::REVOKE_COMPLETED, &[]),
            Err(HelperFailure::Error(err)) => {
                let text = adapter.t(key::REVOKE_ERROR, &[("error", &err)]);
                send_reply(adapter, chat_id, thread, &text);
                return true;
            }
        };
        // Bob revoking must not drop Alice's slot or the legacy fallback.
        adapter.set_user_creds(key, None, None);
        let text = adapter.t(key::DONE_OUTPUT, &[("output", &output)]);
        send_reply(adapter, chat_id, thread, &text);
        return true;
    }

    // Anything else is the auth code or the pasted failed-redirect URL.
    let output = match adapter.exchange_auth_code(arg, key) {
        Ok(output) => output,
        Err(HelperFailure::SystemExit) => {
            let text = adapter.t(key::EXCHANGE_FAILED, &[]);
            send_reply(adapter, chat_id, thread, &text);
            return true;
        }
        Err(HelperFailure::Error(err)) => {
            let text = adapter.t(key::HELPER_ERROR, &[("error", &err)]);
            send_reply(adapter, chat_id, thread, &text);
            return true;
        }
    };
    // Reload so the next file send uses the credentials without a restart.
    let mut loaded = None;
    if let Some(creds) = adapter.load_user_credentials(key) {
        if let Ok(api) = adapter.build_user_chat_service(&creds) {
            loaded = Some((creds, api));
        }
    }
    if let Some((creds, api)) = loaded {
        adapter.set_user_creds(key, Some(creds), Some(api));
        let text = adapter.t(key::AUTHORIZED, &[]);
        send_reply(adapter, chat_id, thread, &text);
        return true;
    }
    let path = adapter.token_path(key).to_string_lossy().into_owned();
    let text = adapter.t(
        key::EXCHANGED_NOT_LOADED,
        &[("token_path", &path), ("output", output.trim())],
    );
    send_reply(adapter, chat_id, thread, &text);
    true
}
