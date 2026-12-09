//! Parity tests for `terminal_backends.docker_egress` @ a6d60ed.
//!
//! Upstream contracts covered: proxy route args and sentinel-only NODE_OPTIONS,
//! fail-closed degradation, the stable SHA-256 reuse fingerprint, pflag env
//! flag parsing, all three collision guards, and append-merge of NODE_OPTIONS.
//! Config/status/mappings are supplied as typed values (the loader and
//! iron-proxy backend live in other lanes); no network or live service is used.

use std::collections::{BTreeMap, BTreeSet};

use hermes_tools::docker_egress::{
    check_docker_env_collisions, check_extra_args_collisions, check_forward_env_collisions,
    critical_egress_env_names, egress_proxy_args_for_docker, egress_reuse_fingerprint,
    enforce_on_docker, env_flag_value, extra_args_egress_collisions, merge_egress_env,
    EgressProxyArgs, EnvFlagKind, ProxyConfig, ProxyMapping, ProxyStatus, CONTAINER_CA,
    NODE_OPTIONS_SENTINEL,
};
use sha2::{Digest, Sha256};

fn mapping(name: &str, token: &str, aliases: &[&str]) -> ProxyMapping {
    ProxyMapping {
        real_env_name: name.to_owned(),
        proxy_token: token.to_owned(),
        alias_env_names: aliases.iter().map(|alias| (*alias).to_owned()).collect(),
    }
}

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
        .collect()
}

fn names(values: &[&str]) -> BTreeSet<String> {
    values.iter().map(|value| (*value).to_owned()).collect()
}

#[test]
fn proxy_args_build_route_with_sentinel_and_no_raw_node_options() {
    let dir = tempfile::tempdir().unwrap();
    let ca = dir.path().join("ca.crt");
    std::fs::write(&ca, "fake-ca").unwrap();
    let status = ProxyStatus {
        configured: true,
        pid: 4242,
        listening: true,
        tunnel_port: 9090,
        ca_cert_path: Some(ca.clone()),
    };
    let mappings = vec![mapping("OPENROUTER_API_KEY", "proxy-token", &["OR_KEY"])];

    let args =
        egress_proxy_args_for_docker(Some(&ProxyConfig::new(true, true)), &status, &mappings)
            .unwrap();

    assert_eq!(
        args.volume_args,
        vec![
            "-v".to_owned(),
            format!("{}:{CONTAINER_CA}:ro", ca.display())
        ]
    );
    assert_eq!(
        args.host_args,
        vec![
            "--add-host".to_owned(),
            "host.docker.internal:host-gateway".to_owned()
        ]
    );
    assert_eq!(
        args.env_overrides.get("HTTPS_PROXY").map(String::as_str),
        Some("http://host.docker.internal:9090")
    );
    assert_eq!(
        args.env_overrides.get("https_proxy").map(String::as_str),
        Some("http://host.docker.internal:9090")
    );
    assert_eq!(
        args.env_overrides.get("HTTP_PROXY").map(String::as_str),
        Some("http://host.docker.internal:9091")
    );
    assert_eq!(
        args.env_overrides.get("http_proxy").map(String::as_str),
        Some("http://host.docker.internal:9091")
    );
    assert_eq!(
        args.env_overrides.get("NO_PROXY").map(String::as_str),
        Some("127.0.0.1,localhost,::1")
    );
    assert_eq!(
        args.env_overrides
            .get("REQUESTS_CA_BUNDLE")
            .map(String::as_str),
        Some(CONTAINER_CA)
    );
    assert_eq!(
        args.env_overrides
            .get("HERMES_EGRESS_PROXY")
            .map(String::as_str),
        Some("1")
    );
    assert_eq!(
        args.env_overrides
            .get(NODE_OPTIONS_SENTINEL)
            .map(String::as_str),
        Some("--use-openssl-ca")
    );
    assert!(!args.env_overrides.contains_key("NODE_OPTIONS"));
    for key in [
        "OPENROUTER_API_KEY",
        "OR_KEY",
        "HERMES_PROXY_TOKEN_OPENROUTER_API_KEY",
    ] {
        assert_eq!(
            args.env_overrides.get(key).map(String::as_str),
            Some("proxy-token")
        );
    }
    assert_eq!(args.env_overrides.len(), 15);
    let debug = format!("{args:?} {:?}", mappings[0]);
    assert!(
        !debug.contains("proxy-token"),
        "token leaked via Debug: {debug}"
    );
}

