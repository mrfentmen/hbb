//! Opt-out / legal request rendering, ported from
//! `optional-skills/security/unbroker/scripts/legal.py` @ a6d60ed (63 LOC).
//!
//! Templates use `{field}` placeholders; missing fields stay literal (never
//! crash, never inject blanks that look like real data). Field values come
//! from the least-disclosure selection (`dossier.select_disclosure`
//! upstream); this module only renders.
//!
//! MAPPING (dynamic Python dicts become typed structs):
//! - `broker: dict` collapses to `broker_name: Option<&str>`; upstream reads
//!   only `broker.get("name", "the data broker")`.
//! - `fields: dict` becomes [`RequestFields`]: `listing_urls` and
//!   `my_identifiers` are `Vec<String>` (an upstream scalar value is a
//!   one-element vec; absent is empty). Any other `{field}` goes in `extra`.
//! - `None` counts as missing, so defaults apply. Upstream would render a
//!   present-`None` value as the literal string `"None"`; emitting that into
//!   a legal request is never wanted, so this is a deliberate divergence.
//! - Substitution covers plain `{name}` plus `{{` / `}}` escapes. Format
//!   specs (`{x!r}`, `{x:>10}`) stay literal; no template uses them.
//! - Bodies are embedded copies of `templates/emails/*.txt` at the pin, so
//!   rendering is hermetic. [`render_file`] reads from a directory instead
//!   for operators with custom templates; it rejects absolute paths and
//!   `..` (upstream `render` has no guard; names come from a fixed table).

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::Path;

/// Fallback when the broker record has no name.
pub const DEFAULT_BROKER_NAME: &str = "the data broker";
/// Placeholder when the subject name is withheld.
pub const DEFAULT_FULL_NAME: &str = "[your name]";
/// Placeholder when the contact email is withheld.
pub const DEFAULT_CONTACT_EMAIL: &str = "[your email]";

/// Canonical template names, mirroring the table in `render_request`.
pub const GENERIC_OPTOUT_TEMPLATE: &str = "emails/generic-optout.txt";
/// CCPA/CPRA deletion + opt-out request.
pub const CCPA_DELETION_TEMPLATE: &str = "emails/ccpa-deletion.txt";
/// CCPA/CPRA request filed by an authorized agent.
pub const CCPA_AGENT_TEMPLATE: &str = "emails/ccpa-authorized-agent.txt";
/// Indirect-exposure deletion (subject's own identifiers in another listing).
pub const CCPA_INDIRECT_TEMPLATE: &str = "emails/ccpa-indirect-deletion.txt";
/// GDPR Article 17 erasure request.
pub const GDPR_ERASURE_TEMPLATE: &str = "emails/gdpr-erasure.txt";

const GENERIC_OPT_OUT_TEXT: &str = r#"Subject: Opt-out and data removal request

To the {broker_name} privacy team,

I am writing to request the removal of my personal information from {broker_name} and any sites you
operate or supply. My information currently appears at:
{listing_urls}

Please suppress and delete the record(s) associated with my name, {full_name}, and do not sell or
share my personal information.

Please confirm completion to this email address: {contact_email}

Thank you,
{full_name}
"#;

const CCPA_DELETION_TEXT: &str = r#"Subject: CCPA/CPRA request to delete and opt out (do not sell or share)

To the {broker_name} privacy team,

Under the California Consumer Privacy Act as amended by the CPRA (Cal. Civ. Code 1798.105 and
1798.120), I request that you:

  1. DELETE all personal information you hold about me, and
  2. OPT me OUT of the sale and sharing of my personal information.

My information appears at:
{listing_urls}

Identifying details for this request:
  Name:  {full_name}
  Email: {contact_email}

Please do not request more sensitive information than necessary to process this request. Confirm
completion in writing to the email above within the statutory timeframe.

Sincerely,
{full_name}
"#;

const CCPA_AGENT_TEXT: &str = r#"Subject: CCPA/CPRA request submitted by authorized agent (delete and opt out)

To the {broker_name} privacy team,

I am an authorized agent acting on behalf of the consumer named below, under Cal. Civ. Code
1798.135 and the CCPA/CPRA. Written authorization is on file and available on request.

On the consumer's behalf I request that you:

  1. DELETE all personal information you hold about them, and
  2. OPT them OUT of the sale and sharing of their personal information.

Their information appears at:
{listing_urls}

Consumer:
  Name:  {full_name}
  Email for confirmation: {contact_email}

