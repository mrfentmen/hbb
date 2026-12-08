//! Parity oracles for `skills/productivity/pdf/scripts/pdf_fill_form.py`
//! @ a6d60ed (113 LOC). Upstream coverage is `test_form_fill_unicode_roundtrip`,
//! `test_form_fill_flatten_removes_widgets`,
//! `test_form_fill_flatten_keeps_fields_left_out_of_the_json`, and
//! `test_make_form_fill_roundtrip`; the contract here is the script itself:
//! request validation, exact messages, exit codes, missing-field order and
//! warning shape, checkbox on-state resolution, flatten bake rules, update
//! flags, appearance/widget decisions, field-value parsing, and the result
//! JSON shape.

use std::collections::{BTreeMap, HashMap, HashSet};

use hermes_tools::pdf_fill_form::{
    bake_current_values, check_encrypted, compute_to_write, find_missing,
    missing_fields_warning, needs_need_appearances, normalize_fill, parse_field_values,
    plan_fill, python_str_list_repr, resolve_on_state, result_json, should_remove_widgets,
    sorted_fill_names, update_flags, validate_request, EncryptedInput, FieldValuesError,
    FillRequest, FillRequestError, FormProbe, PdfFillFormBackend,
    ENCRYPTED_MESSAGE, EXIT_ENCRYPTED_INPUT, EXIT_MISSING_DEPENDENCY, EXIT_SUCCESS,
    MISSING_PYPDF_MESSAGE,
};

fn available(names: &[&str]) -> HashSet<String> {
    names.iter().map(|n| n.to_string()).collect()
}

fn states(pairs: &[(&str, &[&str])]) -> HashMap<String, Vec<String>> {
    pairs
        .iter()
        .map(|(name, list)| {
            (
                name.to_string(),
                list.iter().map(|s| s.to_string()).collect(),
            )
        })
        .collect()
}

fn current(pairs: &[(&str, serde_json::Value)]) -> BTreeMap<String, serde_json::Value> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.clone()))
        .collect()
}

#[test]
fn validation_rejects_empty_paths() {
    assert_eq!(
        validate_request("", "fields.json", "out.pdf", false, None).expect_err("needs pdf"),
        FillRequestError::MissingInput
    );
    assert_eq!(
        validate_request("in.pdf", "", "out.pdf", false, None).expect_err("needs fields-json"),
        FillRequestError::MissingFieldsJson
    );
    assert_eq!(
        validate_request("in.pdf", "fields.json", "", false, None).expect_err("needs output"),
        FillRequestError::MissingOutput
    );
    let req = validate_request("in.pdf", "fields.json", "out.pdf", true, Some("secret"))
        .expect("valid");
    assert_eq!(
        req,
        FillRequest {
            pdf: "in.pdf".to_string(),
            fields_json: "fields.json".to_string(),
            output: "out.pdf".to_string(),
            flatten: true,
            password: Some("secret".to_string()),
        }
    );
}

#[test]
fn exit_codes_and_exact_messages_match_upstream() {
    assert_eq!(EXIT_SUCCESS, 0);
    assert_eq!(EXIT_MISSING_DEPENDENCY, 2);
    assert_eq!(EXIT_ENCRYPTED_INPUT, 3);
    assert_eq!(
        MISSING_PYPDF_MESSAGE,
        "Missing dependency: 'pypdf' is not importable here; rerun with the documents interpreter $PY from the pdf skill's Prerequisites setup block"
    );
    assert_eq!(
        ENCRYPTED_MESSAGE,
        "Error: input is encrypted; pass --password"
    );
    assert_eq!(FillRequestError::MissingOutput.exit_code(), 2);
}

#[test]
fn encrypted_gate_needs_a_working_password() {
    // Unencrypted input always passes, even without a password.
    check_encrypted("in.pdf", false, None, false).expect("open pdf passes");
    // Encrypted with the right password passes.
    check_encrypted("in.pdf", true, Some("pw"), true).expect("working password passes");
    // Encrypted without a password, or with a rejected one, exits 3.
    let err = check_encrypted("in.pdf", true, None, false).expect_err("needs password");
    assert_eq!(
        err,
        EncryptedInput {
            input: "in.pdf".to_string()
        }
    );
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.exit_code(), EXIT_ENCRYPTED_INPUT);
    assert_eq!(err.message(), "Error: input is encrypted; pass --password");
    assert_eq!(err.to_string(), ENCRYPTED_MESSAGE);
    check_encrypted("in.pdf", true, Some("wrong"), false).expect_err("bad password fails");
}

#[test]
fn missing_keeps_json_order_and_warning_repr_is_python() {
    let set = available(&["surname", "agree"]);
    let requested = vec![
        "surname".to_string(),
        "nope".to_string(),
        "agree".to_string(),
        "absent".to_string(),
    ];
    assert_eq!(find_missing(&set, &requested), vec!["nope".to_string(), "absent".to_string()]);
    assert_eq!(python_str_list_repr(&[]), "[]");
    assert_eq!(
        missing_fields_warning(&["nope".to_string(), "absent".to_string()]),
        "Warning: fields not found in form, skipped: ['nope', 'absent']"
    );
}

