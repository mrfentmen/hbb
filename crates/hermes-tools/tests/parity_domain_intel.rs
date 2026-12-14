//! Parity oracles for `optional-skills/research/domain-intel/scripts/domain_intel.py`
//! @ a6d60ed (skill `domain-intel` 1.0.0).
//!
//! Upstream ships no test suite for this script (scripts dir holds only
//! `domain_intel.py`), so every test below is derived directly from the script
//! source: same inputs, same outputs, same edge cases (expired-cert filtering,
//! wildcard-last sort, OpenSSL date paddings, exact expiry strings with em
//! dashes, WHOIS server choice and `{"error"}` shapes, verdict matrix order).
//!
//! Live transports (crt.sh HTTPS, TLS handshake, WHOIS TCP/43, DoH, system
//! DNS) are not exercised here: they need the network. They are covered
//! through the pure seams (`select_subdomains`, `ssl_report`,
//! `parse_whois`, `bulk_check_with`, …); executable checks deferred to CI.

use chrono::{DateTime, TimeZone, Utc};
use hermes_tools::domain_intel::{
    availability_verdict, bulk_check_with, check_ssl, dns_records, expiry_status, fetch_peer_cert,
    flatten_rdns, parse_cli, parse_doh_answers, parse_openssl_date, parse_whois, percent_encode,
    render_json, resolve_local, run_one_domain, select_subdomains, ssl_report, whois_lookup,
    whois_server_for, CliCommand, CrtRecord, DomainIntelError, PeerCert, COMMANDS,
    DEFAULT_BULK_CHECKS, DEFAULT_DNS_TYPES, MAX_BULK_DOMAINS, WHOIS_SERVERS,
};
use serde_json::{json, Value};

fn utc(y: i32, mo: u32, d: u32) -> DateTime<Utc> {
    Utc.with_ymd_and_hms(y, mo, d, 0, 0, 0).unwrap()
}

fn fixture_cert() -> PeerCert {
    PeerCert {
        subject: vec![
            ("CN".to_string(), "old.example.com".to_string()),
            ("CN".to_string(), "example.com".to_string()),
            ("O".to_string(), "Example".to_string()),
        ],
        issuer: vec![
            ("CN".to_string(), "Test CA".to_string()),
            ("O".to_string(), "Test Org".to_string()),
        ],
        san: vec![
            ("DNS".to_string(), "example.com".to_string()),
            ("DNS".to_string(), "www.example.com".to_string()),
        ],
        not_before: "Jun  9 00:00:00 2025 GMT".to_string(),
        not_after: "Jun  9 00:00:00 2027 GMT".to_string(),
        tls_version: Some("TLSv1.3".to_string()),
        cipher_suite: Some("TLS_AES_256_GCM_SHA384".to_string()),
        serial_number: "01AB".to_string(),
    }
}

// ─── percent_encode ────────────────────────────────────────────────────

#[test]
fn plain_domain_passes_through() {
    assert_eq!(percent_encode("example.com"), "example.com");
}

#[test]
fn space_is_encoded() {
    assert_eq!(percent_encode("a b"), "a%20b");
}

// ─── select_subdomains ───────────────────────────────────────────────

fn crt(name_value: &str, not_after: &str) -> CrtRecord {
    CrtRecord {
        name_value: name_value.to_string(),
        issuer_name: "Test CA".to_string(),
        not_after: not_after.to_string(),
    }
}

#[test]
fn expired_entries_dropped_by_default() {
    let records = vec![
        crt("old.example.com", "2020-01-01T00:00:00"),
        crt("new.example.com", "2030-01-01T00:00:00"),
        crt("nodate.example.com", ""),
        crt("garbage.example.com", "not-a-date"),
    ];
    let out = select_subdomains("example.com", &records, false, 200, utc(2025, 6, 1));
    let names: Vec<&str> = out["subdomains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["subdomain"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec![
            "garbage.example.com",
            "new.example.com",
            "nodate.example.com"
        ]
    );
    assert_eq!(out["count"], 3);
    assert_eq!(out["domain"], "example.com");
}

