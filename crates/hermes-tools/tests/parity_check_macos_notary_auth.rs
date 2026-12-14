//! Parity tests for scripts/ci/check_macos_notary_auth.py @ a6d60ed.
//!
//! Derived from the upstream module plus
//! tests/ci/test_macos_notary_auth_preflight.py @ a6d60ed: PEM validation,
//! failure classification, runner handling with secret redaction, argv shape,
//! and CLI exit codes. Workflow-YAML ordering is owned by CI config, not this
//! crate, so these tests cover the script contract directly.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

use std::collections::HashMap;
use std::fs;

use hermes_tools::check_macos_notary_auth::{
    ProcOutput, PreflightStatus, RunnerError, check_notary_auth, classify_notarytool_failure,
    format_timeout, is_p256_pkcs8, main_with_args, parse_cli_args, render_result,
    success_message, validate_p8_pem, DEFAULT_TIMEOUT_SECONDS, PEM_BEGIN, PEM_END,
};

fn der(tag: u8, content: &[u8]) -> Vec<u8> {
    assert!(content.len() < 256, "fixture too large");
    let mut v = Vec::new();
    if content.len() < 0x80 {
        v.push(tag);
        v.push(content.len() as u8);
    } else {
        v.push(tag);
        v.push(0x81);
        v.push(content.len() as u8);
    }
    v.extend_from_slice(content);
    v
}