#[test]
fn checkbox_booleans_map_to_the_field_on_state() {
    let set = available(&["agree", "other"]);
    let state_map = states(&[
        ("agree", &["/Off", "/Yes"][..]),
        ("other", &["/Off", "/On"][..]),
    ]);
    let requested = vec![
        ("agree".to_string(), serde_json::json!(true)),
        ("other".to_string(), serde_json::json!(false)),
    ];
    let fill = normalize_fill(&requested, &set, &state_map);
    assert_eq!(fill["agree"], serde_json::json!("/Yes"));
    assert_eq!(fill["other"], serde_json::json!("/Off"));
    // Unknown keys are dropped before normalization.
    let requested = vec![("ghost".to_string(), serde_json::json!(true))];
    assert!(normalize_fill(&requested, &set, &state_map).is_empty());
}

#[test]
fn on_state_resolution_matches_upstream_next() {
    assert_eq!(resolve_on_state(&[]), "/Yes");
    assert_eq!(resolve_on_state(&["/Off".to_string()]), "/Yes");
    assert_eq!(
        resolve_on_state(&["/Off".to_string(), "/Yes".to_string()]),
        "/Yes"
    );
    assert_eq!(
        resolve_on_state(&["/On".to_string(), "/Off".to_string()]),
        "/On"
    );
    // Only real JSON booleans coerce; numbers pass through.
    let set = available(&["count"]);
    let requested = vec![("count".to_string(), serde_json::json!(1))];
    let fill = normalize_fill(&requested, &set, &HashMap::new());
    assert_eq!(fill["count"], serde_json::json!(1));
}

#[test]
fn text_values_pass_through_unicode_untouched() {
    // test_form_fill_unicode_roundtrip: surname keeps its exact unicode text.
    let surname = "Фамилия — ‘test’";
    let set = available(&["surname", "color", "size"]);
    let requested = vec![
        ("surname".to_string(), serde_json::json!(surname)),
        ("color".to_string(), serde_json::json!("/red")),
        ("size".to_string(), serde_json::json!("large")),
    ];
    let fill = normalize_fill(&requested, &set, &HashMap::new());
    assert_eq!(fill["surname"], serde_json::json!(surname));
    assert_eq!(fill["color"], serde_json::json!("/red"));
    assert_eq!(fill["size"], serde_json::json!("large"));
    assert_eq!(
        sorted_fill_names(&fill),
        vec![
            "color".to_string(),
            "size".to_string(),
            "surname".to_string()
        ]
    );
}

#[test]
fn flatten_bakes_fields_left_out_of_the_json() {
    // test_form_fill_flatten_keeps_fields_left_out_of_the_json: KEEPME is
    // baked even though the second JSON only fills `agree`.
    let fill = current(&[("agree", serde_json::json!("/Yes"))]);
    let baked = current(&[("surname", serde_json::json!("KEEPME"))]);
    let to_write = compute_to_write(&baked, &fill, true);
    assert_eq!(to_write["surname"], serde_json::json!("KEEPME"));
    assert_eq!(to_write["agree"], serde_json::json!("/Yes"));
    // Without flatten only the fill is handed to the page updater.
    let to_write = compute_to_write(&baked, &fill, false);
    assert_eq!(to_write.len(), 1);
    assert_eq!(to_write["agree"], serde_json::json!("/Yes"));
}

#[test]
fn flatten_skips_empty_and_null_current_values() {
    let present = current(&[
        ("empty", serde_json::json!("")),
        ("null", serde_json::Value::Null),
        ("keep", serde_json::json!("KEEP")),
    ]);
    let baked = bake_current_values(&present);
    assert_eq!(baked.len(), 1);
    assert_eq!(baked["keep"], serde_json::json!("KEEP"));
}

#[test]
fn flags_and_appearance_decisions_match_upstream() {
    assert_eq!(update_flags(false), 0);
    assert_eq!(update_flags(true), 1);
    assert!(should_remove_widgets(true));
    assert!(!should_remove_widgets(false));
    assert!(needs_need_appearances(false, true));
    assert!(!needs_need_appearances(true, true));
    assert!(!needs_need_appearances(false, false));
}

#[test]
fn field_values_parse_keeps_document_order() {
    let pairs = parse_field_values(r#"{"surname": "Ada", "agree": true, "size": "large"}"#)
        .expect("object parses");
    let names: Vec<&str> = pairs.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, vec!["surname", "agree", "size"]);
    assert_eq!(pairs[1].1, serde_json::json!(true));
    assert!(matches!(
        parse_field_values("[1, 2]").expect_err("must be an object"),
        FieldValuesError::NotAnObject
    ));
    assert!(matches!(
        parse_field_values("{oops").expect_err("must be JSON"),
        FieldValuesError::InvalidJson(_)
    ));
}

