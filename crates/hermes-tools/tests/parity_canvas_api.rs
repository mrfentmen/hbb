//! Parity oracles for the Canvas LMS API CLI, mirroring
//! `optional-skills/productivity/canvas/scripts/canvas_api.py` @ a6d60ed.
//!
//! Evidence tier: unit + real local HTTP (`std` `TcpListener`, no new deps).
//! Command: `cargo test -p hermes-tools --test parity_canvas_api`
//! (deferred to CI — agent execution disabled).
//!
//! Every case derives from an upstream code path: env config + `.env` hint,
//! bearer headers, `Link`-header pagination (params on the first request
//! only, `max_items` truncation), the two projected JSON shapes (including
//! the 500-char description cut), the `argparse` surface, and the exact
//! stderr lines.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use hermes_tools::canvas_api::{
    api_error_message, assignment_query, assignments_endpoint, bearer_value, collect_pages,
    config_from_env, config_from_values, course_query, courses_endpoint, fetch_assignments,
    fetch_courses, hermes_env_path, http_get_page, missing_message, new_client, parse_cli_args,
    parse_next_link, project_assignment, project_assignments, project_course, project_courses,
    trim_base_url, CanvasCommand, CanvasConfig, CanvasError, Page, DEFAULT_PER_PAGE,
    MAX_ITEMS_DEFAULT,
};
use serde_json::{json, Value};

static ENV_MUTEX: OnceLock<Mutex<()>> = OnceLock::new();

fn lock_env() -> MutexGuard<'static, ()> {
    ENV_MUTEX.get_or_init(|| Mutex::new(())).lock().expect("env mutex")
}

struct TempEnv {
    _lock: MutexGuard<'static, ()>,
    saved: Vec<(&'static str, Option<String>)>,
}

impl TempEnv {
    fn new() -> Self {
        Self {
            _lock: lock_env(),
            saved: Vec::new(),
        }
    }

    fn set(mut self, key: &'static str, value: &str) -> Self {
        self.saved.push((key, std::env::var(key).ok()));
        std::env::set_var(key, value);
        self
    }