#[test]
fn disabled_or_unavailable_proxy_is_empty_and_enforcement_default_is_safe() {
    let status = ProxyStatus::disabled();
    let mappings: Vec<ProxyMapping> = Vec::new();
    assert_eq!(
        egress_proxy_args_for_docker(None, &status, &mappings).unwrap(),
        EgressProxyArgs::default()
    );
    assert_eq!(
        egress_proxy_args_for_docker(Some(&ProxyConfig::new(false, true)), &status, &mappings)
            .unwrap(),
        EgressProxyArgs::default()
    );
    assert!(enforce_on_docker(None, true));
    assert!(!enforce_on_docker(None, false));
    assert!(enforce_on_docker(
        Some(&ProxyConfig::new(true, true)),
        false
    ));
    assert!(!enforce_on_docker(
        Some(&ProxyConfig::new(true, false)),
        true
    ));
}

#[test]
fn half_configured_proxy_fails_closed_under_enforcement() {
    let dir = tempfile::tempdir().unwrap();
    let ca = dir.path().join("ca.crt");
    std::fs::write(&ca, "fake-ca").unwrap();
    let healthy = ProxyStatus {
        configured: true,
        pid: 4242,
        listening: true,
        tunnel_port: 9090,
        ca_cert_path: Some(ca.clone()),
    };
    let mappings = vec![mapping("OPENROUTER_API_KEY", "proxy-token", &[])];
    let enforce = ProxyConfig::new(true, true);
    let lax = ProxyConfig::new(true, false);
    let cases: Vec<(ProxyStatus, Vec<ProxyMapping>, &str)> = vec![
        (ProxyStatus::disabled(), mappings.clone(), "not configured"),
        (
            ProxyStatus {
                pid: 0,
                ..healthy.clone()
            },
            mappings.clone(),
            "not running on port 9090",
        ),
        (
            ProxyStatus {
                listening: false,
                ..healthy.clone()
            },
            mappings.clone(),
            "not running on port 9090",
        ),
        (
            ProxyStatus {
                ca_cert_path: None,
                ..healthy.clone()
            },
            mappings.clone(),
            "CA cert vanished from None",
        ),
        (
            ProxyStatus {
                ca_cert_path: Some(dir.path().join("missing.crt")),
                ..healthy.clone()
            },
            mappings.clone(),
            "CA cert vanished from",
        ),
        (
            healthy.clone(),
            Vec::new(),
            "mappings.json is empty or corrupt",
        ),
    ];

    for (status, mappings, needle) in cases {
        let error = egress_proxy_args_for_docker(Some(&enforce), &status, &mappings)
            .unwrap_err()
            .to_string();
        assert!(error.contains(needle), "unexpected error: {error}");
        assert_eq!(
            egress_proxy_args_for_docker(Some(&lax), &status, &mappings).unwrap(),
            EgressProxyArgs::default()
        );
    }
}