#[test]
fn include_expired_keeps_everything() {
    let records = vec![crt("old.example.com", "2020-01-01T00:00:00")];
    let out = select_subdomains("example.com", &records, true, 200, utc(2025, 6, 1));
    assert_eq!(out["count"], 1);
}

#[test]
fn names_deduped_case_insensitive_and_wildcards_last() {
    let records = vec![
        crt("*.example.com\nB.example.com", "2030-01-01T00:00:00"),
        crt("b.EXAMPLE.com\n a.example.com ", "2030-01-01T00:00:00"),
    ];
    let out = select_subdomains("example.com", &records, false, 200, utc(2025, 6, 1));
    let names: Vec<&str> = out["subdomains"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["subdomain"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        vec!["a.example.com", "b.example.com", "*.example.com"]
    );
    assert_eq!(out["count"], 3);
}

#[test]
fn limit_truncates_but_count_is_min() {
    let records = vec![
        crt("a.example.com", "2030-01-01T00:00:00"),
        crt("b.example.com", "2030-01-01T00:00:00"),
        crt("c.example.com", "2030-01-01T00:00:00"),
    ];
    let out = select_subdomains("example.com", &records, false, 2, utc(2025, 6, 1));
    assert_eq!(out["count"], 2);
    assert_eq!(out["subdomains"].as_array().unwrap().len(), 2);
}

// ─── parse_openssl_date ────────────────────────────────────────────

#[test]
fn openssl_both_day_paddings_parse_equal() {
    let a = parse_openssl_date("Jun 09 12:00:00 2025 GMT").unwrap();
    let b = parse_openssl_date("Jun  9 12:00:00 2025 GMT").unwrap();
    assert_eq!(a, b);
    assert_eq!(a, utc(2025, 6, 9) + chrono::Duration::hours(12));
}

#[test]
fn openssl_bad_input_is_none() {
    assert_eq!(parse_openssl_date("not a date"), None);
    assert_eq!(parse_openssl_date("Jun 09 12:00:00 2025 EST"), None);
    assert_eq!(parse_openssl_date(""), None);
}

// ─── expiry_status ─────────────────────────────────────────────────

#[test]
fn expiry_thresholds_match_upstream_strings() {
    assert_eq!(expiry_status(None), (false, "unknown".to_string()));
    assert_eq!(
        expiry_status(Some(-5)),
        (true, "EXPIRED (5 days ago)".to_string())
    );
    assert_eq!(
        expiry_status(Some(0)),
        (false, "CRITICAL — 0 day(s) left".to_string())
    );
    assert_eq!(
        expiry_status(Some(14)),
        (false, "CRITICAL — 14 day(s) left".to_string())
    );
    assert_eq!(
        expiry_status(Some(15)),
        (false, "WARNING — 15 day(s) left".to_string())
    );
    assert_eq!(
        expiry_status(Some(30)),
        (false, "WARNING — 30 day(s) left".to_string())
    );
    assert_eq!(
        expiry_status(Some(31)),
        (false, "OK — 31 day(s) remaining".to_string())
    );
}

// ─── flatten_rdns / ssl_report ─────────────────────────────────────

#[test]
fn flat_later_pairs_win() {
    let v = flatten_rdns(&[
        ("CN".to_string(), "old".to_string()),
        ("CN".to_string(), "new".to_string()),
    ]);
    assert_eq!(v, json!({"CN": "new"}));
}

#[test]
fn ssl_report_shape_is_key_for_key() {
    let out = ssl_report("example.com", 443, &fixture_cert(), None, utc(2025, 6, 1));
    assert_eq!(out["host"], "example.com");
    assert_eq!(out["port"], 443);
    assert_eq!(out["subject"], json!({"CN": "example.com", "O": "Example"}));
    assert_eq!(out["issuer"], json!({"CN": "Test CA", "O": "Test Org"}));
    assert_eq!(
        out["subject_alt_names"],
        json!(["DNS:example.com", "DNS:www.example.com"])
    );
    assert_eq!(out["not_before"], "2025-06-09T00:00:00+00:00");
    assert_eq!(out["not_after"], "2027-06-09T00:00:00+00:00");
    assert_eq!(out["days_remaining"], 738);
    assert_eq!(out["is_expired"], false);
    assert_eq!(out["expiry_status"], "OK — 738 day(s) remaining");
    assert_eq!(out["tls_version"], "TLSv1.3");
    assert_eq!(out["cipher_suite"], "TLS_AES_256_GCM_SHA384");
    assert_eq!(out["serial_number"], "01AB");
    assert_eq!(out["verification_warning"], Value::Null);
}

#[test]
fn ssl_report_warning_and_missing_fields() {
    let mut cert = fixture_cert();
    cert.tls_version = None;
    cert.cipher_suite = None;
    cert.not_after = "garbage".to_string();
    let out = ssl_report(
        "example.com",
        8443,
        &cert,
        Some("self-signed"),
        utc(2025, 6, 1),
    );
    assert_eq!(out["days_remaining"], Value::Null);
    assert_eq!(out["is_expired"], false);
    assert_eq!(out["expiry_status"], "unknown");
    assert_eq!(out["not_after"], "");
    assert_eq!(out["tls_version"], Value::Null);
    assert_eq!(out["cipher_suite"], Value::Null);
    assert_eq!(out["verification_warning"], "self-signed");
}

#[test]
fn tls_transport_reports_typed_unavailable() {
    let err = fetch_peer_cert("example.com", 443, std::time::Duration::from_secs(1)).unwrap_err();
    assert!(matches!(err, DomainIntelError::TlsUnavailable(_)));
    let err = check_ssl("example.com", 443, std::time::Duration::from_secs(1)).unwrap_err();
    assert!(matches!(err, DomainIntelError::TlsUnavailable(_)));
}

// ─── WHOIS ─────────────────────────────────────────────────────────

#[test]
fn whois_table_has_sixty_entries() {
    assert_eq!(WHOIS_SERVERS.len(), 60);
    let get = |tld: &str| {
        WHOIS_SERVERS
            .iter()
            .find(|(t, _)| *t == tld)
            .map(|(_, s)| *s)
    };
    assert_eq!(get("com"), Some("whois.verisign-grs.com"));
    assert_eq!(get("co.uk"), Some("whois.nic.uk"));
    assert_eq!(get("games"), Some("whois.nic.games"));
}

#[test]
fn two_part_tld_wins_over_one_part() {
    assert_eq!(whois_server_for("example.co.uk"), Some("whois.nic.uk"));
    assert_eq!(whois_server_for("example.co"), Some("whois.nic.co"));
    assert_eq!(
        whois_server_for("example.com"),
        Some("whois.verisign-grs.com")
    );
    assert_eq!(whois_server_for("example.zzz"), None);
}

#[test]
fn whois_lookup_unknown_tld_returns_error_shape() {
    assert_eq!(
        whois_lookup("example.zzz"),
        json!({"error": "No WHOIS server for .zzz"})
    );
}

const WHOIS_FIXTURE: &str = "Domain Name: EXAMPLE.COM\r\n\
Registrar: Example Registrar, Inc.\r\n\
Creation Date: 2020-01-15T00:00:00Z\r\n\
Registry Expiry Date: 2030-01-15T00:00:00Z\r\n\
Updated Date: 2024-05-01 12:00:00\r\n\
Name Server: NS1.EXAMPLE.COM\r\n\
Name Server: ns1.example.com\r\n\
nserver: ns2.example.com\r\n\
Domain Status: clientTransferProhibited\r\n\
Domain Status: CLIENTTRANSFERPROHIBITED\r\n\
DNSSEC: unsigned\r\n";

#[test]
fn parse_whois_pins_fields_dates_and_math() {
    let now = utc(2025, 6, 1);
    let out = parse_whois("example.com", "whois.verisign-grs.com", WHOIS_FIXTURE, now);
    assert_eq!(out["domain"], "example.com");
    assert_eq!(out["whois_server"], "whois.verisign-grs.com");
    assert_eq!(out["registrar"], "Example Registrar, Inc.");
    assert_eq!(out["creation_date"], "2020-01-15T00:00:00+00:00");
    assert_eq!(out["updated_date"], "2024-05-01T12:00:00+00:00");
    assert_eq!(out["expiration_date"], "2030-01-15T00:00:00+00:00");
    let expected_days = (utc(2030, 1, 15) - now).num_days();
    assert_eq!(out["expiration_days_remaining"], expected_days);
    assert_eq!(out["is_expired"], false);
    assert_eq!(
        out["name_servers"],
        json!(["ns1.example.com", "ns2.example.com"])
    );
    assert_eq!(out["status"], json!(["clienttransferprohibited"]));
    assert_eq!(out["dnssec"], "unsigned");
}

#[test]
fn parse_whois_expired_sets_flag() {
    let raw = "Registrar: X\r\nRegistry Expiry Date: 2020-01-15T00:00:00Z\r\n";
    let out = parse_whois("example.com", "s", raw, utc(2025, 6, 1));
    assert_eq!(out["is_expired"], true);
    assert!(out["expiration_days_remaining"].as_i64().unwrap() < 0);
}

// ─── DNS ───────────────────────────────────────────────────────────

#[test]
fn doh_answers_strip_dots_and_skip_empty() {
    let body = json!({
        "Answer": [
            {"name": "example.com.", "type": 15, "data": "mail.example.com."},
            {"name": "example.com.", "type": 15, "data": ""},
            {"name": "example.com.", "type": 15},
            {"name": "example.com.", "type": 2, "data": "ns1.example.com."},
        ]
    });
    assert_eq!(
        parse_doh_answers(&body),
        vec!["mail.example.com", "ns1.example.com"]
    );
    assert_eq!(parse_doh_answers(&json!({})), Vec::<String>::new());
}

#[test]
fn default_dns_types_constant() {
    assert_eq!(
        DEFAULT_DNS_TYPES,
        &["A", "AAAA", "MX", "NS", "TXT", "CNAME"]
    );
}

#[test]
fn dns_records_explicit_type_offline() {
    // `.invalid` never resolves (RFC 2606): deterministic `[]` with no network.
    let out = dns_records("no-such-host.invalid", Some(&["A"]));
    assert_eq!(out["domain"], "no-such-host.invalid");
    assert_eq!(out["records"], json!({"A": []}));
}

#[test]
fn localhost_resolves_without_network() {
    let v4 = resolve_local("localhost", false);
    assert!(v4.contains(&"127.0.0.1".to_string()), "got {v4:?}");
    assert_eq!(
        resolve_local("no-such-host.invalid", false),
        Vec::<String>::new()
    );
}

// ─── availability verdict ──────────────────────────────────────────

#[test]
fn verdict_matrix_matches_branch_order() {
    assert_eq!(
        availability_verdict(false, Some(true), false),
        ("LIKELY AVAILABLE", "high")
    );
    // dns_exists beats a free WHOIS signal (upstream checks branch 2 next).
    assert_eq!(
        availability_verdict(true, Some(true), false),
        ("REGISTERED / IN USE", "high")
    );
    assert_eq!(
        availability_verdict(false, Some(false), false),
        ("REGISTERED / IN USE", "high")
    );
    assert_eq!(
        availability_verdict(true, None, false),
        ("REGISTERED / IN USE", "high")
    );
    assert_eq!(
        availability_verdict(false, None, true),
        ("REGISTERED / IN USE", "high")
    );
    assert_eq!(
        availability_verdict(false, None, false),
        ("POSSIBLY AVAILABLE", "medium")
    );
}

// ─── bulk ──────────────────────────────────────────────────────────

fn fake_runner(domain: &str, check: &str) -> Result<Value, DomainIntelError> {
    if check == "whois" {
        return Err(DomainIntelError::Network("boom".to_string()));
    }
    Ok(json!({"domain": domain, "check": check}))
}

#[test]
fn bulk_defaults_unknown_skipped_errors_caught() {
    let out = bulk_check_with(&["a.com", "b.com"], None, 5, &fake_runner);
    assert_eq!(out["total"], 2);
    assert_eq!(out["checks"], json!(DEFAULT_BULK_CHECKS));
    for entry in out["results"].as_array().unwrap() {
        assert_eq!(entry["ssl"]["check"], "ssl");
        assert_eq!(entry["whois"], json!({"error": "network error: boom"}));
        assert_eq!(entry["dns"]["check"], "dns");
    }
}

#[test]
fn bulk_caps_domains_and_skips_unknown_checks() {
    let domains: Vec<String> = (0..25).map(|i| format!("d{i}.com")).collect();
    let refs: Vec<&str> = domains.iter().map(String::as_str).collect();
    let out = bulk_check_with(&refs, Some(&["bogus", "dns"]), 50, &fake_runner);
    assert_eq!(out["total"], MAX_BULK_DOMAINS);
    for entry in out["results"].as_array().unwrap() {
        assert!(entry.get("bogus").is_none());
        assert!(entry.get("dns").is_some());
    }
}

#[test]
fn bulk_empty_domains() {
    let out = bulk_check_with(&[], None, 5, &fake_runner);
    assert_eq!(
        out,
        json!({"total": 0, "checks": DEFAULT_BULK_CHECKS, "results": []})
    );
}

#[test]
fn run_one_domain_skips_unknown() {
    let out = run_one_domain("a.com", &["bogus"], &fake_runner);
    assert_eq!(out, json!({"domain": "a.com"}));
}

// ─── CLI ───────────────────────────────────────────────────────────

#[test]
fn cli_needs_two_args() {
    let err = parse_cli(&["ssl"]).unwrap_err();
    assert!(err.to_string().contains("Usage:"));
    assert!(parse_cli(&[]).is_err());
}

#[test]
fn cli_unknown_command_lists_available() {
    let err = parse_cli(&["frobnicate", "x.com"]).unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("Unknown command: frobnicate"));
    assert!(msg.contains("Available:"));
    for c in COMMANDS {
        assert!(msg.contains(c), "missing {c}");
    }
    assert!(msg.contains("bulk"));
}