    fn unset(mut self, key: &'static str) -> Self {
        self.saved.push((key, std::env::var(key).ok()));
        std::env::remove_var(key);
        self
    }
}

impl Drop for TempEnv {
    fn drop(&mut self) {
        for (key, prev) in &self.saved {
            match prev {
                Some(value) => std::env::set_var(key, value),
                None => std::env::remove_var(key),
            }
        }
    }
}

fn args(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

// ── base URL + config ─────────────────────────────────────────────────────

#[test]
fn trims_every_trailing_slash() {
    assert_eq!(trim_base_url("https://x.test/"), "https://x.test");
    assert_eq!(trim_base_url("https://x.test///"), "https://x.test");
    assert_eq!(trim_base_url("https://x.test/a/b"), "https://x.test/a/b");
}

#[test]
fn missing_config_names_token_first_with_env_hint() {
    let _env = TempEnv::new().set("HERMES_HOME", "/tmp/parity-hermes-home");
    let err = config_from_values("", "").expect_err("both missing");
    match err {
        CanvasError::MissingConfig { missing, message } => {
            assert_eq!(missing, vec!["CANVAS_API_TOKEN", "CANVAS_BASE_URL"]);
            assert_eq!(
                message,
                "Missing required environment variables: CANVAS_API_TOKEN, CANVAS_BASE_URL\n\
                 Set them in /tmp/parity-hermes-home/.env or export them in your shell.\n\
                 See the canvas skill SKILL.md for setup instructions."
            );
            assert_eq!(message, missing_message(&missing, "/tmp/parity-hermes-home/.env"));
        }
        other => panic!("expected MissingConfig, got {other:?}"),
    }
}

#[test]
fn missing_config_reports_only_absent_names() {
    let _env = TempEnv::new().set("HERMES_HOME", "/tmp/parity-hermes-home");
    let err = config_from_values("tok", "").expect_err("base missing");
    match err {
        CanvasError::MissingConfig { missing, .. } => {
            assert_eq!(missing, vec!["CANVAS_BASE_URL".to_string()]);
        }
        other => panic!("expected MissingConfig, got {other:?}"),
    }
    let config = config_from_values("tok", "https://canvas.test///").expect("valid");
    assert_eq!(config.base_url, "https://canvas.test");
    assert_eq!(config.token, "tok");
}

#[test]
fn config_from_env_reads_process_environment() {
    let _env = TempEnv::new()
        .set("CANVAS_API_TOKEN", "tok-1")
        .set("CANVAS_BASE_URL", "https://canvas.test/")
        .set("HERMES_HOME", "/tmp/parity-hermes-home");
    let config = config_from_env().expect("env config");
    assert_eq!(
        config,
        CanvasConfig {
            token: "tok-1".to_string(),
            base_url: "https://canvas.test".to_string(),
        }
    );

    let _env = TempEnv::new()
        .unset("CANVAS_API_TOKEN")
        .unset("CANVAS_BASE_URL")
        .set("HERMES_HOME", "/tmp/parity-hermes-home");
    assert!(matches!(
        config_from_env(),
        Err(CanvasError::MissingConfig { .. })
    ));
}

#[test]
fn hermes_hint_prefers_hermes_home() {
    let _env = TempEnv::new().set("HERMES_HOME", "/tmp/parity-hint");
    assert_eq!(hermes_env_path(), "/tmp/parity-hint/.env");
}

#[test]
fn bearer_value_matches_upstream_header() {
    assert_eq!(bearer_value("abc"), "Bearer abc");
}

#[test]
fn api_error_line_matches_upstream_stderr() {
    assert_eq!(api_error_message(404, "nope"), "API error: 404 nope");
    let err = CanvasError::Api {
        status: 500,
        body: "boom".to_string(),
    };
    assert_eq!(err.to_string(), "API error: 500 boom");
}

// ── Link pagination ─────────────────────────────────────────────────────

#[test]
fn next_link_parses_single_and_multi_link_headers() {
    assert_eq!(
        parse_next_link("<https://x.test/courses?page=2>; rel=\"next\""),
        Some("https://x.test/courses?page=2".to_string())
    );
    assert_eq!(
        parse_next_link(
            "<https://x.test/courses?page=5>; rel=\"last\", \
             <https://x.test/courses?page=2>; rel=\"next\""
        ),
        Some("https://x.test/courses?page=2".to_string())
    );
    assert_eq!(
        parse_next_link(
            "<https://x.test/a?page=2>; rel=\"next\", \
             <https://x.test/a?page=9>; rel=\"next\""
        ),
        Some("https://x.test/a?page=9".to_string())
    );
    assert_eq!(parse_next_link(""), None);
    assert_eq!(
        parse_next_link("<https://x.test/a?page=5>; rel=\"last\""),
        None
    );
}

#[test]
fn collect_pages_sends_params_once_and_truncates() {
    let seen: Arc<Mutex<Vec<Option<Vec<(String, String)>>>>> = Arc::new(Mutex::new(Vec::new()));
    let calls = Arc::clone(&seen);
    let mut fetch = move |url: &str, params: Option<&[(String, String)]>| {
        calls.lock().unwrap().push(params.map(|p| p.to_vec()));
        let items = match url {
            "first" => vec![json!({"id": 1}), json!({"id": 2})],
            "second" => vec![json!({"id": 3})],
            other => panic!("unexpected url {other}"),
        };
        let link = if url == "first" {
            Some("<second>; rel=\"next\"".to_string())
        } else {
            None
        };
        Ok::<Page, String>(Page {
            items,
            link_header: link,
        })
    };

    let first_params = vec![("per_page".to_string(), "2".to_string())];
    let out = collect_pages("first", Some(&first_params), MAX_ITEMS_DEFAULT, &mut fetch)
        .expect("pages");
    assert_eq!(out, vec![json!({"id": 1}), json!({"id": 2}), json!({"id": 3})]);

    let history = seen.lock().unwrap();
    assert_eq!(history.len(), 2);
    assert_eq!(history[0].as_deref(), Some(first_params.as_slice()));
    assert_eq!(history[1], None);
}

#[test]
fn collect_pages_caps_at_max_items() {
    let mut fetch = |url: &str, _: Option<&[(String, String)]>| {
        let next = format!("{url}-next");
        Ok::<Page, String>(Page {
            items: vec![json!({"id": 1}), json!({"id": 2}), json!({"id": 3})],
            link_header: Some(format!("<{next}>; rel=\"next\"")),
        })
    };
    let out = collect_pages("start", None, 4, &mut fetch).expect("capped");
    assert_eq!(out.len(), 4);
}

// ── endpoints + queries ─────────────────────────────────────────────────

#[test]
fn endpoints_and_queries_match_upstream_params() {
    assert_eq!(
        courses_endpoint("https://canvas.test/"),
        "https://canvas.test/api/v1/courses"
    );
    assert_eq!(
        assignments_endpoint("https://canvas.test", "7"),
        "https://canvas.test/api/v1/courses/7/assignments"
    );
    assert_eq!(
        course_query(50, ""),
        vec![("per_page".to_string(), "50".to_string())]
    );
    assert_eq!(
        course_query(10, "active"),
        vec![
            ("per_page".to_string(), "10".to_string()),
            ("enrollment_state".to_string(), "active".to_string()),
        ]
    );
    assert_eq!(
        assignment_query(50, ""),
        vec![("per_page".to_string(), "50".to_string())]
    );
    assert_eq!(
        assignment_query(25, "due_at"),
        vec![
            ("per_page".to_string(), "25".to_string()),
            ("order_by".to_string(), "due_at".to_string()),
        ]
    );
}

// ── projections ─────────────────────────────────────────────────────────

#[test]
fn course_projection_keeps_exact_shape_with_defaults() {
    let full = json!({
        "id": 42,
        "name": "Intro",
        "course_code": "CS101",
        "enrollment_term_id": 9,
        "start_at": "2025-01-01T00:00:00Z",
        "end_at": "2025-06-01T00:00:00Z",
        "workflow_state": "available",
        "extra": "dropped",
    });
    assert_eq!(
        project_course(&full),
        json!({
            "id": 42,
            "name": "Intro",
            "course_code": "CS101",
            "enrollment_term_id": 9,
            "start_at": "2025-01-01T00:00:00Z",
            "end_at": "2025-06-01T00:00:00Z",
            "workflow_state": "available",
        })
    );

    assert_eq!(
        project_course(&json!({"id": 1})),
        json!({
            "id": 1,
            "name": "",
            "course_code": "",
            "enrollment_term_id": null,
            "start_at": null,
            "end_at": null,
            "workflow_state": "",
        })
    );

    let out = project_courses(&[json!({"id": 1}), json!({"id": 2})]);
    assert_eq!(out.as_array().expect("array").len(), 2);
}

#[test]
fn assignment_projection_truncates_description_to_500_chars() {
    let long = "d".repeat(600);
    let out = project_assignment(&json!({
        "id": 7,
        "name": "HW",
        "description": long,
        "submission_types": ["online_upload"],
    }));
    assert_eq!(out["description"].as_str().expect("str").chars().count(), 500);
    assert_eq!(out["submission_types"], json!(["online_upload"]));
    assert_eq!(out["html_url"], json!(""));
    assert_eq!(out["course_id"], Value::Null);

    let missing = project_assignment(&json!({"id": 8}));
    assert_eq!(missing["description"], json!(""));
    assert_eq!(missing["submission_types"], json!([]));

    let null_desc = project_assignment(&json!({"id": 9, "description": null}));
    assert_eq!(null_desc["description"], json!(""));

    let out = project_assignments(&[json!({"id": 1}), json!({"id": 2})]);
    assert_eq!(out.as_array().expect("array").len(), 2);
}

// ── CLI surface ─────────────────────────────────────────────────────────

#[test]
fn cli_defaults_match_argparse() {
    assert_eq!(
        parse_cli_args(args(&["list_courses"])).expect("parse"),
        CanvasCommand::ListCourses {
            per_page: DEFAULT_PER_PAGE,
            enrollment_state: String::new(),
        }
    );
    assert_eq!(
        parse_cli_args(args(&["list_assignments", "123"])).expect("parse"),
        CanvasCommand::ListAssignments {
            course_id: "123".to_string(),
            per_page: DEFAULT_PER_PAGE,
            order_by: String::new(),
        }
    );
}

#[test]
fn cli_flags_match_upstream_names_and_forms() {
    assert_eq!(
        parse_cli_args(args(&[
            "list_courses",
            "--per-page",
            "10",
            "--enrollment-state",
            "active"
        ]))
        .expect("parse"),
        CanvasCommand::ListCourses {
            per_page: 10,
            enrollment_state: "active".to_string(),
        }
    );
    assert_eq!(
        parse_cli_args(args(&["list_courses", "--per-page=25"])).expect("parse"),
        CanvasCommand::ListCourses {
            per_page: 25,
            enrollment_state: String::new(),
        }
    );
    assert_eq!(
        parse_cli_args(args(&[
            "list_assignments",
            "7",
            "--per-page=25",
            "--order-by",
            "due_at"
        ]))
        .expect("parse"),
        CanvasCommand::ListAssignments {
            course_id: "7".to_string(),
            per_page: 25,
            order_by: "due_at".to_string(),
        }
    );
}

#[test]
fn cli_rejects_missing_and_bad_input() {
    assert!(parse_cli_args(args(&[])).is_err());
    assert!(parse_cli_args(args(&["nope"])).is_err());
    assert!(parse_cli_args(args(&["list_assignments"])).is_err());
    assert!(parse_cli_args(args(&["list_courses", "--per-page", "abc"])).is_err());
    assert!(parse_cli_args(args(&["list_courses", "--unknown"])).is_err());
    assert!(parse_cli_args(args(&["list_courses", "extra"])).is_err());
}

// ── real local HTTP ─────────────────────────────────────────────────────

/// Single-shot stub: records the request target + auth header, then replies
/// with `status`, `body`, and an optional `Link` header.
fn stub_page(
    status: u16,
    body: &str,
    link: Option<&str>,
    seen_target: Arc<Mutex<Option<String>>>,
    seen_auth: Arc<Mutex<Option<String>>>,
) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind stub");
    let address = listener.local_addr().expect("stub address");
    let response_body = body.to_string();
    let link_header = link.map(str::to_string);
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut head = [0u8; 8192];
            let _ = stream.read(&mut head);
            let text = String::from_utf8_lossy(&head).into_owned();
            *seen_target.lock().unwrap() = text
                .lines()
                .next()
                .and_then(|line| line.split_whitespace().nth(1))
                .map(str::to_string);
            *seen_auth.lock().unwrap() = text
                .lines()
                .find_map(|line| line.strip_prefix("Authorization:").map(|v| v.trim().to_string()));
            let reason = if status == 200 { "OK" } else { "Error" };
            let mut header = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                response_body.len()
            );
            if let Some(link) = link_header {
                header.push_str(&format!("Link: {link}\r\n"));
            }
            header.push_str("\r\n");
            let _ = stream.write_all(header.as_bytes());
            let _ = stream.write_all(response_body.as_bytes());
        }
    });
    format!("http://{address}")
}