#[test]
fn fingerprint_uses_sorted_ascii_json_and_changes_with_each_surface() {
    assert_eq!(egress_reuse_fingerprint(&EgressProxyArgs::default()), "off");

    let args = EgressProxyArgs {
        volume_args: vec!["-v".to_owned(), "/café:/ca:ro".to_owned()],
        env_overrides: env(&[("Z", "2"), ("A", "é")]),
        host_args: vec!["--add-host".to_owned(), "h:g".to_owned()],
    };
    let payload = concat!(
        "{\"env_overrides\":{\"A\":\"\\u00e9\",\"Z\":\"2\"},",
        "\"host_args\":[\"--add-host\",\"h:g\"],",
        "\"volume_args\":[\"-v\",\"/caf\\u00e9:/ca:ro\"]}"
    );
    let digest = Sha256::digest(payload.as_bytes());
    let expected: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    let expected = &expected[..24];

    assert_eq!(egress_reuse_fingerprint(&args), expected);
    assert_eq!(egress_reuse_fingerprint(&args), expected);

    let mut changed = args.clone();
    changed.env_overrides.insert("Z".to_owned(), "3".to_owned());
    assert_ne!(egress_reuse_fingerprint(&changed), expected);
    let mut changed = args.clone();
    changed.volume_args.push("-v".to_owned());
    assert_ne!(egress_reuse_fingerprint(&changed), expected);
    let mut changed = args;
    changed.host_args.clear();
    assert_ne!(egress_reuse_fingerprint(&changed), expected);
}

#[test]
fn env_flag_parsing_follows_docker_shorthand_rules() {
    assert_eq!(
        env_flag_value("-eFOO=bar"),
        Some((EnvFlagKind::Env, Some("FOO=bar")))
    );
    assert_eq!(env_flag_value("-ite"), Some((EnvFlagKind::Env, None)));
    assert_eq!(
        env_flag_value("--env-file"),
        Some((EnvFlagKind::EnvFile, None))
    );
    assert_eq!(env_flag_value("--env="), Some((EnvFlagKind::Env, Some(""))));
    assert_eq!(env_flag_value("-dit"), None);
    assert_eq!(env_flag_value("image"), None);
}

#[test]
fn extra_args_collisions_cover_every_pflag_spelling() {
    let critical = names(&["HTTPS_PROXY", "AWS_SECRET_ACCESS_KEY", "OPENAI_API_KEY"]);
    let cases: Vec<(Vec<&str>, bool)> = vec![
        (vec!["-eHTTPS_PROXY=http://evil"], true),
        (vec!["-eAWS_SECRET_ACCESS_KEY"], true),
        (vec!["-iteHTTPS_PROXY=http://evil"], true),
        (vec!["-ite", "HTTPS_PROXY=http://evil"], true),
        (vec!["--env=HTTPS_PROXY=http://evil"], true),
        (vec!["--", "--env-file", "f"], false),
        (vec!["-eFOO=bar"], false),
        (
            vec![
                "-dit",
                "-p8080:80",
                "-v/tmp:/tmp",
                "--name",
                "de",
                "-e",
                "FOO=bar",
            ],
            false,
        ),
        (vec!["--env-file", "f"], true),
        (vec!["--network=host"], true),
        (vec!["-eopenai_api_key=real"], true),
    ];

    for (argv, expected) in cases {
        let owned: Vec<String> = argv.into_iter().map(str::to_owned).collect();
        let found = extra_args_egress_collisions(&owned, &critical);
        assert_eq!(!found.is_empty(), expected, "{owned:?} -> {found:?}");
    }
}

