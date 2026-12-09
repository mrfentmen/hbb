//! Port of `plugins/platforms/whatsapp_cloud/setup_wizard.py` (pinned `a6d60ed`).
//!
//! Interactive WhatsApp Cloud API setup: six Meta credentials, an
//! auto-generated webhook verify token, the recipient allowlist, and the exact
//! follow-up instructions for work that cannot happen inside the wizard
//! (tunnel, gateway, Meta's dashboard, recipient list). No webhook probe runs
//! here: the gateway and tunnel start after the wizard exits.
//!
//! Divergence: the host owns stdin/stdout, `.env` writes and token generation.
//! [`run_wizard`] is the real state machine: given the current env, the scripted
//! stdin lines and the caller-generated verify token, it returns the exit code,
//! the env writes to apply and the lines to print. Nothing here invents a token
//! or a successful save.

use std::collections::HashMap;

pub const PHONE_NUMBER_ID: &str = "WHATSAPP_CLOUD_PHONE_NUMBER_ID";
pub const ACCESS_TOKEN: &str = "WHATSAPP_CLOUD_ACCESS_TOKEN";
pub const APP_SECRET: &str = "WHATSAPP_CLOUD_APP_SECRET";
pub const APP_ID: &str = "WHATSAPP_CLOUD_APP_ID";
pub const WABA_ID: &str = "WHATSAPP_CLOUD_WABA_ID";
pub const VERIFY_TOKEN: &str = "WHATSAPP_CLOUD_VERIFY_TOKEN";
pub const ALLOWED_USERS: &str = "WHATSAPP_CLOUD_ALLOWED_USERS";

/// A field check result: `reason` is shown verbatim when `ok` is false.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Validation {
    pub ok: bool,
    pub reason: Option<String>,
}

impl Validation {
    fn valid() -> Self {
        Self {
            ok: true,
            reason: None,
        }
    }

    fn invalid(reason: impl Into<String>) -> Self {
        Self {
            ok: false,
            reason: Some(reason.into()),
        }
    }
}

fn required(label: &str) -> Validation {
    Validation::invalid(format!("{label} is required"))
}

/// Phone Number ID is Meta's 15-17 digit internal ID, not the phone number.
pub fn validate_phone_number_id(value: &str) -> Validation {
    if value.is_empty() {
        return required("Phone Number ID");
    }
    let s = value.trim();
    if s.is_empty() || !s.bytes().all(|byte| byte.is_ascii_digit()) {
        return Validation::invalid("Phone Number ID must be numeric (no '+', spaces, or dashes)");
    }
    if (10..=12).contains(&s.len()) {
        return Validation::invalid(
            "That looks like a phone number — but this field needs the Phone Number ID \
             (Meta's internal ID, 15-17 digits, e.g. '7794189252778687'). Look just BELOW \
             the 'From' dropdown in API Setup → it's labelled 'Phone number ID'.",
        );
    }
    if s.len() < 13 {
        return Validation::invalid("Phone Number ID looks too short (expected 13-18 digits)");
    }
    if s.len() > 20 {
        return Validation::invalid("Phone Number ID looks too long (expected 13-18 digits)");
    }
    Validation::valid()
}

fn numeric_id(value: &str, label: &str, lo: usize, hi: usize, expected: &str) -> Validation {
    if value.is_empty() {
        return required(label);
    }
    let s = value.trim();
    if s.is_empty() || !s.bytes().all(|byte| byte.is_ascii_digit()) {
        return Validation::invalid(format!("{label} must be numeric"));
    }
    if s.len() < lo || s.len() > hi {
        return Validation::invalid(format!("{label} looks wrong (expected {expected})"));
    }
    Validation::valid()
}

pub fn validate_waba_id(value: &str) -> Validation {
    numeric_id(value, "WABA ID", 10, 25, "10-25 digits")
}

