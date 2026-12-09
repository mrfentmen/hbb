//! Canvas LMS API CLI helpers.
//!
//! PARITY: `optional-skills/productivity/canvas/scripts/canvas_api.py` @ a6d60ed
//! (whole module, 160 LOC).
//!
//! Thin wrapper around the Canvas REST API: bearer auth from the
//! environment, `Link`-header pagination, and the two read-only commands
//! (`list_courses`, `list_assignments`) with their projected JSON shapes.
//! Process exit mapping (kept here so callers match the script): missing
//! config prints [`missing_message`] to stderr and exits 1; an API failure
//! prints [`api_error_message`] to stderr and exits 1; a CLI usage failure
//! exits 2 like `argparse`.
//!
//! Divergence (Rust seam, same observable behavior): Python reads
//! `CANVAS_API_TOKEN` / `CANVAS_BASE_URL` once at import; Rust reads them at
//! each [`config_from_env`] call so tests can set env per case.

use std::time::Duration;

use serde_json::{json, Value};

/// HTTP timeout for every API exchange (upstream `timeout=30`).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Upstream `_paginated_get` default (`max_items=200`).
pub const MAX_ITEMS_DEFAULT: usize = 200;

/// Upstream `--per-page` default (`50`).
pub const DEFAULT_PER_PAGE: i64 = 50;

/// Resolved Canvas credentials and endpoint root (trailing `/` stripped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanvasConfig {
    pub token: String,
    pub base_url: String,
}

/// Typed Canvas failures. Messages carry no secrets (the token never
/// appears; the base URL is caller-visible config, not a secret).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasError {
    /// Required env vars are absent. Carries the missing names (token
    /// first, like upstream) plus the rendered stderr text.
    MissingConfig {
        missing: Vec<String>,
        message: String,
    },
    /// Transport / protocol / decode failure (network error, non-JSON,
    /// non-array body). Carries only the first line, capped.
    Transport(String),
    /// Non-2xx API response. Carries status plus the raw body text, exactly
    /// what upstream prints after `API error: `.
    Api { status: u16, body: String },
    /// CLI usage failure (`argparse` exit-2 path). Carries the message.
    Usage(String),
}

impl std::fmt::Display for CanvasError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingConfig { message, .. } => write!(f, "{message}"),
            Self::Transport(message) | Self::Usage(message) => write!(f, "{message}"),
            Self::Api { status, body } => write!(f, "{}", api_error_message(*status, body)),
        }
    }
}

impl std::error::Error for CanvasError {}

/// Strip every trailing `/`, mirroring `os.environ.get(...).rstrip("/")`.
pub fn trim_base_url(raw: &str) -> String {
    raw.trim_end_matches('/').to_string()
}

/// Upstream hint path: `$HERMES_HOME/.env`, else `~/.hermes/.env`.
pub fn hermes_env_path() -> String {
    let home = std::env::var("HERMES_HOME").unwrap_or_else(|_| {
        std::env::var("HOME").map_or_else(|_| "~".to_string(), |h| h.trim_end_matches('/').to_string())
    });
    if home.is_empty() {
        return ".env".to_string();
    }
    format!("{}/.env", home.trim_end_matches('/'))
}

/// Exact upstream stderr text for missing env vars.
pub fn missing_message(missing: &[String], hermes_env: &str) -> String {
    format!(
        "Missing required environment variables: {}\nSet them in {} or export them in your shell.\nSee the canvas skill SKILL.md for setup instructions.",
        missing.join(", "),
        hermes_env
    )
}

/// Validate explicit values (env seam): empty counts as missing, base URL is
/// trimmed, missing order is token-then-base like upstream.
pub fn config_from_values(token: &str, base_url: &str) -> Result<CanvasConfig, CanvasError> {
    let mut missing = Vec::new();
    if token.is_empty() {
        missing.push("CANVAS_API_TOKEN".to_string());
    }
    if base_url.is_empty() {
        missing.push("CANVAS_BASE_URL".to_string());
    }
    if !missing.is_empty() {
        let hint = hermes_env_path();
        let message = missing_message(&missing, &hint);
        return Err(CanvasError::MissingConfig { missing, message });
    }
    Ok(CanvasConfig {
        token: token.to_string(),
        base_url: trim_base_url(base_url),
    })
}