Please confirm completion in writing to the email above. Do not request more sensitive information
than necessary to verify and process this request.

Sincerely,
Authorized agent for {full_name}
"#;

const CCPA_INDIRECT_TEXT: &str = r#"Subject: Request to delete my personal information from third-party listings (CCPA/CPRA where applicable)

To the {broker_name} privacy team,

I am not the primary subject of the listings below, but each one currently exposes MY personal
information as a secondary data point (my email address and/or my name shown as a relative or
associated person). I am writing only about my own personal information, not about the individuals
who are the primary subjects of these records, and I am not requesting any change to their data.

Please delete and suppress the following personal information about me wherever it appears in your
database and on Spokeo-operated sites, including Thatsthem.com:
{my_identifiers}

These items currently appear at:
{listing_urls}

To the extent the California Consumer Privacy Act as amended by the CPRA (Cal. Civ. Code 1798.105)
applies to my personal information, please treat this as a request to delete it and to opt me out of
its sale or sharing (1798.120). Where CCPA does not apply by residency, I ask that you honor this as a
standard removal of my personal information consistent with the policy you apply to such requests.

Please do not request more information than is necessary to locate and remove these items, and please
do not add any new identifiers to my data in the course of processing this request. Confirm completion
in writing to the email below.

Name: {full_name}
Contact email: {contact_email}

Sincerely,
{full_name}
"#;

const GDPR_ERASURE_TEXT: &str = r#"Subject: Request for erasure under GDPR Article 17

To the {broker_name} data protection officer,

Under Article 17 of the EU General Data Protection Regulation (and/or the UK GDPR), I request the
erasure of all personal data you hold about me, and under Article 21 I object to its processing.

My personal data appears at:
{listing_urls}

Identifying details:
  Name:  {full_name}
  Email: {contact_email}

Please confirm erasure in writing to the email above within one month, as required by Article 12(3).
Do not request more personal data than necessary to action this request.

Sincerely,
{full_name}
"#;

/// Which legal request to render; unknown kinds fall back to `Generic`,
/// mirroring the upstream `.get(kind, "emails/generic-optout.txt")`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestKind {
    Generic,
    Ccpa,
    CcpaAgent,
    CcpaIndirect,
    Gdpr,
}

impl RequestKind {
    /// Parse a kind string; anything unknown is [`RequestKind::Generic`].
    pub fn parse(kind: &str) -> Self {
        match kind {
            "ccpa" => Self::Ccpa,
            "ccpa_agent" => Self::CcpaAgent,
            "ccpa_indirect" => Self::CcpaIndirect,
            "gdpr" => Self::Gdpr,
            _ => Self::Generic,
        }
    }

    /// Canonical template file for this kind.
    pub const fn template_name(self) -> &'static str {
        match self {
            Self::Generic => GENERIC_OPTOUT_TEMPLATE,
            Self::Ccpa => CCPA_DELETION_TEMPLATE,
            Self::CcpaAgent => CCPA_AGENT_TEMPLATE,
            Self::CcpaIndirect => CCPA_INDIRECT_TEMPLATE,
            Self::Gdpr => GDPR_ERASURE_TEMPLATE,
        }
    }
}

/// Typed form of upstream's `fields: dict`. `extra` carries any other
/// `{field}` the template may reference; unknown keys stay literal when
/// absent here too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RequestFields {
    pub full_name: Option<String>,
    pub contact_email: Option<String>,
    pub listing_urls: Vec<String>,
    pub my_identifiers: Vec<String>,
    pub extra: BTreeMap<String, String>,
}

/// Substitute `{field}` placeholders; unknown fields stay literal.
/// `{{` and `}}` render as single braces.
pub fn render_text(template: &str, fields: &BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(template.len());
    let mut chars = template.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                if chars.clone().next() == Some('{') {
                    chars.next();
                    out.push('{');
                } else {
                    let mut key = String::new();
                    let mut closed = false;
                    for c in chars.by_ref() {
                        if c == '}' {
                            closed = true;
                            break;
                        }
                        key.push(c);
                    }
                    if !closed {
                        out.push('{');
                        out.push_str(&key);
                    } else if key.is_empty() || key.contains(['!', ':', '{', '}']) {
                        out.push('{');
                        out.push_str(&key);
                        out.push('}');
                    } else if let Some(value) = fields.get(&key) {
                        out.push_str(value);
                    } else {
                        out.push('{');
                        out.push_str(&key);
                        out.push('}');
                    }
                }
            }
            '}' => {
                // `}}` is an escape collapsing to one brace; a lone `}`
                // renders as-is (upstream would raise, but templates never
                // contain one).
                if chars.clone().next() == Some('}') {
                    chars.next();
                }
                out.push('}');
            }
            _ => out.push(ch),
        }
    }
    out
}