pub fn validate_app_id(value: &str) -> Validation {
    numeric_id(value, "App ID", 13, 20, "15-16 digits")
}

fn is_hex(s: &str) -> bool {
    s.bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

pub fn validate_app_secret(value: &str) -> Validation {
    if value.is_empty() {
        return required("App Secret");
    }
    let s = value.trim().to_ascii_lowercase();
    if s.is_empty() || !is_hex(&s) {
        return Validation::invalid(
            "App Secret should be a hex string (only digits 0-9 and letters a-f). Make sure \
             you copied the 'App secret' from Settings → Basic, not some other token.",
        );
    }
    if s.len() != 32 {
        return Validation::invalid(format!(
            "App Secret should be exactly 32 hex characters (got {})",
            s.len()
        ));
    }
    Validation::valid()
}

/// Foreign-token prefixes are the common paste mistakes; the fallback explains
/// where a real Meta token comes from.
pub fn not_meta_token_reason(s: &str) -> String {
    for (prefixes, reason) in [
        (
            &["sk-"][..],
            "That's an OpenAI key (starts with 'sk-'), not a Meta WhatsApp access token. \
             Meta tokens start with 'EAA'.",
        ),
        (
            &["xoxb-", "xoxp-"][..],
            "That's a Slack token, not a Meta WhatsApp access token. Meta tokens start with 'EAA'.",
        ),
        (
            &["ghp_", "gho_"][..],
            "That's a GitHub token, not a Meta WhatsApp access token. Meta tokens start with 'EAA'.",
        ),
    ] {
        if prefixes.iter().any(|prefix| s.starts_with(prefix)) {
            return reason.to_string();
        }
    }
    "Meta WhatsApp access tokens start with 'EAA'. Check that you're copying from the right \
     place (API Setup → 'Generate access token', or Business Settings → System Users → \
     'Generate token' for a permanent one)."
        .to_string()
}

pub fn validate_access_token(value: &str) -> Validation {
    if value.is_empty() {
        return required("Access token");
    }
    let s = value.trim();
    if !s.starts_with("EAA") {
        return Validation::invalid(not_meta_token_reason(s));
    }
    if s.len() < 100 {
        return Validation::invalid(format!(
            "Access token looks too short ({} chars, expected 100+)",
            s.len()
        ));
    }
    Validation::valid()
}

/// Strip spaces, dashes and '+' from every allowlist entry; empty entries go.
pub fn normalize_allowlist(value: &str) -> String {
    value
        .split(',')
        .filter(|part| !part.trim().is_empty())
        .map(|part| {
            part.chars()
                .filter(|c| !c.is_whitespace() && *c != '-' && *c != '+')
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join(",")
}

/// What one wizard run produced: exit code, env writes to apply, lines to print.
pub struct WizardResult {
    pub rc: i32,
    pub env_writes: Vec<(String, String)>,
    pub output: Vec<String>,
}

struct CredentialStep {
    title: &'static str,
    env_var: &'static str,
    label: &'static str,
    validator: fn(&str) -> Validation,
    secret: bool,
    preview: usize,
    saved: &'static str,
    kept: &'static str,
    missing: &'static [&'static str],
    required: bool,
    help: &'static str,
}

const CREDENTIAL_STEPS: &[CredentialStep] = &[
    CredentialStep {
        title: "STEP 1 — Phone Number ID",
        env_var: PHONE_NUMBER_ID,
        label: "Phone Number ID",
        validator: validate_phone_number_id,
        secret: false,
        preview: 0,
        saved: "  ✓ Saved: {v}",
        kept: "  ✓ Keeping existing: {v}",
        missing: &["\n✗ Phone Number ID is required. Aborting."],
        required: true,
        help: "Found in: App Dashboard → WhatsApp → API Setup, in the\n'Send and receive messages' section.\nLook BELOW the 'From' dropdown — there's a 'Phone number ID'\nline with the value (15-17 digits, e.g. '7794189252778687').\nIt is NOT the phone number itself (+1 555-...). That's the\nsingle most common setup mistake.",
    },
    CredentialStep {
        title: "STEP 2 — Access Token",
        env_var: ACCESS_TOKEN,
        label: "Access Token",
        validator: validate_access_token,
        secret: true,
        preview: 15,
        saved: "  ✓ Saved (token hidden)",
        kept: "  ✓ Keeping existing token",
        missing: &["\n✗ Access Token is required. Aborting."],
        required: true,
        help: "Two options for getting one:\n\n  (a) TEMP — App Dashboard → WhatsApp → API Setup →\n      'Generate access token' button. Lasts 24 hours.\n      Fine for testing today; you'll have to regenerate\n      tomorrow.\n\n  (b) PERMANENT (production) — System User token. One-time\n      setup, never expires:\n      • business.facebook.com → Settings → System users →\n        Add → Admin role\n      • Assign Assets → your app (Manage app), your\n        WhatsApp account (Manage WABAs)\n      • Generate token → expiration: Never → permissions:\n        business_management, whatsapp_business_messaging,\n        whatsapp_business_management\n\nTokens start with 'EAA'.",
    },
    CredentialStep {
        title: "STEP 3 — App Secret (required for webhook signature verification)",
        env_var: APP_SECRET,
        label: "App Secret",
        validator: validate_app_secret,
        secret: true,
        preview: 8,
        saved: "  ✓ Saved (secret hidden)",
        kept: "  ✓ Keeping existing App Secret",
        missing: &[
            "\n⚠ Skipping App Secret — inbound webhooks will be refused",
            "   until you set WHATSAPP_CLOUD_APP_SECRET manually.",
        ],
        required: false,
        help: "Found in: App Dashboard → Settings → Basic →\n'App secret' field (click 'Show', enter your Facebook password).\n\nIf 'Show' doesn't appear, you may need Admin role on the app.\nIt's a 32-character lowercase hex string.\n\nWithout the App Secret, inbound webhook POSTs are refused\nwith HTTP 503 (we can't verify they actually came from Meta).",
    },
];

struct OptionalIdStep {
    label: &'static str,
    env_var: &'static str,
    validator: fn(&str) -> Validation,
    help: &'static str,
}

const OPTIONAL_ID_STEPS: &[OptionalIdStep] = &[
    OptionalIdStep {
        label: "App ID (optional, press Enter to skip)",
        env_var: APP_ID,
        validator: validate_app_id as fn(&str) -> Validation,
        help: "Found in: App Dashboard → Settings → Basic → 'App ID' at the\ntop of the page. Numeric, ~15-16 digits.\nNot required for messaging — useful only for analytics later.",
    },
    OptionalIdStep {
        label: "WABA ID (optional, press Enter to skip)",
        env_var: WABA_ID,
        validator: validate_waba_id as fn(&str) -> Validation,
        help: "WhatsApp Business Account ID. Found in: App Dashboard →\nWhatsApp → API Setup, near the top — 'WhatsApp Business\nAccount ID'. Numeric, ~15+ digits.\nWhen set, inbound webhooks must match this business account.",
    },
];

struct Reader {
    answers: Vec<String>,
    at: usize,
}

impl Reader {
    fn next(&mut self) -> Option<String> {
        let answer = self.answers.get(self.at)?.clone();
        self.at += 1;
        Some(answer)
    }
}

fn header(out: &mut Vec<String>, title: &str) {
    let rule = "─".repeat(50);
    out.push(rule.clone());
    out.push(title.to_string());
    out.push(rule);
}

fn prompt(
    reader: &mut Reader,
    out: &mut Vec<String>,
    message: &str,
    default: Option<&str>,
    secret: bool,
) -> Option<String> {
    let suffix = default
        .filter(|value| !value.is_empty())
        .map(|value| format!(" [{value}]"))
        .unwrap_or_default();
    let hidden = if secret { " (input hidden)" } else { "" };
    out.push(format!("{message}{suffix}{hidden}: "));
    reader.next().map(|answer| answer.trim().to_string())
}

fn confirm_continue(reader: &mut Reader, out: &mut Vec<String>) -> bool {
    prompt(
        reader,
        out,
        "Press Enter to continue, or Ctrl+C to abort...",
        None,
        false,
    )
    .is_some()
}

fn prompt_validated(
    reader: &mut Reader,
    out: &mut Vec<String>,
    message: &str,
    validator: fn(&str) -> Validation,
    current: Option<&str>,
    help: Option<&str>,
    secret: bool,
) -> Option<String> {
    if let Some(help) = help {
        for line in help.lines() {
            out.push(format!("  {line}"));
        }
    }
    let mut attempts = 0;
    loop {
        attempts += 1;
        let value = prompt(reader, out, &format!("  → {message}"), current, secret)?;
        if value.is_empty() {
            return None;
        }
        let checked = validator(&value);
        if checked.ok {
            return Some(value.trim().to_string());
        }
        out.push(format!("    ✗ {}", checked.reason.unwrap_or_default()));
        if attempts >= 3 {
            let again = prompt(
                reader,
                out,
                "    Try again, or press Enter to skip:",
                None,
                false,
            )?;
            if again.is_empty() {
                return None;
            }
            attempts = 0;
        }
    }
}

fn persist(
    env_var: &str,
    value: Option<String>,
    current: Option<String>,
    saved: &str,
    kept: &str,
    result: &mut WizardResult,
) -> Option<String> {
    if let Some(value) = value.filter(|value| !value.is_empty()) {
        result.env_writes.push((env_var.to_string(), value.clone()));
        result.output.push(saved.replace("{v}", &value));
        return Some(value);
    }
    if let Some(current) = &current {
        result.output.push(kept.replace("{v}", current));
    }
    current
}

fn preview(current: &str, chars: usize) -> String {
    if chars == 0 {
        current.to_string()
    } else {
        format!("{}...", current.chars().take(chars).collect::<String>())
    }
}

/// Run the wizard state machine. `answers` are the lines stdin would yield;
/// `generated_token` is the token the host generated for step 5.
pub fn run_wizard(
    env: &HashMap<String, String>,
    answers: Vec<String>,
    generated_token: &str,
) -> WizardResult {
    let mut result = WizardResult {
        rc: 0,
        env_writes: Vec::new(),
        output: Vec::new(),
    };
    let mut reader = Reader { answers, at: 0 };

    for line in [
        "",
        "☤ WhatsApp Business Cloud API Setup",
        "==================================================",
        "",
        "This wizard configures Hermes to talk to WhatsApp via Meta's",
        "official Cloud API. It's the production-grade path:",
        "",
        "  • No QR codes, no Node.js bridge subprocess",
        "  • Stable connection — no account-ban risk",
        "  • Business account required (not personal WhatsApp)",
        "  • Public webhook URL required (Cloudflare Tunnel, ngrok,",
        "    or your own reverse proxy with TLS)",
        "",
        "If you don't have a Meta app set up yet, follow these steps",
        "FIRST, then come back and re-run this wizard:",
        "",
        "  1. https://developers.facebook.com/apps → Create App",
        "     → 'Connect with customers through WhatsApp'",
        "  2. App Dashboard → WhatsApp → API Setup",
        "  3. Click 'Generate access token' (temp 24h token is fine to",
        "     start; switch to a System User permanent token later)",
        "",
    ] {
        result.output.push(line.to_string());
    }
    if !confirm_continue(&mut reader, &mut result.output) {
        result.output.push("\nSetup cancelled.".to_string());
        result.rc = 1;
        return result;
    }
    result.output.push(String::new());

    for step in CREDENTIAL_STEPS {
        header(&mut result.output, step.title);
        let current = env.get(step.env_var).cloned();
        let shown = current.as_deref().map(|value| preview(value, step.preview));
        let value = prompt_validated(
            &mut reader,
            &mut result.output,
            step.label,
            step.validator,
            shown.as_deref(),
            Some(step.help),
            step.secret,
        );
        if persist(
            step.env_var,
            value,
            current,
            step.saved,
            step.kept,
            &mut result,
        )
        .is_none()
        {
            for line in step.missing {
                result.output.push((*line).to_string());
            }
            if step.required {
                result.rc = 1;
                return result;
            }
        }
        result.output.push(String::new());
    }

    header(
        &mut result.output,
        "STEP 4 — App ID & WABA ID (optional; WABA ID binds inbound webhooks)",
    );
    let mut effective_waba = None;
    for step in OPTIONAL_ID_STEPS {
        let current = env.get(step.env_var).cloned();
        let value = prompt_validated(
            &mut reader,
            &mut result.output,
            step.label,
            step.validator,
            current.as_deref(),
            Some(step.help),
            false,
        );
        let effective = persist(
            step.env_var,
            value,
            current,
            "  ✓ Saved: {v}",
            "  ✓ Keeping existing: {v}",
            &mut result,
        );
        if step.env_var == WABA_ID {
            effective_waba = effective;
        }
    }
    result.output.push(String::new());

    header(&mut result.output, "STEP 5 — Verify Token (auto-generated)");
    let existing_token = env.get(VERIFY_TOKEN).cloned();
    let regenerate = if let Some(token) = &existing_token {
        result.output.push(format!(
            "  An existing verify token is already set ({}...).",
            token.chars().take(8).collect::<String>()
        ));
        match prompt(
            &mut reader,
            &mut result.output,
            "  Generate a new one? [y/N]:",
            None,
            false,
        ) {
            Some(answer) => matches!(answer.to_ascii_lowercase().as_str(), "y" | "yes"),
            None => false,
        }
    } else {
        true
    };
    let verify_token = if regenerate {
        result
            .env_writes
            .push((VERIFY_TOKEN.to_string(), generated_token.to_string()));
        let label = if existing_token.is_some() {
            "New verify token"
        } else {
            "Generated"
        };
        result
            .output
            .push(format!("  ✓ {label}: {generated_token}"));
        generated_token.to_string()
    } else {
        result
            .output
            .push("  ✓ Keeping existing verify token".to_string());
        existing_token.unwrap_or_default()
    };
    for line in [
        "",
        "  → COPY THIS TOKEN NOW. You'll paste it into Meta's webhook",
        "    configuration dialog (next step).",
        "",
    ] {
        result.output.push(line.to_string());
    }

    header(&mut result.output, "STEP 6 — Recipient Allowlist");
    for line in [
        "",
        "  Who is allowed to message the bot? (Comma-separated phone",
        "  numbers with country code, no '+' / spaces / dashes. Use '*'",
        "  to allow anyone — only safe if you've also configured Meta's",
        "  recipient whitelist for app-development mode.)",
        "",
    ] {
        result.output.push(line.to_string());
    }
    let allow_default = env.get(ALLOWED_USERS).cloned();
    let allowed = prompt(
        &mut reader,
        &mut result.output,
        "  → Allowed users",
        allow_default.as_deref(),
        false,
    )
    .filter(|answer| !answer.is_empty())
    .or_else(|| allow_default.clone())
    .unwrap_or_default();
    if !allowed.is_empty() {
        let normalized = normalize_allowlist(&allowed);
        let entry = (ALLOWED_USERS.to_string(), normalized.clone());
        result.env_writes.push(entry);
        result.output.push(format!("  ✓ Saved: {normalized}"));
    } else {
        result
            .output
            .push("  ⚠ No allowlist — every inbound message will be denied.".to_string());
        result.output.push(
            "    Re-run this wizard or set WHATSAPP_CLOUD_ALLOWED_USERS manually.".to_string(),
        );
    }
    result.output.push(String::new());

    header(&mut result.output, "SETUP COMPLETE — Next steps");
    for line in [
        "",
        "  Hermes needs a public HTTPS URL to receive WhatsApp messages.",
        "  The recommended path is Cloudflare Tunnel (free, no port",
        "  forwarding, no DNS setup).",
        "",
        "    1. Install cloudflared (one-time, if you don't have it):",
        "         Windows:  winget install Cloudflare.cloudflared",
        "         macOS:    brew install cloudflared",
        "         Linux:    https://github.com/cloudflare/cloudflared/releases",
        "",
        "       Alternatives: ngrok, or your own domain + reverse proxy",
        "       with TLS.",
        "",
        "    2. Start the tunnel in a separate terminal:",
        "         cloudflared tunnel --url http://localhost:8090",
        "       Note the printed https://<random>.trycloudflare.com URL.",
        "",
        "    3. Start the Hermes gateway in another terminal:",
        "         hermes gateway",
        "",
        "    4. Verify your local config is reachable. From a third",
        "       terminal, with the tunnel URL substituted:",
        "",
        "         curl 'https://YOUR-TUNNEL.trycloudflare.com/whatsapp/webhook?\\",
    ] {
        result.output.push(line.to_string());
    }
    result.output.push(format!(
        "               hub.mode=subscribe&hub.verify_token={verify_token}&\\"
    ));
    for line in [
        "               hub.challenge=hello'",
        "",
        "       Expected: HTTP 200 with body 'hello'.",
        "       Also try: curl https://YOUR-TUNNEL.trycloudflare.com/health",
        "       (should return JSON with verify_token_configured: true).",
        "",
        "    5. Configure Meta to point at your tunnel:",
        "         App Dashboard → WhatsApp → Configuration → Edit webhook",
        "         Callback URL: <tunnel-url>/whatsapp/webhook",
    ] {
        result.output.push(line.to_string());
    }
    result
        .output
        .push(format!("         Verify Token: {verify_token}"));
    for line in [
        "         → Click 'Verify and save'",
        "         → Then 'Manage' webhook fields → subscribe to 'messages'",
        "",
        "    6. Add your phone to Meta's recipient list:",
        "         App Dashboard → WhatsApp → API Setup → 'To' →",
        "         'Manage phone number list'",
        "",
        "    7. DM the bot's test number from your phone.",
        "",
    ] {
        result.output.push(line.to_string());
    }

    header(
        &mut result.output,
        "Optional: polish your bot's WhatsApp profile",
    );
    for line in [
        "",
        "  WhatsApp shows a display name and profile picture for your bot",
        "  in every chat header and contact list. These are set in Meta's",
        "  Business Manager, not via this wizard — but here's where to do",
        "  it once you're up and running:",
        "",
        "    • Display name + profile picture:",
    ] {
        result.output.push(line.to_string());
    }
    let profile_url = match &effective_waba {
        Some(waba) => {
            format!("        https://business.facebook.com/wa/manage/phone-numbers/?waba_id={waba}")
        }
        None => {
            result
                .output
                .push("        (select your WhatsApp Business Account on that page)".to_string());
            "        https://business.facebook.com/wa/manage/phone-numbers/".to_string()
        }
    };
    result.output.push(profile_url);
    for line in [
        "        Display-name changes go through a ~24-48h Meta review.",
        "",
        "    • About, description, website, hours, business category:",
        "        Same page → click your phone number → 'Edit profile'.",
        "",
        "    • Verified badge (the green check):",
        "        Requires Meta's business verification process —",
        "        Business Manager → Security Center → Start Verification.",
        "",
        "  Docs: https://hermes-agent.nousresearch.com/docs/user-guide/",
        "        messaging/whatsapp-cloud",
        "",
    ] {
        result.output.push(line.to_string());
    }
    result
}