/// Read `CANVAS_API_TOKEN` / `CANVAS_BASE_URL` from the process environment.
pub fn config_from_env() -> Result<CanvasConfig, CanvasError> {
    let token = std::env::var("CANVAS_API_TOKEN").unwrap_or_default();
    let base = std::env::var("CANVAS_BASE_URL").unwrap_or_default();
    config_from_values(&token, &base)
}

/// `{"Authorization": f"Bearer {token}"}` value (upstream `_headers`).
pub fn bearer_value(token: &str) -> String {
    format!("Bearer {token}")
}

/// Upstream `API error: {status} {text}` stderr line.
pub fn api_error_message(status: u16, body: &str) -> String {
    format!("API error: {status} {body}")
}

/// Parse one `Link` header the way upstream does: split on `,`, keep the
/// last part containing `rel="next"`, take text before the first `;`,
/// trim whitespace, then strip surrounding `<>`.
pub fn parse_next_link(link_header: &str) -> Option<String> {
    let mut next: Option<String> = None;
    for part in link_header.split(',') {
        if part.contains("rel=\"next\"") {
            let first = part.split(';').next().unwrap_or("");
            let url = first.trim().trim_matches(['<', '>']).to_string();
            if !url.is_empty() {
                next = Some(url);
            }
        }
    }
    next
}

/// `{base}/api/v1/courses` (base already trimmed).
pub fn courses_endpoint(base_url: &str) -> String {
    format!("{}/api/v1/courses", base_url.trim_end_matches('/'))
}

/// `{base}/api/v1/courses/{course_id}/assignments`.
pub fn assignments_endpoint(base_url: &str, course_id: &str) -> String {
    format!(
        "{}/api/v1/courses/{course_id}/assignments",
        base_url.trim_end_matches('/')
    )
}

/// First-request query for courses: always `per_page`, plus
/// `enrollment_state` only when non-empty (upstream omits it otherwise).
pub fn course_query(per_page: i64, enrollment_state: &str) -> Vec<(String, String)> {
    let mut query = vec![("per_page".to_string(), per_page.to_string())];
    if !enrollment_state.is_empty() {
        query.push(("enrollment_state".to_string(), enrollment_state.to_string()));
    }
    query
}

/// First-request query for assignments: always `per_page`, plus `order_by`
/// only when non-empty.
pub fn assignment_query(per_page: i64, order_by: &str) -> Vec<(String, String)> {
    let mut query = vec![("per_page".to_string(), per_page.to_string())];
    if !order_by.is_empty() {
        query.push(("order_by".to_string(), order_by.to_string()));
    }
    query
}

fn get_or_null(item: &Value, key: &str) -> Value {
    item.get(key).cloned().unwrap_or(Value::Null)
}

fn get_or_str(item: &Value, key: &str) -> Value {
    match item.get(key) {
        None | Some(Value::Null) => json!(""),
        Some(v) => v.clone(),
    }
}

/// Project one raw course into the upstream output shape.
pub fn project_course(course: &Value) -> Value {
    json!({
        "id": get_or_null(course, "id"),
        "name": get_or_str(course, "name"),
        "course_code": get_or_str(course, "course_code"),
        "enrollment_term_id": get_or_null(course, "enrollment_term_id"),
        "start_at": get_or_null(course, "start_at"),
        "end_at": get_or_null(course, "end_at"),
        "workflow_state": get_or_str(course, "workflow_state"),
    })
}

/// Project one raw assignment; `description` follows
/// `(a.get("description") or "")[:500]` (character, not byte, cut).
pub fn project_assignment(assignment: &Value) -> Value {
    let description: String = assignment
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("")
        .chars()
        .take(500)
        .collect();
    json!({
        "id": get_or_null(assignment, "id"),
        "name": get_or_str(assignment, "name"),
        "description": description,
        "due_at": get_or_null(assignment, "due_at"),
        "points_possible": get_or_null(assignment, "points_possible"),
        "submission_types": assignment.get("submission_types").cloned().unwrap_or(json!([])),
        "html_url": get_or_str(assignment, "html_url"),
        "course_id": get_or_null(assignment, "course_id"),
    })
}