fn base64_encode(input: &[u8]) -> String {
    const ALPHABET: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    let mut i = 0;
    while i < input.len() {
        let b0 = input[i];
        let b1 = if i + 1 < input.len() { input[i + 1] } else { 0 };
        let b2 = if i + 2 < input.len() { input[i + 2] } else { 0 };
        let triple = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
        out.push(ALPHABET[((triple >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((triple >> 12) & 63) as usize] as char);
        if i + 1 < input.len() {
            out.push(ALPHABET[((triple >> 6) & 63) as usize] as char);
        } else {
            out.push('=');
        }
        if i + 2 < input.len() {
            out.push(ALPHABET[(triple & 63) as usize] as char);
        } else {
            out.push('=');
        }
        i += 3;
    }
    out
}

fn pem_from_der(der_bytes: &[u8], newline: &str) -> String {
    let body = base64_encode(der_bytes);
    let mut chunks: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < body.len() {
        let end = (i + 64).min(body.len());
        chunks.push(&body[i..end]);
        i = end;
    }
    let mut s = String::from(PEM_BEGIN);
    s.push_str(newline);
    s.push_str(&chunks.join(newline));
    s.push_str(newline);
    s.push_str(PEM_END);
    s.push_str(newline);
    s
}

fn p256_algorithm_content() -> Vec<u8> {
    let ec_public = der(0x06, &hex_bytes("2a8648ce3d0201"));
    let prime256v1 = der(0x06, &hex_bytes("2a8648ce3d030107"));
    let mut content = ec_public;
    content.extend_from_slice(&prime256v1);
    content
}

fn hex_bytes(hex: &str) -> Vec<u8> {
    let clean: String = hex.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(clean.len() % 2 == 0);
    (0..clean.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&clean[i..i + 2], 16).unwrap())
        .collect()
}

fn synthetic_p8_with_private(priv_byte: u8, newline: &str) -> String {
    let p256_oid = der(0x06, &hex_bytes("2a8648ce3d030107"));
    let ec_public_oid = der(0x06, &hex_bytes("2a8648ce3d0201"));
    let mut alg_content = ec_public_oid;
    alg_content.extend_from_slice(&p256_oid);
    let algorithm = der(0x30, &alg_content);
    let mut uncompressed = vec![0x00, 0x04];
    uncompressed.extend(std::iter::repeat(0x22).take(64));
    let bit_string = der(0x03, &uncompressed);
    let public = der(0xA1, &bit_string);
    let mut ec_content = der(0x02, &[0x01]);
    ec_content.extend_from_slice(&der(0x04, &vec![priv_byte; 32]));
    ec_content.extend_from_slice(&der(0xA0, &p256_oid));
    ec_content.extend_from_slice(&public);
    let ec_key = der(0x30, &ec_content);
    let mut outer_content = der(0x02, &[0x00]);
    outer_content.extend_from_slice(&algorithm);
    outer_content.extend_from_slice(&der(0x04, &ec_key));
    pem_from_der(&der(0x30, &outer_content), newline)
}

fn synthetic_p8(newline: &str) -> String {
    synthetic_p8_with_private(0x11, newline)
}

fn write_key(dir: &tempfile::TempDir, name: &str, contents: &str) -> String {
    let path = dir.path().join(name);
    fs::write(&path, contents).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn constants_match_upstream() {
    assert_eq!(PEM_BEGIN, "-----BEGIN PRIVATE KEY-----");
    assert_eq!(PEM_END, "-----END PRIVATE KEY-----");
    assert_eq!(DEFAULT_TIMEOUT_SECONDS, 30.0);
    assert_eq!(
        p256_algorithm_content(),
        vec![
            0x06, 0x07, 0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01, 0x06, 0x08, 0x2a, 0x86,
            0x48, 0xce, 0x3d, 0x03, 0x01, 0x07
        ]
    );
}

#[test]
fn status_values_match_upstream() {
    assert_eq!(PreflightStatus::Ok.as_str(), "ok");
    assert_eq!(PreflightStatus::AuthFailed.as_str(), "auth_failed");
    assert_eq!(PreflightStatus::Transient.as_str(), "transient");
}

#[test]
fn validate_accepts_pkcs8_variants() {
    assert_eq!(validate_p8_pem(&synthetic_p8("\n")), None);
    assert_eq!(validate_p8_pem(&synthetic_p8("\r\n")), None);
    // Same layout, different key bytes: still a complete P-256 PrivateKeyInfo.
    assert_eq!(validate_p8_pem(&synthetic_p8_with_private(0x77, "\n")), None);
    // Leading preamble text does not rewrite the verdict: the envelope still parses.
    let with_preamble = format!("403\n{}", synthetic_p8("\n"));
    assert_eq!(validate_p8_pem(&with_preamble), None);
    // UTF-8 BOM prefix is stripped like utf-8-sig.
    let with_bom = format!("\u{FEFF}{}", synthetic_p8("\n"));
    assert_eq!(validate_p8_pem(&with_bom), None);
}

#[test]
fn validate_rejects_malformed_keys() {
    let good = synthetic_p8("\n");
    let mut lost_line: Vec<&str> = good.split('\n').collect();
    assert!(lost_line.len() > 3);
    lost_line.remove(2);
    let lost_joined = lost_line.join("\n");
    let p256_seq = der(0x30, &hex_bytes("06072a8648ce3d0201 06082a8648ce3d030107"));
    let mut fields = der(0x02, &[0x00]);
    fields.extend_from_slice(&p256_seq);
    fields.extend_from_slice(&der(0x04, &[0x00]));
    let wrong_alg = {
        let mut outer = der(0x02, &[0x00]);
        outer.extend_from_slice(&der(0x30, &[]));
        outer.extend_from_slice(&der(0x04, &[0x00]));
        pem_from_der(&der(0x30, &outer), "\n")
    };
    let int_third = {
        let mut outer = der(0x02, &[0x00]);
        outer.extend_from_slice(&p256_seq);
        outer.extend_from_slice(&der(0x02, &[0x00]));
        pem_from_der(&der(0x30, &outer), "\n")
    };
    // Well-formed PKCS#8 with a non-P-256 algorithm (RSA-style / P-384-style):
    // same envelope, different algorithm OID content.
    let non_p256 = {
        let other_alg = der(0x30, &der(0x06, &hex_bytes("2a864886f70d010101")));
        let mut outer = der(0x02, &[0x00]);
        outer.extend_from_slice(&other_alg);
        outer.extend_from_slice(&der(0x04, &[0x00; 32]));
        pem_from_der(&der(0x30, &outer), "\n")
    };
    let bads: Vec<String> = vec![
        pem_from_der(&[0x30], "\n"),
        lost_joined,
        non_p256.clone(),
        non_p256,
        wrong_alg,
        int_third,
        pem_from_der(&der(0x31, &fields), "\n"),
        pem_from_der(&[der(0x30, &fields), vec![0x00]].concat(), "\n"),
        pem_from_der(&der(0x30, &[fields[..fields.len() - 2], b"\x02\x00"].concat()), "\n"),
        String::new(),
        "   \n\t ".to_string(),
        "not-a-pem-key".to_string(),
        format!("{PEM_BEGIN}\n{PEM_END}\n"),
        format!("{PEM_END}\nabcd\n{PEM_BEGIN}\n"),
        format!(
            "-----BEGIN ENCRYPTED PRIVATE KEY-----\n{}\n-----END ENCRYPTED PRIVATE KEY-----\n",
            base64_encode(&[b'0'; 40])
        ),
        format!("{PEM_BEGIN}\n%%%not-valid-base64%%%\n{PEM_END}\n"),
        format!(
            "{PEM_BEGIN}\n{}\n{PEM_END}\n",
            base64_encode(b"not-der-sequence-payload-at-all-1234567890")
        ),
    ];
    assert_eq!(bads.len(), 17);
    for bad in &bads {
        assert!(validate_p8_pem(bad).is_some(), "expected rejection for {bad:?}");
    }
    // Spot-check messages keep the upstream wording.
    assert_eq!(
        validate_p8_pem(""),
        Some("App Store Connect .p8 key file is empty".to_string())
    );
    assert!(validate_p8_pem("not-a-pem-key")
        .unwrap()
        .contains("exactly one PKCS#8 PEM block"));
    assert!(validate_p8_pem(&format!("{PEM_BEGIN}\n{PEM_END}\n"))
        .unwrap()
        .contains("empty or inverted"));
    assert!(validate_p8_pem(&format!("{PEM_BEGIN}\n%%%not-valid-base64%%%\n{PEM_END}\n"))
        .unwrap()
        .contains("invalid base64"));
}

#[test]
fn der_and_p256_helpers_match_upstream_edges() {
    assert_eq!(der_element_for(&[0x30]), None);
    assert!(!is_p256_pkcs8(&[0x30]));
    assert!(!is_p256_pkcs8(&[]));
    // Trailing byte after the outer SEQUENCE breaks the exact-fill rule.
    let good_der = pem_body_to_der(&synthetic_p8("\n")).unwrap();
    let mut trailing = good_der.clone();
    trailing.push(0x00);
    assert!(!is_p256_pkcs8(&trailing));
    assert!(is_p256_pkcs8(&good_der));
}

fn der_element_for(der: &[u8]) -> Option<(u8, usize, usize)> {
    hermes_tools::check_macos_notary_auth::der_element(der, 0)
}

fn pem_body_to_der(pem: &str) -> Option<Vec<u8>> {
    let lines: Vec<&str> = pem
        .splitlines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    let begin = lines.iter().position(|l| *l == PEM_BEGIN)?;
    let end = lines.iter().position(|l| *l == PEM_END)?;
    let joined: String = lines[begin + 1..end].concat();
    // Reuse the module's strict decoder indirectly: a valid PEM must validate.
    assert!(validate_p8_pem(pem).is_none());
    // Minimal local decode for the trailing-byte test.
    let bytes = joined.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let mut vals = [0u8; 4];
        for j in 0..4 {
            let b = bytes[i + j];
            vals[j] = match b {
                b'A'..=b'Z' => b - b'A',
                b'a'..=b'z' => b - b'a' + 26,
                b'0'..=b'9' => b - b'0' + 52,
                b'+' => 62,
                b'/' => 63,
                b'=' => 0,
                _ => return None,
            };
        }
        let triple =
            ((vals[0] as u32) << 18) | ((vals[1] as u32) << 12) | ((vals[2] as u32) << 6) | (vals[3] as u32);
        out.push(((triple >> 16) & 0xFF) as u8);
        if bytes[i + 2] != b'=' {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if bytes[i + 3] != b'=' {
            out.push((triple & 0xFF) as u8);
        }
        i += 4;
    }
    Some(out)
}

#[test]
fn classify_distinguishes_auth_from_transient() {
    let cases: &[(&str, PreflightStatus)] = &[
        (
            "Error: HTTP status code: 401. Unauthenticated. Ensure that all authentication arguments are correct.",
            PreflightStatus::AuthFailed,
        ),
        (
            "Error: HTTP status code: 401. Invalid credentials. Username or password is incorrect.",
            PreflightStatus::AuthFailed,
        ),
        (
            "Error: HTTP status code: 403.\nA required agreement is missing or has expired.\nEnsure your team has signed the necessary legal agreements and that they are not expired.",
            PreflightStatus::AuthFailed,
        ),
        ("Error: HTTP status code: 403. Forbidden.", PreflightStatus::AuthFailed),
        ("Error: HTTPError(statusCode: Optional(401), error: unauthorized)", PreflightStatus::AuthFailed),
        ("Error: HTTPError(statusCode: Optional(403), error: forbidden)", PreflightStatus::AuthFailed),
        ("Error: The value 'not-a-uuid' is invalid for '--issuer <issuer>'", PreflightStatus::AuthFailed),
        ("Error: Invalid option: ***", PreflightStatus::AuthFailed),
        ("Error: Failed to parse private key (CryptoKit.CryptoKitError error 1.)", PreflightStatus::AuthFailed),
        (
            "Error: HTTP status code: 500.\nInternal server error.\nError communicating with authentication service.\nPlease try again at a later time.",
            PreflightStatus::Transient,
        ),
        ("Error: HTTP status code: 500. Unauthenticated.", PreflightStatus::Transient),
        ("Error: HTTP status code: 502. Bad Gateway.", PreflightStatus::Transient),
        ("Error: HTTP status code: 503. Service Unavailable.", PreflightStatus::Transient),
        ("Error: HTTP status code: 504. Gateway Timeout.", PreflightStatus::Transient),
        ("Error: HTTP status code: 429. Too Many Requests.", PreflightStatus::Transient),
        (
            "Error: HTTPError(statusCode: nil, error: Error Domain=NSURLErrorDomain Code=-1001 \"The request timed out.\")",
            PreflightStatus::Transient,
        ),
        ("Error Domain=NSURLErrorDomain Code=-1005 \"The network connection was lost.\"", PreflightStatus::Transient),
        ("Error Domain=NSURLErrorDomain Code=-1009 \"The Internet connection appears to be offline.\"", PreflightStatus::Transient),
        ("Error Domain=NSURLErrorDomain Code=-1005 \"The network connection was lost.\" Invalid credentials.", PreflightStatus::Transient),
        ("xcrun: error: unexpected transient portal hiccup", PreflightStatus::Transient),
    ];
    assert_eq!(cases.len(), 20);
    for (output, expected) in cases {
        let (status, reason) = classify_notarytool_failure(output);
        assert_eq!(&status, expected, "output: {output}");
        assert!(!reason.is_empty());
    }
    // Exact wording for the two credential rejections.
    let (_, msg401) = classify_notarytool_failure("Error: HTTP status code: 401. Unauthenticated.");
    assert!(msg401.contains("HTTP 401 Unauthenticated"));
    let (_, msg403) = classify_notarytool_failure("Error: HTTP status code: 403. Forbidden.");
    assert!(msg403.contains("HTTP 403 Forbidden"));
    let (_, msg500) = classify_notarytool_failure("Error: HTTP status code: 500. boom");
    assert!(msg500.contains("transient HTTP 500"));
    // 5xx wins over auth-sounding text in the same output.
    let (status, _) = classify_notarytool_failure("Error: HTTP status code: 500. Unauthenticated.");
    assert_eq!(status, PreflightStatus::Transient);
}

#[test]
fn success_message_counts_history() {
    assert_eq!(
        success_message(r#"{"history": [{"id": "a"}, {"id": "b"}], "message": "ok"}"#),
        "App Store Connect credentials verified via notarytool history (2 submissions visible)."
    );
    assert_eq!(
        success_message(r#"{"history": [{"id": "1"}]}"#),
        "App Store Connect credentials verified via notarytool history (1 submissions visible)."
    );
    assert_eq!(
        success_message("not json"),
        "App Store Connect credentials verified via notarytool history."
    );
    assert_eq!(
        success_message(r#"{"history": "nope"}"#),
        "App Store Connect credentials verified via notarytool history."
    );
    assert_eq!(
        success_message(r#"[1, 2]"#),
        "App Store Connect credentials verified via notarytool history."
    );
}

#[test]
fn check_reports_missing_inputs_without_running() {
    let mut called = false;
    let runner = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        called = true;
        Ok(ProcOutput { code: 0, stdout: String::new(), stderr: String::new() })
    };
    let result = check_notary_auth("", "", "", 30.0, Some(&runner));
    assert_eq!(result.status, PreflightStatus::AuthFailed);
    assert!(result.message.contains("APPLE_API_KEY"));
    assert!(result.message.contains("APPLE_API_KEY_ID"));
    assert!(result.message.contains("APPLE_API_ISSUER"));
    assert!(!called);
    let result = check_notary_auth("  ", "id", "issuer", 30.0, Some(&runner));
    assert_eq!(result.status, PreflightStatus::AuthFailed);
    assert!(!called);
}

#[test]
fn check_success_argv_and_history_count() {
    let dir = tempfile::tempdir().unwrap();
    let pem = synthetic_p8("\n");
    let key_file = write_key(&dir, "apple-api-key.p8", &pem);
    let key_id = "FAKEKEY999";
    let issuer = "11111111-2222-3333-4444-555555555555";
    // Borrow dance: capture via cell by re-running with a recording closure.
    let seen_cell = std::cell::RefCell::new(Vec::new());
    let recording = |argv: &[String], timeout: f64| -> Result<ProcOutput, RunnerError> {
        seen_cell.borrow_mut().push((argv.to_vec(), timeout));
        Ok(ProcOutput {
            code: 0,
            stdout: "{\"history\": [{\"id\": \"a\"}, {\"id\": \"b\"}], \"message\": \"ok\"}".to_string(),
            stderr: String::new(),
        })
    };
    let ok = check_notary_auth(&key_file, key_id, issuer, 12.0, Some(&recording));
    assert_eq!(ok.status, PreflightStatus::Ok);
    assert!(ok.message.contains('2'));
    let calls = seen_cell.borrow();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        calls[0].0,
        vec![
            "xcrun".to_string(),
            "notarytool".to_string(),
            "history".to_string(),
            "--key".to_string(),
            key_file.clone(),
            "--key-id".to_string(),
            key_id.to_string(),
            "--issuer".to_string(),
            issuer.to_string(),
            "--output-format".to_string(),
            "json".to_string(),
        ]
    );
    assert_eq!(calls[0].1, 12.0);
}

#[test]
fn check_redacts_secrets_and_handles_runner_modes() {
    let dir = tempfile::tempdir().unwrap();
    let pem = synthetic_p8("\n");
    let key_file = write_key(&dir, "apple-api-key.p8", &pem);
    let key_id = "FAKEKEY999";
    let issuer = "11111111-2222-3333-4444-555555555555";

    let leaking = |argv: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Ok(ProcOutput {
            code: 1,
            stdout: String::new(),
            stderr: format!(
                "Error: HTTP status code: 401. Unauthenticated. key-id={key_id} issuer={issuer}\n{pem}"
            ),
        })
    };
    let failed = check_notary_auth(&key_file, key_id, issuer, 30.0, Some(&leaking));
    assert_eq!(failed.status, PreflightStatus::AuthFailed);
    let combined = format!("{}\n{}", failed.message, failed.detail);
    assert!(!combined.contains(key_id));
    assert!(!combined.contains(issuer));
    assert!(!combined.contains(PEM_BEGIN));

    // Key material echoed without markers, rewrapped, on either stream.
    let body: String = pem.splitlines().skip(1).take_while(|l| !l.starts_with("-----")).collect::<Vec<_>>().join("");
    let rewrapped: Vec<String> = (0..body.len())
        .step_by(40)
        .map(|i| body[i..(i + 40).min(body.len())].to_string())
        .collect();
    for code in [401, 500] {
        for stream in ["stdout", "stderr"] {
            let expected = if code == 401 {
                PreflightStatus::AuthFailed
            } else {
                PreflightStatus::Transient
            };
            let output = format!("Error: HTTP status code: {code}.\nkey:\n{}", rewrapped.join("\n"));
            let echo = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
                Ok(ProcOutput {
                    code: 1,
                    stdout: if stream == "stdout" { output.clone() } else { String::new() },
                    stderr: if stream == "stderr" { output.clone() } else { String::new() },
                })
            };
            let echoed = check_notary_auth(&key_file, key_id, issuer, 30.0, Some(&echo));
            assert_eq!(echoed.status, expected, "code {code} stream {stream}");
            let text = format!("{}\n{}", echoed.message, echoed.detail);
            assert!(
                rewrapped.iter().all(|chunk| !text.contains(chunk)),
                "key material from {stream} reached the log on HTTP {code}"
            );
        }
    }

    // Preamble in the key file cannot rewrite the verdict.
    let preamble = format!("403\n{pem}");
    let preamble_file = write_key(&dir, "preamble.p8", &preamble);
    let forbidden = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Ok(ProcOutput {
            code: 1,
            stdout: String::new(),
            stderr: "Error: HTTP status code: 403. Forbidden.".to_string(),
        })
    };
    let res = check_notary_auth(&preamble_file, key_id, issuer, 30.0, Some(&forbidden));
    assert_eq!(res.status, PreflightStatus::AuthFailed);

    let timeout_runner = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Err(RunnerError::Timeout)
    };
    let timed_out = check_notary_auth(&key_file, key_id, issuer, 5.0, Some(&timeout_runner));
    assert_eq!(timed_out.status, PreflightStatus::Transient);
    assert!(timed_out.message.contains("timed out after 5s"));

    let missing_tool = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Err(RunnerError::Io("FileNotFoundError".to_string()))
    };
    let missing = check_notary_auth(&key_file, key_id, issuer, 30.0, Some(&missing_tool));
    assert_eq!(missing.status, PreflightStatus::Transient);
    assert!(missing.message.contains("FileNotFoundError"));

    // Invalid PEM and absent files never invoke the runner.
    let bad_file = write_key(&dir, "bad.p8", "not a pem");
    let mut called = false;
    let must_not_run = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        called = true;
        Ok(ProcOutput { code: 0, stdout: String::new(), stderr: String::new() })
    };
    let bad = check_notary_auth(&bad_file, key_id, issuer, 30.0, Some(&must_not_run));
    assert_eq!(bad.status, PreflightStatus::AuthFailed);
    assert!(!called);
    let absent = format!("{}/missing.p8", dir.path().to_string_lossy());
    let absent_res = check_notary_auth(&absent, key_id, issuer, 30.0, Some(&must_not_run));
    assert_eq!(absent_res.status, PreflightStatus::AuthFailed);
    assert!(!called);
}

