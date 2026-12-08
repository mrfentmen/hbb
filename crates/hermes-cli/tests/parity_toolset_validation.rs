// Tier: unit — mirrors `tests/hermes_cli/test_toolset_validation.py` @
// a6d60ed, plus the parse/warning branches the oracle leaves unexercised.
// The validity predicates are injected exactly like upstream's
// `is_valid_toolset`, so no tool registry is involved.

use hermes_cli::toolset_allowed_for_platform;
use hermes_cli::toolset_validation::{
    parse_platform_toolsets_value, validate_platform_toolsets, validate_platform_toolsets_with,
};
use serde_json::{json, Value};

// A representative set of real toolset names. `hermes` is deliberately absent —
// that is the corruption #38798 reported (`hermes-cli` rewritten to `hermes`).
fn is_valid(name: &str) -> bool {
    matches!(
        name,
        "hermes-cli"
            | "hermes-telegram"
            | "hermes-discord"
            | "hermes-whatsapp"
            | "hermes-slack"
            | "discord"
            | "terminal"
            | "web"
    )
}

fn validate(platform_toolsets: Value) -> Vec<String> {
    validate_platform_toolsets(&platform_toolsets, is_valid)
}

/// Full seam: a registered plugin platform and a known bundle predicate.
fn validate_with(
    platform_toolsets: Value,
    known_bundles: impl Fn(&str, &str) -> bool,
    registered_platforms: impl Fn(&str) -> bool,
) -> Vec<String> {
    validate_platform_toolsets_with(
        &platform_toolsets,
        &is_valid,
        &|name: &str, platform: &str| toolset_allowed_for_platform(name, platform),
        &known_bundles,
        &registered_platforms,
    )
}

fn zero_toolsets_warning(warnings: &[String]) -> bool {
    warnings.iter().any(|w| w.contains("zero valid toolsets"))
}

// Oracle: test_38798_corruption_warns_and_suggests_correct_name — the exact
// reported shape: cli holds 'hermes' instead of 'hermes-cli'.
#[test]
fn corruption_38798_warns_and_suggests_the_correct_name() {
    let warnings = validate(json!({"cli": ["hermes"]}));

    let unknown: Vec<_> = warnings
        .iter()
        .filter(|w| w.contains("unknown toolset 'hermes'"))
        .collect();
    assert_eq!(unknown.len(), 1);
    // Actionable: points at the valid name the entry should have been.
    assert!(unknown[0].contains("did you mean 'hermes-cli'?"));
    // And the zero-valid-toolsets safety net fires.
    assert!(zero_toolsets_warning(&warnings));
}

// Oracle: test_mixed_valid_and_invalid_flags_only_the_invalid.
#[test]
fn mixed_valid_and_invalid_flags_only_the_invalid() {
    let warnings = validate(json!({"cli": ["hermes-cli"], "discord": ["bogus"]}));

    assert!(!zero_toolsets_warning(&warnings));
    assert!(warnings
        .iter()
        .any(|w| w.contains("platform 'discord'") && w.contains("unknown toolset 'bogus'")));
    assert!(warnings
        .iter()
        .any(|w| w.contains("platform 'discord'") && w.contains("no valid toolsets")));
}

// Oracle: test_empty_list_on_a_platform_warns_even_when_others_are_valid.
#[test]
fn empty_list_warns_even_when_others_are_valid() {
    let warnings = validate(json!({
        "cli": [],
        "telegram": ["hermes-telegram"],
        "discord": ["hermes-discord"],
    }));

    let empty: Vec<_> = warnings
        .iter()
        .filter(|w| w.contains("empty toolset list"))
        .collect();
    assert_eq!(empty.len(), 1);
    assert!(empty[0].contains("platform 'cli'"));
    assert!(empty[0].contains("no tools"));
    // Populated platforms must not be implicated.
    assert!(!empty[0].contains("telegram"));
    // The per-platform warning is the only protection here.
    assert!(!zero_toolsets_warning(&warnings));
}

