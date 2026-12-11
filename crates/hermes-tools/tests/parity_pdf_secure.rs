//! Parity oracles for `skills/productivity/pdf/scripts/pdf_secure.py` @ a6d60ed.
//! Upstream coverage: `skills/productivity/pdf/tests/test_pdf_skill.py::
//! test_encrypt_decrypt_roundtrip` plus the four stderr/exit arms in the
//! script. The `pypdf` I/O itself is behind the `SecureStore` seam
//! (frozen `Cargo.toml` carries no PDF crate); tests drive `decide`/`run`
//! with a `tests/`-local fake, which never ships in production.

use hermes_tools::pdf_secure::{
    PdfProbe, SecureError, SecureMode, SecureOutput, SecureRequest, SecureStore, decide, run,
};

struct FakeStore {
    probe: PdfProbe,
    stored_pages: usize,
    probe_err: Option<SecureError>,
}

impl SecureStore for FakeStore {
    fn probe(&self, _pdf: &str, _password: Option<&str>) -> Result<PdfProbe, SecureError> {
        match &self.probe_err {
            Some(err) => Err(err.clone()),
            None => Ok(self.probe),
        }
    }

    fn store(&self, _req: &SecureRequest, _probe: &PdfProbe) -> Result<usize, SecureError> {
        Ok(self.stored_pages)
    }
}

fn plain_probe(pages: usize) -> PdfProbe {
    PdfProbe {
        is_encrypted: false,
        password_ok: false,
        page_count: pages,
    }
}

fn locked_probe(password_ok: bool, pages: usize) -> PdfProbe {
    PdfProbe {
        is_encrypted: true,
        password_ok,
        page_count: pages,
    }
}

#[test]
fn encrypt_plain_pdf_selects_encrypted_action() {
    let req = SecureRequest::encrypt("report.pdf", "enc.pdf", "your-password", None);
    let action = decide(&req, &plain_probe(2)).expect("plain input encrypts");
    assert_eq!(action, SecureMode::Encrypt);
    assert_eq!(action.as_str(), "encrypted");
}

#[test]
fn encrypt_requires_user_password_with_exit_two() {
    let req = SecureRequest {
        pdf: "report.pdf".to_string(),
        output: "enc.pdf".to_string(),
        mode: SecureMode::Encrypt,
        user_password: None,
        owner_password: None,
        password: None,
    };
    let err = decide(&req, &plain_probe(2)).expect_err("must reject");
    assert_eq!(err, SecureError::MissingUserPassword);
    assert_eq!(err.exit_code(), 2);
    assert_eq!(err.stderr(), "Error: --encrypt requires --user-password");
    assert_eq!(err.to_string(), "Error: --encrypt requires --user-password");
}

#[test]
fn encrypt_empty_user_password_rejected_like_missing() {
    let req = SecureRequest::encrypt("report.pdf", "enc.pdf", "", None);
    assert_eq!(
        decide(&req, &plain_probe(2)),
        Err(SecureError::MissingUserPassword)
    );
}

#[test]
fn encrypt_already_encrypted_input_fails_with_exit_three() {
    let req = SecureRequest::encrypt("enc.pdf", "enc2.pdf", "your-password", None);
    let err = decide(&req, &locked_probe(true, 2)).expect_err("must reject");
    assert_eq!(err, SecureError::AlreadyEncrypted);
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.stderr(), "Error: input already encrypted; decrypt first");
}

#[test]
fn decrypt_plain_input_fails_with_exit_three() {
    let req = SecureRequest::decrypt("report.pdf", "dec.pdf", Some("your-password".to_string()));
    let err = decide(&req, &plain_probe(2)).expect_err("must reject");
    assert_eq!(err, SecureError::NotEncrypted);
    assert_eq!(err.exit_code(), 3);
    assert_eq!(err.stderr(), "Error: input is not encrypted");
}

#[test]
fn decrypt_missing_and_wrong_passwords_fail_with_exit_four() {
    let probe = locked_probe(false, 2);
    for password in [None, Some(String::new()), Some("wrong".to_string())] {
        let req = SecureRequest::decrypt("enc.pdf", "dec.pdf", password);
        let err = decide(&req, &probe).expect_err("must reject");
        assert_eq!(err, SecureError::WrongPassword);
        assert_eq!(err.exit_code(), 4);
        assert_eq!(err.stderr(), "Error: wrong or missing --password");
    }
}