#[test]
fn http_page_sends_bearer_auth_query_and_link_header() {
    let seen_target = Arc::new(Mutex::new(None));
    let seen_auth = Arc::new(Mutex::new(None));
    let base = stub_page(
        200,
        "[{\"id\":1}]",
        Some("<http://127.0.0.1/next>; rel=\"next\""),
        Arc::clone(&seen_target),
        Arc::clone(&seen_auth),
    );

    let client = new_client().expect("client");
    let query = vec![("per_page".to_string(), "50".to_string())];
    let page = http_get_page(&client, &base, "tok-1", Some(&query)).expect("page");
    assert_eq!(page.items, vec![json!({"id": 1})]);
    assert_eq!(
        page.link_header,
        Some("<http://127.0.0.1/next>; rel=\"next\"".to_string())
    );
    assert_eq!(
        seen_auth.lock().unwrap().as_deref(),
        Some("Bearer tok-1")
    );
    let target = seen_target.lock().unwrap().clone().expect("target");
    assert!(target.contains("per_page=50"), "{target}");
}

#[test]
fn http_page_maps_non_2xx_to_api_error() {
    let seen_target = Arc::new(Mutex::new(None));
    let seen_auth = Arc::new(Mutex::new(None));
    let base = stub_page(
        404,
        "no such course",
        None,
        Arc::clone(&seen_target),
        Arc::clone(&seen_auth),
    );

    let client = new_client().expect("client");
    match http_get_page(&client, &base, "tok-1", None).expect_err("404") {
        CanvasError::Api { status, body } => {
            assert_eq!(status, 404);
            assert_eq!(body, "no such course");
        }
        other => panic!("expected Api, got {other:?}"),
    }
}