// Oracle: test_empty_list_warns_for_each_affected_platform.
#[test]
fn empty_list_warns_for_each_affected_platform() {
    let warnings = validate(json!({
        "cli": [],
        "discord": [],
        "telegram": ["hermes-telegram"],
    }));

    let empty: Vec<_> = warnings
        .iter()
        .filter(|w| w.contains("empty toolset list"))
        .collect();
    assert_eq!(empty.len(), 2);
    for platform in ["cli", "discord"] {
        assert!(empty
            .iter()
            .any(|w| w.contains(&format!("platform '{platform}'"))));
    }
}

// Oracle: test_empty_list_does_not_mask_unknown_names_on_other_platforms.
#[test]
fn empty_list_does_not_mask_unknown_names_on_other_platforms() {
    let warnings = validate(json!({"cli": [], "discord": ["bogus"]}));

    assert!(warnings
        .iter()
        .any(|w| w.contains("empty toolset list") && w.contains("platform 'cli'")));
    assert!(warnings
        .iter()
        .any(|w| w.contains("unknown toolset 'bogus'")));
    assert!(zero_toolsets_warning(&warnings));
}

// Oracle: test_null_platform_warns_even_when_others_are_valid.
#[test]
fn null_platform_warns_even_when_others_are_valid() {
    let warnings = validate(json!({"cli": null, "telegram": ["hermes-telegram"]}));

    assert!(warnings.iter().any(|w| w.contains("platform 'cli'")
        && w.contains("null toolset value")
        && w.contains("falling back to 'hermes-cli'")));
    assert!(!zero_toolsets_warning(&warnings));
}

// Oracle: test_null_platform_uses_canonical_default_for_alias.
#[test]
fn null_platform_uses_canonical_default_for_alias() {
    let warnings = validate(json!({"whatsapp_cloud": null, "telegram": ["hermes-telegram"]}));

    assert!(warnings
        .iter()
        .any(|w| w.contains("platform 'whatsapp_cloud'")
            && w.contains("falling back to 'hermes-whatsapp'")));
    assert!(!zero_toolsets_warning(&warnings));
}

// Oracle: test_scalar_platform_value_warns_but_uses_platform_default.
#[test]
fn scalar_platform_value_warns_but_uses_platform_default() {
    let warnings = validate(json!({"cli": "bogus", "telegram": ["hermes-telegram"]}));

    assert!(warnings.iter().any(|w| w.contains("platform 'cli'")
        && w.contains("invalid toolset value 'bogus'")
        && w.contains("falling back to 'hermes-cli'")));
    assert!(!zero_toolsets_warning(&warnings));
}

// The value detail names the Python type for non-str shapes.
#[test]
fn non_string_scalar_warning_names_the_python_type() {
    for (value, type_name) in [
        (json!(42), "int"),
        (json!(1.5), "float"),
        (json!(true), "bool"),
        (json!({"a": 1}), "dict"),
    ] {
        let warnings = validate(json!({"cli": value}));
        assert!(
            warnings
                .iter()
                .any(|w| w.contains(&format!("invalid {type_name} toolset value"))),
            "{value} -> {warnings:?}"
        );
    }
}

// Oracle: test_list_literal_string_is_validated_as_the_list_it_encodes.
#[test]
fn list_literal_string_is_validated_as_the_list_it_encodes() {
    assert!(validate(json!({"cli": "[\"web\", \"terminal\"]"})).is_empty());

    let warnings = validate(json!({"cli": "[\"web\", \"nope\"]"}));
    assert!(warnings
        .iter()
        .any(|w| w.contains("platform 'cli' references unknown toolset 'nope'")));
    assert!(!warnings.iter().any(|w| w.contains("falling back")));
}

// PARITY: `parse_platform_toolsets_value` — list passthrough, Python literal
// stringification, and every non-list shape.
#[test]
fn parse_platform_toolsets_value_shapes() {
    // A list passes through unchanged, including non-string elements.
    let list = json!(["web", 5, null]);
    assert_eq!(
        parse_platform_toolsets_value(&list),
        Some(list.as_array().unwrap().clone())
    );

    // Literal strings stringify each element the way `str()` does.
    assert_eq!(
        parse_platform_toolsets_value(&json!("  [1, True, None, 'x']")),
        Some(vec![
            Value::String("1".into()),
            Value::String("True".into()),
            Value::String("None".into()),
            Value::String("x".into()),
        ])
    );
    assert_eq!(
        parse_platform_toolsets_value(&json!("[]")),
        Some(Vec::new())
    );
    // Trailing comma is legal Python.
    assert_eq!(
        parse_platform_toolsets_value(&json!("['a',]")),
        Some(vec![Value::String("a".into())])
    );

    for rejected in [
        json!("web"),
        json!("[not-a-literal]"),
        json!("['unterminated]"),
        json!("[1,,2]"),
        json!("['a'] trailing"),
        json!("{a: 1}"),
        json!(null),
        json!(5),
        json!(true),
    ] {
        assert_eq!(parse_platform_toolsets_value(&rejected), None, "{rejected}");
    }
}

