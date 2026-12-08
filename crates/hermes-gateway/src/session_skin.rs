//! Resolve the owning profile's skin for a canonical client's readiness.
//!
//! PARITY: `gateway/session_skin.py` @ a6d60ed (whole module). The Python
//! module delegates to `skin_engine`; the built-in skin table it resolves is
//! mirrored in `session_skin_builtins.json` so this crate stays self-contained.
//!
//! Two documented divergences:
//! - `config.yaml` is read directly instead of through
//!   `config_effective.load_user_config_effective` (managed overlay and
//!   `${VAR}` expansion land with that port).
//! - A skin name containing a path separator or `..` cannot escape
//!   `<home>/skins`; upstream does not guard that path, hbb file policy does.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};
use serde_yaml::Value as Yaml;

use hermes_constants::home::get_hermes_home;

const BUILTIN_SKINS: &str = include_str!("session_skin_builtins.json");
const CUSTOM_CSS_LIMIT: usize = 32_768;

/// PARITY: `resolved_skin`. The resolved skin payload for `runtime.describe`,
/// or `{}` when resolution fails so the client boots its default theme.
pub fn resolved_skin() -> Value {
    match try_resolved_skin() {
        Ok(skin) => skin,
        Err(()) => {
            log::debug!("runtime.describe: skin resolution failed");
            Value::Object(Map::new())
        }
    }
}

fn try_resolved_skin() -> Result<Value, ()> {
    let home = get_hermes_home();
    let config_path = home.join("config.yaml");
    let config_text = match fs::read_to_string(&config_path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(_) => return Err(()),
    };
    let config: Yaml = if config_text.trim().is_empty() {
        Yaml::Null
    } else {
        serde_yaml::from_str(&config_text).map_err(|_| ())?
    };

    let mut name = config
        .as_mapping()
        .and_then(|m| m.get(Yaml::String("display".into())))
        .and_then(|v| v.as_mapping())
        .and_then(|m| m.get(Yaml::String("skin".into())))
        .and_then(|v| v.as_str())
        .unwrap_or("default")
        .trim()
        .to_string();
    if name.is_empty() {
        name = "default".into();
    }

    let raw = if safe_skin_name(&name) {
        user_skin(&home, &name).or_else(|| builtin_skin(&name))
    } else {
        builtin_skin("default")
    };
    let raw = raw.ok_or(())?;
    Ok(build_skin(name, raw))
}

fn safe_skin_name(name: &str) -> bool {
    !name.contains('/') && !name.contains('\\') && !name.contains("..")
}

/// User skins shadow built-ins, exactly like upstream `load_skin`.
fn user_skin(home: &Path, name: &str) -> Option<Map<String, Value>> {
    if !safe_skin_name(name) {
        return None;
    }
    let path = home.join("skins").join(format!("{name}.yaml"));
    let text = fs::read_to_string(path).ok()?;
    let yaml: Yaml = serde_yaml::from_str(&text).ok()?;
    let map = yaml.as_mapping()?;
    if !map.contains_key(Yaml::String("name".into())) {
        return None;
    }
    yaml_to_json(&yaml)?.as_object().cloned()
}

fn builtin_skin(name: &str) -> Option<Map<String, Value>> {
    let all: Map<String, Value> = serde_json::from_str(BUILTIN_SKINS).ok()?;
    all.get(name)?.as_object().cloned()
}

fn yaml_to_json(value: &Yaml) -> Option<Value> {
    match value {
        Yaml::Null => Some(Value::Null),
        Yaml::Bool(b) => Some(Value::Bool(*b)),
        Yaml::Number(n) => {
            if let Some(i) = n.as_i64() {
                Some(Value::from(i))
            } else if let Some(u) = n.as_u64() {
                Some(Value::from(u))
            } else if let Some(f) = n.as_f64() {
                serde_json::Number::from_f64(f).map(Value::Number)
            } else {
                None
            }
        }
        Yaml::String(s) => Some(Value::String(s.clone())),
        Yaml::Sequence(items) => Some(Value::Array(
            items.iter().filter_map(yaml_to_json).collect(),
        )),
        Yaml::Mapping(m) => {
            let mut out = Map::new();
            for (key, value) in m {
                out.insert(key.as_str()?.to_string(), yaml_to_json(value)?);
            }
            Some(Value::Object(out))
        }
        Yaml::Tagged(tagged) => yaml_to_json(&tagged.value),
    }
}

fn merged_section(default: Option<&Value>, override_value: Option<&Value>) -> Map<String, Value> {
    let mut out = default
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(overrides) = override_value.and_then(Value::as_object) {
        for (key, value) in overrides {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

fn section(value: Option<&Value>) -> Map<String, Value> {
    value
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(Value::Bool(b)) => if *b { "True" } else { "False" }.to_string(),
        Some(Value::Number(n)) => n.to_string(),
        Some(value) => value.to_string(),
    }
}

fn build_skin(requested_name: String, raw: Map<String, Value>) -> Value {
    let default = builtin_skin("default").unwrap_or_default();
    let name = text(raw.get("name"));
    let name = if name.is_empty() {
        requested_name
    } else {
        name
    };
    let branding = merged_section(default.get("branding"), raw.get("branding"));
    let tool_prefix = {
        let prefix = text(raw.get("tool_prefix"));
        if prefix.is_empty() {
            text(default.get("tool_prefix"))
        } else {
            prefix
        }
    };
    let custom_css: String = text(raw.get("customCSS"))
        .trim()
        .chars()
        .take(CUSTOM_CSS_LIMIT)
        .collect();

    serde_json::json!({
        "name": name,
        "colors": merged_section(default.get("colors"), raw.get("colors")),
        "light_colors": section(raw.get("light_colors")),
        "dark_colors": section(raw.get("dark_colors")),
        "branding": branding,
        "banner_logo": text(raw.get("banner_logo")),
        "banner_hero": text(raw.get("banner_hero")),
        "tool_prefix": tool_prefix,
        "help_header": text(branding.get("help_header")),
        "customCSS": custom_css,
    })
}