#[test]
fn fetch_courses_projects_stubbed_array() {
    let seen_target = Arc::new(Mutex::new(None));
    let seen_auth = Arc::new(Mutex::new(None));
    let base = stub_page(
        200,
        "[{\"id\":3,\"name\":\"Intro\"}]",
        None,
        Arc::clone(&seen_target),
        Arc::clone(&seen_auth),
    );

    let client = new_client().expect("client");
    let config = CanvasConfig {
        token: "tok-1".to_string(),
        base_url: base,
    };
    let out = fetch_courses(&client, &config, 50, "", MAX_ITEMS_DEFAULT).expect("courses");
    assert_eq!(
        out,
        json!([{
            "id": 3,
            "name": "Intro",
            "course_code": "",
            "enrollment_term_id": null,
            "start_at": null,
            "end_at": null,
            "workflow_state": "",
        }])
    );
    assert_eq!(
        seen_auth.lock().unwrap().as_deref(),
        Some("Bearer tok-1")
    );
}

#[test]
fn fetch_assignments_projects_stubbed_array() {
    let seen_target = Arc::new(Mutex::new(None));
    let seen_auth = Arc::new(Mutex::new(None));
    let base = stub_page(
        200,
        "[{\"id\":9,\"name\":\"HW1\",\"description\":null}]",
        None,
        Arc::clone(&seen_target),
        Arc::clone(&seen_auth),
    );

    let client = new_client().expect("client");
    let config = CanvasConfig {
        token: "tok-1".to_string(),
        base_url: base,
    };
    let out = fetch_assignments(&client, &config, "5", 50, "", MAX_ITEMS_DEFAULT)
        .expect("assignments");
    assert_eq!(out[0]["id"], json!(9));
    assert_eq!(out[0]["description"], json!(""));
}