/// Upstream `_join_listings`: one URL per line; empty renders as `""`.
pub fn join_listings(urls: &[String]) -> String {
    urls.join("\n")
}

/// Upstream `_join_identifiers`: the subject's OWN identifiers as a bullet
/// list; empty values are dropped, empty renders as `""`.
pub fn join_identifiers(identifiers: &[String]) -> String {
    identifiers
        .iter()
        .filter(|s| !s.is_empty())
        .map(|s| format!("  - {s}"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Embedded copy of a template body; `None` for unknown names (upstream
/// `render` would raise `FileNotFoundError` there).
pub fn template_text(name: &str) -> Option<&'static str> {
    match name {
        GENERIC_OPTOUT_TEMPLATE => Some(GENERIC_OPT_OUT_TEXT),
        CCPA_DELETION_TEMPLATE => Some(CCPA_DELETION_TEXT),
        CCPA_AGENT_TEMPLATE => Some(CCPA_AGENT_TEXT),
        CCPA_INDIRECT_TEMPLATE => Some(CCPA_INDIRECT_TEXT),
        GDPR_ERASURE_TEMPLATE => Some(GDPR_ERASURE_TEXT),
        _ => None,
    }
}

/// Render an embedded template; `None` for unknown names.
pub fn render_template(
    template_name: &str,
    fields: &BTreeMap<String, String>,
) -> Option<String> {
    template_text(template_name).map(|text| render_text(text, fields))
}

/// Upstream `render`: read a template file from a templates directory, then
/// safe-substitute. Rejects absolute paths and `..`; template names come
/// from the fixed table in practice.
pub fn render_file(
    templates_dir: &Path,
    template_name: &str,
    fields: &BTreeMap<String, String>,
) -> io::Result<String> {
    if template_name.contains("..") || Path::new(template_name).is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "template name must be relative without parent segments",
        ));
    }
    let text = fs::read_to_string(templates_dir.join(template_name))?;
    Ok(render_text(&text, fields))
}

fn base_context(
    broker_name: Option<&str>,
    fields: &RequestFields,
) -> BTreeMap<String, String> {
    let mut ctx = fields.extra.clone();
    // `setdefault` order: the typed field wins over `extra`, else the
    // placeholder default applies.
    if let Some(name) = &fields.full_name {
        ctx.insert("full_name".to_string(), name.clone());
    }
    ctx.entry("full_name".to_string()).or_insert_with(|| DEFAULT_FULL_NAME.to_string());
    if let Some(email) = &fields.contact_email {
        ctx.insert("contact_email".to_string(), email.clone());
    }
    ctx.entry("contact_email".to_string()).or_insert_with(|| DEFAULT_CONTACT_EMAIL.to_string());
    ctx.entry("broker_name".to_string())
        .or_insert_with(|| broker_name.unwrap_or(DEFAULT_BROKER_NAME).to_string());
    ctx
}

/// Upstream `render_optout_email`: generic opt-out with listing URLs.
pub fn render_optout_email(
    broker_name: Option<&str>,
    fields: &RequestFields,
) -> String {
    let mut ctx = base_context(broker_name, fields);
    // Upstream overwrites unconditionally.
    ctx.insert("listing_urls".to_string(), join_listings(&fields.listing_urls));
    render_text(GENERIC_OPT_OUT_TEXT, &ctx)
}

/// Upstream `render_request`: `generic | ccpa | ccpa_agent | ccpa_indirect |
/// gdpr`; unknown kinds render the generic template.
pub fn render_request(
    kind: &str,
    broker_name: Option<&str>,
    fields: &RequestFields,
) -> String {
    let request = RequestKind::parse(kind);
    let mut ctx = base_context(broker_name, fields);
    ctx.insert("listing_urls".to_string(), join_listings(&fields.listing_urls));
    ctx.insert(
        "my_identifiers".to_string(),
        join_identifiers(&fields.my_identifiers),
    );
    render_text(
        template_text(request.template_name()).expect("known kind has a template"),
        &ctx,
    )
}
