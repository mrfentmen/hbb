//! Validation for the `platform_toolsets` config section.
//!
//! PARITY: `hermes_cli/toolset_validation.py` @ a6d60ed (whole module, lines
//! 1-181). The validity predicates cross the seam as injected closures
//! because the Rust registry surfaces (`tools.toolsets`, plugin discovery,
//! `gateway.platform_registry`) are separate ledger rows; the real runtime
//! fills them in, tests pass fixed predicates exactly like upstream's
//! `is_valid_toolset` argument.
//!
//! Motivated by #38798: a config migration silently rewrote the valid toolset
//! name `hermes-cli` to the non-existent `hermes`. `resolve_toolset('hermes')`
//! returns an empty list, so every tool silently disappeared with no error,
//! warning, or log entry. Surfacing invalid toolset names (and the zero-tools
//! end state) loudly turns that silent failure into an actionable one.

use serde_json::Value;

/// PARITY: `_NO_TOOLS` (upstream line 9).
const NO_TOOLS: &str =
    "the agent will have no tools on this platform. Run `hermes tools` to reconfigure.";

/// The toolset a platform launches with.
///
/// PARITY: `_platform_default_toolset` over `hermes_cli/platforms.py`
/// `PLATFORMS` @ a6d60ed (aliases folded: `whatsapp_cloud` ->
/// `hermes-whatsapp`); a platform Hermes does not know synthesizes
/// `hermes-<platform>`.
pub fn platform_default_toolset(platform: &str) -> String {
    let default = match platform {
        "cli" => "hermes-cli",
        "telegram" => "hermes-telegram",
        "discord" => "hermes-discord",
        "slack" => "hermes-slack",
        "whatsapp" => "hermes-whatsapp",
        "whatsapp_cloud" => "hermes-whatsapp",
        "signal" => "hermes-signal",
        "bluebubbles" => "hermes-bluebubbles",
        "email" => "hermes-email",
        "mattermost" => "hermes-mattermost",
        "matrix" => "hermes-matrix",
        "webhook" => "hermes-webhook",
        "api_server" => "hermes-api-server",
        "cron" => "hermes-cron",
        _ => return format!("hermes-{platform}"),
    };
    default.to_string()
}

/// The toolset list a saved `platform_toolsets.<platform>` value encodes.
///
/// PARITY: `parse_platform_toolsets_value` (upstream lines 12-31). Older
/// `hermes config set` builds stored a bare `[...]` argument as a plain
/// string, so an explicit selection like `'["browser", "terminal"]'` parses
/// as str, not list (#115866). A list passes through unchanged; a string
/// whose trimmed form starts with `[` is parsed as a Python list literal and
/// each element stringified; any other shape is `None`.
///
/// Seam: the literal parser handles str, int, float, True/False/None
/// elements. Nested lists/dicts, which `ast.literal_eval` would parse and
/// then `str()` into a toolset name, are rejected as `None`.
pub fn parse_platform_toolsets_value(value: &Value) -> Option<Vec<Value>> {
    match value {
        Value::Array(items) => Some(items.clone()),
        Value::String(raw) => {
            let trimmed = raw.trim();
            if !trimmed.starts_with('[') {
                return None;
            }
            parse_python_list(trimmed)
        }
        _ => None,
    }
}

/// Validate a `platform_toolsets` mapping with upstream's default platform
/// scope (`hermes_cli/toolset_scope.py`) and no plugin registries.
///
/// PARITY: `validate_platform_toolsets` (upstream lines 128-181) with the
/// default `is_allowed_for_platform` argument.
pub fn validate_platform_toolsets(
    platform_toolsets: &Value,
    is_valid_toolset: impl Fn(&str) -> bool,
) -> Vec<String> {
    validate_platform_toolsets_with(
        platform_toolsets,
        &is_valid_toolset,
        &|name: &str, platform: &str| {
            crate::toolset_scope::toolset_allowed_for_platform(name, platform)
        },
        &|_platform: &str, _name: &str| false,
        &|_platform: &str| false,
    )
}