/// Project a full course list.
pub fn project_courses(courses: &[Value]) -> Value {
    Value::Array(courses.iter().map(project_course).collect())
}

/// Project a full assignment list.
pub fn project_assignments(assignments: &[Value]) -> Value {
    Value::Array(assignments.iter().map(project_assignment).collect())
}

/// One fetched page: decoded array body plus the raw `Link` header (if any).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub items: Vec<Value>,
    pub link_header: Option<String>,
}

/// Collect pages exactly like upstream `_paginated_get`: request while a
/// next URL exists and fewer than `max_items` rows are held, send query
/// params only on the first request, then truncate to `max_items`.
pub fn collect_pages<E>(
    initial_url: &str,
    initial_params: Option<&[(String, String)]>,
    max_items: usize,
    fetch: &mut dyn FnMut(&str, Option<&[(String, String)]>) -> Result<Page, E>,
) -> Result<Vec<Value>, E> {
    let mut results: Vec<Value> = Vec::new();
    let mut url: Option<String> = Some(initial_url.to_string());
    let mut params: Option<Vec<(String, String)>> =
        initial_params.map(|p| p.to_vec());
    while let Some(current) = url.take() {
        if results.len() >= max_items {
            break;
        }
        let page = fetch(&current, params.as_deref())?;
        results.extend(page.items);
        params = None;
        url = page.link_header.as_deref().and_then(parse_next_link);
    }
    results.truncate(max_items);
    Ok(results)
}

fn first_line_capped(message: &str) -> String {
    let first = message.lines().next().unwrap_or("request failed");
    let cut = first.trim();
    if cut.is_empty() {
        return "request failed".to_string();
    }
    cut.chars().take(200).collect()
}

/// Blocking client with the upstream 30s timeout.
pub fn new_client() -> Result<reqwest::blocking::Client, CanvasError> {
    reqwest::blocking::Client::builder()
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|e| CanvasError::Transport(first_line_capped(&e.to_string())))
}

/// Real page fetch: bearer auth, first-request query only, `raise_for_status`
/// mapped to [`CanvasError::Api`], body decoded as a JSON array.
pub fn http_get_page(
    client: &reqwest::blocking::Client,
    url: &str,
    token: &str,
    params: Option<&[(String, String)]>,
) -> Result<Page, CanvasError> {
    let mut request = client.get(url).header("Authorization", bearer_value(token));
    if let Some(query) = params {
        request = request.query(query);
    }
    let response = request
        .send()
        .map_err(|e| CanvasError::Transport(first_line_capped(&e.to_string())))?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().unwrap_or_default();
        return Err(CanvasError::Api {
            status: status.as_u16(),
            body,
        });
    }
    let link_header = response
        .headers()
        .get("link")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let items: Vec<Value> = response
        .json()
        .map_err(|e| CanvasError::Transport(first_line_capped(&e.to_string())))?;
    Ok(Page { items, link_header })
}

/// Fetch + project the course list (upstream `list_courses` without printing).
pub fn fetch_courses(
    client: &reqwest::blocking::Client,
    config: &CanvasConfig,
    per_page: i64,
    enrollment_state: &str,
    max_items: usize,
) -> Result<Value, CanvasError> {
    let url = courses_endpoint(&config.base_url);
    let query = course_query(per_page, enrollment_state);
    let mut fetch = |next: &str, params: Option<&[(String, String)]>| {
        http_get_page(client, next, &config.token, params)
    };
    let items = collect_pages(&url, Some(&query), max_items, &mut fetch)?;
    Ok(project_courses(&items))
}

/// Fetch + project one course's assignments (upstream `list_assignments`).
pub fn fetch_assignments(
    client: &reqwest::blocking::Client,
    config: &CanvasConfig,
    course_id: &str,
    per_page: i64,
    order_by: &str,
    max_items: usize,
) -> Result<Value, CanvasError> {
    let url = assignments_endpoint(&config.base_url, course_id);
    let query = assignment_query(per_page, order_by);
    let mut fetch = |next: &str, params: Option<&[(String, String)]>| {
        http_get_page(client, next, &config.token, params)
    };
    let items = collect_pages(&url, Some(&query), max_items, &mut fetch)?;
    Ok(project_assignments(&items))
}