#[test]
fn plan_fill_matches_unicode_roundtrip_and_result_shape() {
    // Mirrors test_make_form_fill_roundtrip: four fields filled at once.
    let set = available(&["surname", "agree", "color", "size"]);
    let state_map = states(&[("agree", &["/Off", "/Yes"][..])]);
    let before = BTreeMap::new();
    let requested = vec![
        ("surname".to_string(), serde_json::json!("Smith")),
        ("agree".to_string(), serde_json::json!(true)),
        ("color".to_string(), serde_json::json!("/red")),
        ("size".to_string(), serde_json::json!("large")),
    ];
    let plan = plan_fill(&set, &state_map, &before, &requested, false);
    assert!(plan.missing.is_empty());
    assert_eq!(plan.flags, 0);
    assert_eq!(plan.fill["agree"], serde_json::json!("/Yes"));
    assert_eq!(plan.to_write, plan.fill);
    let filled = sorted_fill_names(&plan.fill);
    assert_eq!(
        filled,
        vec![
            "agree".to_string(),
            "color".to_string(),
            "size".to_string(),
            "surname".to_string()
        ]
    );
    let value = result_json("filled.pdf", &filled, &plan.missing, false);
    assert_eq!(value["output"], serde_json::json!("filled.pdf"));
    assert_eq!(value["filled"], serde_json::json!(filled));
    assert_eq!(value["skipped"], serde_json::json!([] as [String; 0]));
    assert_eq!(value["flattened"], serde_json::json!(false));
    let flat = result_json("flat.pdf", &filled, &plan.missing, true);
    assert_eq!(flat["flattened"], serde_json::json!(true));
}

#[test]
fn backend_seam_probes_and_writes_without_a_fake_in_production() {
    #[derive(Debug)]
    struct StubBackend;
    #[derive(Debug)]
    struct StubError(String);
    impl std::fmt::Display for StubError {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str(&self.0)
        }
    }
    impl std::error::Error for StubError {}
    impl PdfFillFormBackend for StubBackend {
        type Error = StubError;
        fn probe_form(
            &self,
            pdf: &str,
            password: Option<&str>,
        ) -> Result<FormProbe, Self::Error> {
            assert_eq!(pdf, "form.pdf");
            assert_eq!(password, None);
            Ok(FormProbe {
                is_encrypted: false,
                password_ok: false,
                field_names: vec!["surname".to_string()],
                states_by_field: HashMap::new(),
                current: BTreeMap::new(),
                has_acroform: true,
            })
        }
        fn write_filled(
            &self,
            request: &FillRequest,
            to_write: &BTreeMap<String, serde_json::Value>,
        ) -> Result<(), Self::Error> {
            assert_eq!(request.output, "filled.pdf");
            assert_eq!(to_write["surname"], serde_json::json!("Ada"));
            Ok(())
        }
    }
    // Include the error in the signature so a mismatch fails to compile.
    fn assert_backend<B: PdfFillFormBackend>(backend: &B) -> bool {
        let _ = backend;
        true
    }
    assert!(assert_backend(&StubBackend));
    assert_eq!(StubError("stub".to_string()).to_string(), "stub");
    let backend = StubBackend;
    let probe = backend
        .probe_form("form.pdf", None)
        .expect("stub probes");
    assert!(!probe.is_encrypted);
    assert!(needs_need_appearances(false, probe.has_acroform));
    let request = FillRequest {
        pdf: "form.pdf".to_string(),
        fields_json: "values.json".to_string(),
        output: "filled.pdf".to_string(),
        flatten: false,
        password: None,
    };
    let mut to_write = BTreeMap::new();
    to_write.insert("surname".to_string(), serde_json::json!("Ada"));
    backend
        .write_filled(&request, &to_write)
        .expect("stub writes");
}

#[test]
fn request_error_is_a_typed_std_error() {
    fn assert_std_error<E: std::error::Error>(_: &E) {}
    let err = FillRequestError::MissingFieldsJson;
    assert_std_error(&err);
    assert_eq!(err.to_string(), "--fields-json is required");
    let parse_err = FieldValuesError::NotAnObject;
    assert_std_error(&parse_err);
    let encrypted = EncryptedInput {
        input: "x.pdf".to_string(),
    };
    assert_std_error(&encrypted);
}

#[test]
fn no_silent_fill_of_unknown_fields() {
    // Unknown JSON keys land in `skipped`, never in `fill`/`to_write`.
    let set = available(&["surname"]);
    let requested = vec![
        ("surname".to_string(), serde_json::json!("Ada")),
        ("ghost".to_string(), serde_json::json!("x")),
    ];
    let plan = plan_fill(&set, &HashMap::new(), &BTreeMap::new(), &requested, false);
    assert_eq!(plan.missing, vec!["ghost".to_string()]);
    assert!(!plan.fill.contains_key("ghost"));
    assert!(!plan.to_write.contains_key("ghost"));
    assert_eq!(
        missing_fields_warning(&plan.missing),
        "Warning: fields not found in form, skipped: ['ghost']"
    );
}