/// Full form of [`validate_platform_toolsets`], with the plugin-registry
/// seams injected.
///
/// PARITY: `validate_platform_toolsets` (upstream lines 128-181). Reports:
/// a toolset name `is_valid_toolset` rejects (suggesting `hermes-<platform>`
/// when that would have been valid); a non-list platform value, which falls
/// back to the platform default; a platform with no valid toolsets, checked
/// per-platform because the global net is suppressed once any platform is
/// valid; and a non-empty mapping resolving to zero valid toolsets.
pub fn validate_platform_toolsets_with(
    platform_toolsets: &Value,
    is_valid_toolset: &dyn Fn(&str) -> bool,
    is_allowed_for_platform: &dyn Fn(&str, &str) -> bool,
    is_known_platform_bundle: &dyn Fn(&str, &str) -> bool,
    is_registered_platform: &dyn Fn(&str) -> bool,
) -> Vec<String> {
    let mut warnings = Vec::new();
    let Some(entries) = platform_toolsets.as_object() else {
        return warnings;
    };
    if entries.is_empty() {
        return warnings;
    }

    let mut valid_count = 0usize;
    for (platform, raw) in entries {
        let default = platform_default_toolset(platform);
        // PARITY: `_platform_default_is_valid` — the builtin check, then the
        // dynamic plugin-platform registry.
        let default_valid = (is_valid_toolset(&default)
            && is_allowed_for_platform(&default, platform))
            || is_registered_platform(platform);
        let mut platform_valid_count = 0usize;

        let Some(toolsets) = parse_platform_toolsets_value(raw) else {
            if default_valid {
                valid_count += 1;
                platform_valid_count += 1;
            }
            let fallback_detail = if default_valid {
                format!("falling back to '{default}'")
            } else {
                format!("falling back to unknown default '{default}'")
            };
            let value_detail = match raw {
                Value::Null => "a null toolset value".to_string(),
                Value::String(raw) => format!("invalid toolset value '{raw}'"),
                other => format!("invalid {} toolset value", python_type_name(other)),
            };
            warnings.push(format!(
                "platform '{platform}' has {value_detail} — {fallback_detail}. \
                 Run `hermes tools` to configure explicitly."
            ));
            if platform_valid_count == 0 {
                warnings.push(format!(
                    "platform '{platform}' has no valid toolsets configured — {}",
                    NO_TOOLS
                ));
            }
            continue;
        };

        for name in &toolsets {
            let Some(name) = name.as_str() else { continue };
            if name.is_empty() {
                continue;
            }
            if !is_valid_toolset(name) && !is_known_platform_bundle(platform, name) {
                let hint = if default_valid {
                    format!(" — did you mean '{default}'?")
                } else {
                    String::new()
                };
                warnings.push(format!(
                    "platform '{platform}' references unknown toolset '{name}'{hint}"
                ));
            } else if is_allowed_for_platform(name, platform) {
                valid_count += 1;
                platform_valid_count += 1;
            } else {
                warnings.push(format!(
                    "platform '{platform}' references toolset '{name}' which is not available \
                     on this platform"
                ));
            }
        }

        if platform_valid_count == 0 {
            let reason = if toolsets.is_empty() {
                "is configured with an empty toolset list"
            } else {
                "has no valid toolsets configured"
            };
            warnings.push(format!("platform '{platform}' {reason} — {}", NO_TOOLS));
        }
    }

    if valid_count == 0 {
        warnings.push(
            "platform_toolsets resolves to zero valid toolsets — the agent will \
             have no tools. Run `hermes tools` to reconfigure."
                .to_string(),
        );
    }
    warnings
}

/// Python list-literal parser for the `'["web", "terminal"]'` shape.
fn parse_python_list(text: &str) -> Option<Vec<Value>> {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0usize;
    skip_ws(&chars, &mut index);
    if chars.get(index) != Some(&'[') {
        return None;
    }
    index += 1;
    let mut items = Vec::new();
    skip_ws(&chars, &mut index);
    if chars.get(index) == Some(&']') {
        index += 1;
    } else {
        loop {
            items.push(parse_python_atom(&chars, &mut index)?);
            skip_ws(&chars, &mut index);
            match chars.get(index) {
                Some(',') => {
                    index += 1;
                    skip_ws(&chars, &mut index);
                    if chars.get(index) == Some(&']') {
                        index += 1;
                        break;
                    }
                }
                Some(']') => {
                    index += 1;
                    break;
                }
                _ => return None,
            }
        }
    }
    skip_ws(&chars, &mut index);
    if index == chars.len() {
        Some(items)
    } else {
        None
    }
}

/// One literal element, stringified the way `str(item)` would.
fn parse_python_atom(chars: &[char], index: &mut usize) -> Option<Value> {
    match *chars.get(*index)? {
        '\'' | '"' => parse_python_string(chars, index).map(Value::String),
        _ => {
            let start = *index;
            while let Some(ch) = chars.get(*index) {
                if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '+' | '.' | '_') {
                    *index += 1;
                } else {
                    break;
                }
            }
            if *index == start {
                return None;
            }
            let token: String = chars[start..*index].iter().collect();
            match token.as_str() {
                "True" => Some(Value::String("True".to_string())),
                "False" => Some(Value::String("False".to_string())),
                "None" => Some(Value::String("None".to_string())),
                _ => token.parse::<f64>().ok().map(|_| Value::String(token)),
            }
        }
    }
}

fn parse_python_string(chars: &[char], index: &mut usize) -> Option<String> {
    let quote = *chars.get(*index)?;
    *index += 1;
    let mut out = String::new();
    loop {
        let ch = *chars.get(*index)?;
        *index += 1;
        if ch == quote {
            return Some(out);
        }
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        let escaped = *chars.get(*index)?;
        *index += 1;
        match escaped {
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            '0' => out.push('\0'),
            '\\' => out.push('\\'),
            '\'' => out.push('\''),
            '"' => out.push('"'),
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
}

fn skip_ws(chars: &[char], index: &mut usize) {
    while chars.get(*index).is_some_and(|ch| ch.is_whitespace()) {
        *index += 1;
    }
}

/// `type(raw).__name__` for the invalid-value warning.
fn python_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}