/// Parsed CLI command (upstream `argparse` subparsers, same names/flags).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CanvasCommand {
    ListCourses {
        per_page: i64,
        enrollment_state: String,
    },
    ListAssignments {
        course_id: String,
        per_page: i64,
        order_by: String,
    },
}

fn take_flag_value(args: &[String], index: &mut usize, flag: &str) -> Result<String, CanvasError> {
    *index += 1;
    args.get(*index).cloned().ok_or_else(|| {
        CanvasError::Usage(format!("argument {flag}: expected one argument"))
    })
}

/// Parse `argv` after the program name (upstream `parser.parse_args`).
pub fn parse_cli_args<I>(args: I) -> Result<CanvasCommand, CanvasError>
where
    I: IntoIterator<Item = String>,
{
    let args: Vec<String> = args.into_iter().collect();
    if args.is_empty() {
        return Err(CanvasError::Usage(
            "missing command (expected list_courses or list_assignments)".to_string(),
        ));
    }
    match args[0].as_str() {
        "list_courses" => {
            let mut per_page = DEFAULT_PER_PAGE;
            let mut enrollment_state = String::new();
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if let Some(rest) = arg.strip_prefix("--per-page=") {
                    per_page = rest.parse::<i64>().map_err(|_| {
                        CanvasError::Usage(format!("invalid --per-page value: {rest}"))
                    })?;
                } else if arg == "--per-page" {
                    let value = take_flag_value(&args, &mut index, "--per-page")?;
                    per_page = value.parse::<i64>().map_err(|_| {
                        CanvasError::Usage(format!("invalid --per-page value: {value}"))
                    })?;
                } else if let Some(rest) = arg.strip_prefix("--enrollment-state=") {
                    enrollment_state = rest.to_string();
                } else if arg == "--enrollment-state" {
                    enrollment_state = take_flag_value(&args, &mut index, "--enrollment-state")?;
                } else {
                    return Err(CanvasError::Usage(format!("unknown argument: {arg}")));
                }
                index += 1;
            }
            Ok(CanvasCommand::ListCourses {
                per_page,
                enrollment_state,
            })
        }
        "list_assignments" => {
            let mut course_id: Option<String> = None;
            let mut per_page = DEFAULT_PER_PAGE;
            let mut order_by = String::new();
            let mut index = 1;
            while index < args.len() {
                let arg = &args[index];
                if let Some(rest) = arg.strip_prefix("--per-page=") {
                    per_page = rest.parse::<i64>().map_err(|_| {
                        CanvasError::Usage(format!("invalid --per-page value: {rest}"))
                    })?;
                } else if arg == "--per-page" {
                    let value = take_flag_value(&args, &mut index, "--per-page")?;
                    per_page = value.parse::<i64>().map_err(|_| {
                        CanvasError::Usage(format!("invalid --per-page value: {value}"))
                    })?;
                } else if let Some(rest) = arg.strip_prefix("--order-by=") {
                    order_by = rest.to_string();
                } else if arg == "--order-by" {
                    order_by = take_flag_value(&args, &mut index, "--order-by")?;
                } else if arg.starts_with('-') {
                    return Err(CanvasError::Usage(format!("unknown argument: {arg}")));
                } else if course_id.is_none() {
                    course_id = Some(arg.clone());
                } else {
                    return Err(CanvasError::Usage(format!("unknown argument: {arg}")));
                }
                index += 1;
            }
            match course_id {
                Some(course_id) => Ok(CanvasCommand::ListAssignments {
                    course_id,
                    per_page,
                    order_by,
                }),
                None => Err(CanvasError::Usage("missing course_id".to_string())),
            }
        }
        other => Err(CanvasError::Usage(format!(
            "unknown command: {other} (expected list_courses or list_assignments)"
        ))),
    }
}