#[test]
fn decrypt_with_correct_password_selects_decrypted_action() {
    let req = SecureRequest::decrypt("enc.pdf", "dec.pdf", Some("your-password".to_string()));
    let action = decide(&req, &locked_probe(true, 2)).expect("correct password decrypts");
    assert_eq!(action, SecureMode::Decrypt);
    assert_eq!(action.as_str(), "decrypted");
}

#[test]
fn owner_password_defaults_to_user_password() {
    let req = SecureRequest::encrypt("report.pdf", "enc.pdf", "your-password", None);
    assert_eq!(req.effective_owner_password(), Some("your-password"));
    let explicit = SecureRequest::encrypt(
        "report.pdf",
        "enc.pdf",
        "your-password",
        Some("owner-only".to_string()),
    );
    assert_eq!(explicit.effective_owner_password(), Some("owner-only"));
    let decrypting = SecureRequest::decrypt("enc.pdf", "dec.pdf", Some("pw".to_string()));
    assert_eq!(decrypting.effective_owner_password(), None);
}

#[test]
fn empty_paths_are_usage_errors_with_exit_two() {
    let no_input = SecureRequest::encrypt("", "enc.pdf", "pw", None);
    let err = decide(&no_input, &plain_probe(1)).expect_err("must reject");
    assert_eq!(err.exit_code(), 2);

    let no_output = SecureRequest::encrypt("report.pdf", "", "pw", None);
    let err = decide(&no_output, &plain_probe(1)).expect_err("must reject");
    assert_eq!(err.exit_code(), 2);
}

#[test]
fn missing_pypdf_reports_upstream_hint_with_exit_two() {
    let err = SecureError::missing_pypdf();
    assert_eq!(err.exit_code(), 2);
    assert!(err
        .stderr()
        .starts_with("Missing dependency: 'pypdf' is not importable here;"));
    assert!(err.stderr().contains("$PY"));
}

#[test]
fn success_output_json_matches_upstream_key_shape() {
    let out = SecureOutput {
        output: "dec.pdf".to_string(),
        action: SecureMode::Decrypted,
        page_count: 2,
    };
    let value: serde_json::Value =
        serde_json::from_str(&out.to_json_string()).expect("valid JSON");
    assert_eq!(value["output"], "dec.pdf");
    assert_eq!(value["action"], "decrypted");
    assert_eq!(value["page_count"], 2);
}

#[test]
fn run_encrypt_roundtrip_through_seam_reports_page_count() {
    // Mirrors test_encrypt_decrypt_roundtrip: encrypt a 2-page report, then
    // decrypt the locked copy and keep the page count.
    let encrypt_store = FakeStore {
        probe: plain_probe(2),
        stored_pages: 2,
        probe_err: None,
    };
    let enc_req = SecureRequest::encrypt("report.pdf", "enc.pdf", "your-password", None);
    let enc = run(&encrypt_store, &enc_req).expect("encrypt runs");
    assert_eq!(enc.action, SecureMode::Encrypt);
    assert_eq!(enc.output, "enc.pdf");
    assert_eq!(enc.page_count, 2);

    let decrypt_store = FakeStore {
        probe: locked_probe(true, 2),
        stored_pages: 2,
        probe_err: None,
    };
    let dec_req = SecureRequest::decrypt("enc.pdf", "dec.pdf", Some("your-password".to_string()));
    let dec = run(&decrypt_store, &dec_req).expect("decrypt runs");
    assert_eq!(dec.action, SecureMode::Decrypt);
    assert_eq!(dec.page_count, 2);
}

#[test]
fn run_propagates_decide_and_probe_failures() {
    let locked = FakeStore {
        probe: locked_probe(false, 2),
        stored_pages: 2,
        probe_err: None,
    };
    let bad_password =
        SecureRequest::decrypt("enc.pdf", "dec.pdf", Some("wrong".to_string()));
    assert_eq!(
        run(&locked, &bad_password),
        Err(SecureError::WrongPassword)
    );

    let missing = FakeStore {
        probe: plain_probe(0),
        stored_pages: 0,
        probe_err: Some(SecureError::missing_pypdf()),
    };
    let req = SecureRequest::encrypt("report.pdf", "enc.pdf", "pw", None);
    let err = run(&missing, &req).expect_err("probe failure propagates");
    assert_eq!(err.exit_code(), 2);
    assert!(err.stderr().contains("pypdf"));
}