#[test]
fn cli_parsing_and_rendering_match_upstream() {
    assert_eq!(format_timeout(30.0), "30");
    assert_eq!(format_timeout(12.0), "12");
    let env: HashMap<String, String> = HashMap::new();
    let args = parse_cli_args(
        &["--key".to_string(), "k".to_string(), "--key-id=id".to_string(), "--issuer".to_string(), "iss".to_string()],
        &env,
    )
    .unwrap();
    assert_eq!(args.key, "k");
    assert_eq!(args.key_id, "id");
    assert_eq!(args.issuer, "iss");
    assert_eq!(args.timeout, DEFAULT_TIMEOUT_SECONDS);
    let with_env: HashMap<String, String> = [
        ("APPLE_API_KEY".to_string(), "ek".to_string()),
        ("APPLE_API_KEY_ID".to_string(), "eid".to_string()),
        ("APPLE_API_ISSUER".to_string(), "eiss".to_string()),
    ]
    .into_iter()
    .collect();
    let from_env = parse_cli_args(&[], &with_env).unwrap();
    assert_eq!(from_env.key, "ek");
    assert_eq!(from_env.timeout, 30.0);
    assert!(parse_cli_args(&["--timeout=abc".to_string()], &env).is_err());

    // Rendering routes messages exactly like upstream main.
    let ok_text = render_result(&hermes_tools::check_macos_notary_auth::PreflightResult {
        status: PreflightStatus::Ok,
        message: "done".to_string(),
        detail: String::new(),
    });
    assert_eq!(ok_text, ("[notary-preflight] done\n".to_string(), String::new(), 0));
    let transient = render_result(&hermes_tools::check_macos_notary_auth::PreflightResult {
        status: PreflightStatus::Transient,
        message: "warn".to_string(),
        detail: "detail".to_string(),
    });
    assert_eq!(transient.2, 0);
    assert!(transient.0.contains("::warning::warn"));
    assert!(transient.0.contains("detail"));
    assert!(transient.1.is_empty());
    let auth = render_result(&hermes_tools::check_macos_notary_auth::PreflightResult {
        status: PreflightStatus::AuthFailed,
        message: "bad".to_string(),
        detail: "why".to_string(),
    });
    assert_eq!(auth.2, 1);
    assert!(auth.0.contains("::error::bad"));
    assert!(auth.1.contains("why"));

    // End to end through main_with_args with an injected runner.
    let dir = tempfile::tempdir().unwrap();
    let key_file = write_key(&dir, "k.p8", &synthetic_p8("\n"));
    let ok_runner = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Ok(ProcOutput {
            code: 0,
            stdout: "{\"history\": []}".to_string(),
            stderr: String::new(),
        })
    };
    let argv = vec![
        "--key".to_string(),
        key_file.clone(),
        "--key-id".to_string(),
        "K".to_string(),
        "--issuer".to_string(),
        "I".to_string(),
    ];
    let (out, err, code) = main_with_args(&argv, &HashMap::new(), Some(&ok_runner));
    assert_eq!(code, 0);
    assert!(out.contains("[notary-preflight]"));
    assert!(err.is_empty());

    let fail_runner = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Ok(ProcOutput {
            code: 1,
            stdout: String::new(),
            stderr: "Error: HTTP status code: 401. Unauthenticated.".to_string(),
        })
    };
    let (out, _, code) = main_with_args(&argv, &HashMap::new(), Some(&fail_runner));
    assert_eq!(code, 1);
    assert!(out.contains("::error::"));
    assert!(out.contains("HTTP 401"));

    let transient_runner = |_: &[String], _: f64| -> Result<ProcOutput, RunnerError> {
        Ok(ProcOutput {
            code: 1,
            stdout: String::new(),
            stderr: "Error: HTTP status code: 500. boom".to_string(),
        })
    };
    let (out, _, code) = main_with_args(&argv, &HashMap::new(), Some(&transient_runner));
    assert_eq!(code, 0);
    assert!(out.contains("::warning::"));
}