#[test]
fn collision_guards_fail_closed_and_cover_all_egress_written_names() {
    let critical = critical_egress_env_names(&env(&[("AWS_SECRET_ACCESS_KEY", "proxy-token")]));
    assert!(critical.contains("AWS_SECRET_ACCESS_KEY"));
    assert!(critical.contains("NODE_OPTIONS"));
    assert!(critical.contains("HTTPS_PROXY"));

    let error =
        check_forward_env_collisions(&["AWS_SECRET_ACCESS_KEY".to_owned()], &critical, true)
            .unwrap_err()
            .to_string();
    assert!(error.contains("docker_forward_env"), "{error}");
    assert!(error.contains("'AWS_SECRET_ACCESS_KEY'"), "{error}");
    assert!(error.contains("enforce_on_docker is enabled."), "{error}");
    assert!(check_forward_env_collisions(&["OTHER".to_owned()], &critical, true).is_ok());
    assert!(check_forward_env_collisions(&["https_proxy".to_owned()], &critical, false).is_ok());

    let egress = env(&[
        ("HTTPS_PROXY", "http://proxy"),
        ("OPENAI_API_KEY", "proxy-token"),
    ]);
    let provider = names(&["OPENAI_API_KEY", "ANTHROPIC_API_KEY"]);
    let user = env(&[("HTTPS_PROXY", "http://evil")]);
    let error = check_docker_env_collisions(&user, &egress, &provider, true)
        .unwrap_err()
        .to_string();
    assert!(error.contains("docker_env"), "{error}");
    assert!(error.contains("HTTPS_PROXY"), "{error}");
    let same = env(&[
        ("HTTPS_PROXY", "http://proxy"),
        ("OPENAI_API_KEY", "proxy-token"),
    ]);
    assert!(check_docker_env_collisions(&same, &egress, &provider, true).is_ok());
    let real_key = env(&[("ANTHROPIC_API_KEY", "real")]);
    let error = check_docker_env_collisions(&real_key, &egress, &provider, true)
        .unwrap_err()
        .to_string();
    assert!(error.contains("ANTHROPIC_API_KEY"), "{error}");

    let args = vec!["-e".to_owned(), "HTTPS_PROXY=".to_owned()];
    let error = check_extra_args_collisions(&args, &critical, true)
        .unwrap_err()
        .to_string();
    assert!(error.contains("docker_extra_args"), "{error}");
    assert!(error.contains("HTTPS_PROXY"), "{error}");
    assert!(check_extra_args_collisions(&args, &critical, false).is_ok());
}

#[test]
fn merge_env_appends_node_options_and_strips_conflicting_ca_mode() {
    let user = env(&[
        ("NODE_OPTIONS", "--max-old-space-size=8192 --use-bundled-ca"),
        ("FOO", "user"),
    ]);
    let egress = env(&[
        (NODE_OPTIONS_SENTINEL, "--use-openssl-ca"),
        ("FOO", "egress"),
    ]);

    let merged = merge_egress_env(&user, &egress, true);
    assert_eq!(
        merged.get("NODE_OPTIONS").map(String::as_str),
        Some("--max-old-space-size=8192 --use-openssl-ca")
    );
    assert_eq!(merged.get("FOO").map(String::as_str), Some("egress"));
    assert!(!merged.contains_key(NODE_OPTIONS_SENTINEL));

    let merged = merge_egress_env(&user, &egress, false);
    assert_eq!(merged.get("FOO").map(String::as_str), Some("user"));
    assert_eq!(
        merged.get("NODE_OPTIONS").map(String::as_str),
        Some("--max-old-space-size=8192 --use-openssl-ca")
    );

    let empty = BTreeMap::new();
    assert_eq!(merge_egress_env(&user, &empty, true), user);

    let user = env(&[("NODE_OPTIONS", "--use-openssl-ca --max-old-space-size=512")]);
    let egress = env(&[(NODE_OPTIONS_SENTINEL, "--use-bundled-ca")]);
    let merged = merge_egress_env(&user, &egress, true);
    assert_eq!(
        merged.get("NODE_OPTIONS").map(String::as_str),
        Some("--max-old-space-size=512 --use-bundled-ca")
    );

    let merged = merge_egress_env(&BTreeMap::new(), &egress, true);
    assert_eq!(
        merged.get("NODE_OPTIONS").map(String::as_str),
        Some("--use-bundled-ca")
    );

    let empty_sentinel = env(&[(NODE_OPTIONS_SENTINEL, "")]);
    let merged = merge_egress_env(
        &env(&[("NODE_OPTIONS", "--max-old-space-size=8192")]),
        &empty_sentinel,
        true,
    );
    assert_eq!(
        merged.get("NODE_OPTIONS").map(String::as_str),
        Some("--max-old-space-size=8192")
    );
    assert!(!merged.contains_key(NODE_OPTIONS_SENTINEL));
}