// Oracle: test_platform_restricted_toolset_warns_when_other_platform_is_valid.
#[test]
fn platform_restricted_toolset_warns_when_other_platform_is_valid() {
    let warnings = validate(json!({"telegram": ["discord"], "cli": ["hermes-cli"]}));

    assert!(warnings.iter().any(|w| w.contains("platform 'telegram'")
        && w.contains("toolset 'discord'")
        && w.contains("not available")));
    assert!(!zero_toolsets_warning(&warnings));
}

// Oracle: test_null_plugin_platform_uses_synthetic_default — the registry
// seam makes the synthesized `hermes-<platform>` default valid.
#[test]
fn null_plugin_platform_uses_synthetic_default() {
    let platform = "toolset_validation_plugin";
    let warnings = validate_with(
        json!({platform: null, "telegram": ["hermes-telegram"]}),
        |_, _| false,
        |name| name == platform,
    );

    assert!(warnings
        .iter()
        .any(|w| w.contains(&format!("platform '{platform}'"))
            && w.contains(&format!("falling back to 'hermes-{platform}'"))));
    assert!(!zero_toolsets_warning(&warnings));
}

// Oracle: test_all_invalid_platform_warns_even_when_others_are_valid.
#[test]
fn all_invalid_platform_warns_even_when_others_are_valid() {
    let warnings = validate(json!({"cli": ["bogus"], "telegram": ["hermes-telegram"]}));

    assert!(warnings
        .iter()
        .any(|w| w.contains("unknown toolset 'bogus'")));
    assert!(warnings
        .iter()
        .any(|w| w.contains("platform 'cli'") && w.contains("no valid toolsets")));
    assert!(!zero_toolsets_warning(&warnings));
}

// Oracle: test_populated_platforms_produce_no_empty_list_warning.
#[test]
fn populated_platforms_produce_no_warnings() {
    assert!(validate(json!({"cli": ["hermes-cli"], "telegram": ["hermes-telegram"]})).is_empty());
}

// The warning strings are contract, not decoration — assert them byte-exact
// (note the U+2014 em dashes).
#[test]
fn warning_text_is_byte_exact() {
    let warnings = validate(json!({"cli": ["hermes"]}));

    assert!(warnings.contains(
        &("platform 'cli' references unknown toolset 'hermes' — did you mean \
         'hermes-cli'?")
            .to_string()
    ));
    assert!(warnings.contains(
        &("platform_toolsets resolves to zero valid toolsets — the agent will \
         have no tools. Run `hermes tools` to reconfigure.")
            .to_string()
    ));
    assert!(warnings.contains(
        &("platform 'cli' has no valid toolsets configured — the agent will \
         have no tools on this platform. Run `hermes tools` to reconfigure.")
            .to_string()
    ));
}

// `not isinstance(platform_toolsets, dict) or not platform_toolsets`:
// anything but a non-empty mapping has nothing to validate.
#[test]
fn non_mapping_or_empty_input_yields_no_warnings() {
    for input in [
        json!(null),
        json!("cli"),
        json!(["hermes"]),
        json!(42),
        json!(true),
        json!({}),
    ] {
        assert!(validate(input.clone()).is_empty(), "{input}");
    }
}

// A name the bundle seam claims is a known platform bundle is not an unknown
// toolset; the allowed check then decides whether it counts as valid.
#[test]
fn known_platform_bundle_names_are_not_reported_unknown() {
    let warnings = validate_with(
        json!({"teams": ["hermes-teams"]}),
        |platform, name| platform == "teams" && name == "hermes-teams",
        |_| false,
    );

    assert!(warnings.is_empty(), "{warnings:?}");
}