#[test]
fn cli_single_and_bulk_shapes() {
    assert_eq!(
        parse_cli(&["SSL", "Example.COM"]).unwrap(),
        CliCommand::Single {
            command: "ssl".to_string(),
            target: "Example.COM".to_string(),
        }
    );
    assert_eq!(
        parse_cli(&["bulk", "a.com", "--checks", "ssl,dns", "b.com"]).unwrap(),
        CliCommand::Bulk {
            domains: vec!["a.com".to_string(), "b.com".to_string()],
            checks: Some(vec!["ssl".to_string(), "dns".to_string()]),
        }
    );
    assert_eq!(
        parse_cli(&["bulk", "a.com"]).unwrap(),
        CliCommand::Bulk {
            domains: vec!["a.com".to_string()],
            checks: None,
        }
    );
}

#[test]
fn render_json_round_trips() {
    let v = json!({"domain": "a.com", "count": 1});
    let back: Value = serde_json::from_str(&render_json(&v)).unwrap();
    assert_eq!(back, v);
}

// ─── misc ──────────────────────────────────────────────────────────

#[test]
fn command_and_default_consts() {
    assert_eq!(
        COMMANDS,
        &["subdomains", "ssl", "whois", "dns", "available"]
    );
    assert_eq!(DEFAULT_BULK_CHECKS, &["ssl", "whois", "dns"]);
}
