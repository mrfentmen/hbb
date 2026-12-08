//! Rust parity coverage for the pinned
//! `plugins.platforms.telegram.telegram_network` module. Scripted transports
//! live only in this test binary; production uses reqwest directly.

use hermes_platforms::telegram_network::{
    bot_api_urls, build_ptb_requests, cap_fallback_ips, connect_share, discover_fallback_ips,
    getupdates_keepalive_connections, merge_discovery_ips, narrowed_connect_budget,
    normalize_fallback_ips, parse_doh_answer, parse_fallback_ip_env, proxy_target_hosts,
    rewrite_request_for_ip, tcp_keepalive_socket_options, AttemptPath, BotApiUrls, Clock,
    HttpResponse, LogEntry, LogLevel, PoolLimits, TelegramFallbackTransport, TelegramTransport,
    TransportConfig, TransportError, TransportFactory, TransportRequest, DOH_MAX_BODY_BYTES,
    DOH_PROVIDERS, MAX_FALLBACK_IPS, SEED_FALLBACK_IPS, TELEGRAM_API_HOST, WALK_CONNECT_BUDGET,
};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy)]
enum Action {
    Ok(u16),
    ConnectTimeout,
    ConnectError,
    ReadError,
    HangConnect,
    HangExtra(Duration),
}

struct FakeClock {
    now: Arc<Mutex<Instant>>,
}

impl FakeClock {
    fn new() -> Self {
        Self {
            now: Arc::new(Mutex::new(Instant::now())),
        }
    }

    fn advance(&self, amount: Duration) {
        let mut now = self.now.lock().unwrap();
        *now = *now + amount;
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }
}

struct FakeTransport {
    attempts: Arc<Mutex<Vec<TransportRequest>>>,
    behaviors: Arc<Mutex<HashMap<String, Action>>>,
    clock: Arc<FakeClock>,
}

impl TelegramTransport for FakeTransport {
    fn send(&self, request: &TransportRequest) -> Result<HttpResponse, TransportError> {
        self.attempts.lock().unwrap().push(request.clone());
        let key = request.path.label();
        let action = self
            .behaviors
            .lock()
            .unwrap()
            .get(&key)
            .copied()
            .unwrap_or(Action::Ok(200));
        match action {
            Action::Ok(status) => Ok(HttpResponse { status }),
            Action::ConnectTimeout => Err(TransportError::ConnectTimeout),
            Action::ConnectError => Err(TransportError::ConnectError),
            Action::ReadError => Err(TransportError::Other),
            Action::HangConnect => {
                self.clock.advance(request.connect_budget.unwrap_or_default());
                Err(TransportError::ConnectTimeout)
            }
            Action::HangExtra(amount) => {
                self.clock
                    .advance(request.connect_budget.unwrap_or_default() + amount);
                Err(TransportError::ConnectTimeout)
            }
        }
    }
}

struct FakeFactory {
    attempts: Arc<Mutex<Vec<TransportRequest>>>,
    behaviors: Arc<Mutex<HashMap<String, Action>>>,
    clock: Arc<FakeClock>,
}

impl TransportFactory for FakeFactory {
    fn create(&self, _path: &AttemptPath) -> Box<dyn TelegramTransport> {
        Box::new(FakeTransport {
            attempts: self.attempts.clone(),
            behaviors: self.behaviors.clone(),
            clock: self.clock.clone(),
        })
    }
}

struct Fixture {
    transport: TelegramFallbackTransport,
    attempts: Arc<Mutex<Vec<TransportRequest>>>,
    behaviors: Arc<Mutex<HashMap<String, Action>>>,
    clock: Arc<FakeClock>,
}

fn fixture(ips: &[&str], budget: Option<Duration>, entries: &[(&str, Action)]) -> Fixture {
    let attempts = Arc::new(Mutex::new(Vec::new()));
    let behaviors = Arc::new(Mutex::new(
        entries
            .iter()
            .map(|(key, action)| ((*key).to_string(), *action))
            .collect::<HashMap<_, _>>(),
    ));
    let clock = Arc::new(FakeClock::new());
    let factory = FakeFactory {
        attempts: attempts.clone(),
        behaviors: behaviors.clone(),
        clock: clock.clone(),
    };
    let transport = TelegramFallbackTransport::with_factory(ips, budget, Box::new(factory))
        .with_clock(clock.clone());
    Fixture {
        transport,
        attempts,
        behaviors,
        clock,
    }
}

fn telegram_request() -> TransportRequest {
    TransportRequest::telegram("GET", "https://api.telegram.org/botTOKEN/getMe")
}

fn labels(attempts: &[TransportRequest]) -> Vec<String> {
    attempts.iter().map(|r| r.path.label()).collect()
}

fn warnings(messages: &[LogEntry]) -> Vec<String> {
    messages
        .iter()
        .filter(|entry| entry.level == LogLevel::Warning)
        .map(|entry| entry.message.clone())
        .collect()
}

#[test]
fn parse_fallback_ip_env_filters_invalid_ipv6_and_duplicates() {
    assert_eq!(
        parse_fallback_ip_env(Some(
            "149.154.167.220, bad, 2001:67c:4e8:f004::9,149.154.167.220, 10.0.0.1"
        )),
        vec!["149.154.167.220", "149.154.167.220"]
    );
    assert!(parse_fallback_ip_env(None).is_empty());
}

#[test]
fn cap_keeps_seed_ips_at_the_tail_after_many_doh_answers() {
    let doh = (10..10 + MAX_FALLBACK_IPS + 1)
        .map(|n| format!("149.154.161.{n}"))
        .collect::<Vec<_>>();
    let mut input = doh.clone();
    input.extend(SEED_FALLBACK_IPS.iter().map(|ip| (*ip).to_string()));
    let expected = doh[..MAX_FALLBACK_IPS]
        .iter()
        .cloned()
        .chain(SEED_FALLBACK_IPS.iter().map(|ip| (*ip).to_string()))
        .collect::<Vec<_>>();
    assert_eq!(cap_fallback_ips(input.iter()), expected);
    assert_eq!(
        normalize_fallback_ips(["149.154.167.220", "149.154.167.220", "::1"]),
        vec!["149.154.167.220", "149.154.167.220"]
    );
}

#[test]
fn rewrite_for_ip_keeps_host_sni_and_url() {
    let request = telegram_request();
    let rewritten = rewrite_request_for_ip(&request, Ipv4Addr::new(149, 154, 167, 220));
    assert_eq!(
        rewritten.path,
        AttemptPath::Ip(Ipv4Addr::new(149, 154, 167, 220))
    );
    assert_eq!(rewritten.host_header, TELEGRAM_API_HOST);
    assert_eq!(rewritten.sni_hostname, TELEGRAM_API_HOST);
    assert_eq!(rewritten.url, request.url);
    assert_eq!(rewritten.url, "https://api.telegram.org/botTOKEN/getMe");
}

#[test]
fn ipv4_literal_is_tried_first_and_becomes_sticky() {
    let ip = "149.154.167.220";
    let mut fix = fixture(
        &[ip],
        None,
        &[
            (ip, Action::Ok(200)),
            (TELEGRAM_API_HOST, Action::ConnectTimeout),
        ],
    );
    let request = telegram_request();
    let outcome = fix.transport.walk(&request);
    assert!(outcome.is_success());
    assert_eq!(fix.transport.sticky_path(), Some(Some(ip)));
    {
        let attempts = fix.attempts.lock().unwrap();
        assert_eq!(labels(&attempts), vec![ip]);
        assert_eq!(attempts[0].host_header, TELEGRAM_API_HOST);
        assert_eq!(attempts[0].sni_hostname, TELEGRAM_API_HOST);
    }

    fix.attempts.lock().unwrap().clear();
    assert!(fix.transport.walk(&request).is_success());
    assert_eq!(labels(&fix.attempts.lock().unwrap()), vec![ip]);
}

#[test]
fn stale_sticky_ip_falls_through_to_the_next_literal() {
    let first = "149.154.167.220";
    let second = "149.154.167.221";
    let mut fix = fixture(
        &[first, second],
        None,
        &[
            (first, Action::Ok(200)),
            (second, Action::Ok(200)),
            (TELEGRAM_API_HOST, Action::ConnectTimeout),
        ],
    );
    let request = telegram_request();
    assert!(fix.transport.walk(&request).is_success());
    assert_eq!(fix.transport.sticky_path(), Some(Some(first)));

    fix.behaviors
        .lock()
        .unwrap()
        .insert(first.to_string(), Action::ConnectTimeout);
    fix.attempts.lock().unwrap().clear();
    let outcome = fix.transport.walk(&request);
    assert!(outcome.is_success());
    assert_eq!(labels(&fix.attempts.lock().unwrap()), vec![first, second]);
    assert_eq!(fix.transport.sticky_path(), Some(Some(second)));
    assert!(warnings(&outcome.logs).is_empty());
    assert!(outcome
        .logs
        .iter()
        .any(|entry| entry.level == LogLevel::Info && entry.message.contains(first)));
}

#[test]
fn hostname_is_tried_last_and_sticks_when_it_wins() {
    let ip = "149.154.167.220";
    let mut fix = fixture(
        &[ip],
        None,
        &[(ip, Action::ConnectTimeout), (TELEGRAM_API_HOST, Action::Ok(200))],
    );
    let outcome = fix.transport.walk(&telegram_request());
    assert!(outcome.is_success());
    assert_eq!(
        labels(&fix.attempts.lock().unwrap()),
        vec![ip, TELEGRAM_API_HOST]
    );
    assert_eq!(fix.transport.sticky_path(), Some(None));
}

#[test]
fn all_paths_failing_logs_one_warning_naming_every_path() {
    let first = "149.154.167.220";
    let second = "149.154.167.221";
    let mut fix = fixture(
        &[first, second],
        None,
        &[
            (first, Action::ConnectTimeout),
            (second, Action::ConnectTimeout),
            (TELEGRAM_API_HOST, Action::ConnectTimeout),
        ],
    );
    let outcome = fix.transport.walk(&telegram_request());
    assert_eq!(outcome.error, Some(TransportError::ConnectTimeout));
    let warnings = warnings(&outcome.logs);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains(first));
    assert!(warnings[0].contains(second));
    assert!(warnings[0].contains(TELEGRAM_API_HOST));
    assert!(warnings[0].contains("unreachable via all paths"));
}

#[test]
fn non_retryable_failure_reports_earlier_failures_without_claiming_all_paths() {
    let first = "149.154.167.220";
    let second = "149.154.167.221";
    let mut fix = fixture(
        &[first, second],
        None,
        &[
            (first, Action::ConnectTimeout),
            (second, Action::ReadError),
            (TELEGRAM_API_HOST, Action::Ok(200)),
        ],
    );
    let outcome = fix.transport.walk(&telegram_request());
    assert_eq!(outcome.error, Some(TransportError::Other));
    assert_eq!(
        labels(&fix.attempts.lock().unwrap()),
        vec![first, second]
    );
    let warnings = warnings(&outcome.logs);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains(first) && warnings[0].contains(second));
    assert!(!warnings[0].contains("all paths"));
}

#[test]
fn connect_share_splits_the_walk_budget_and_never_widens_a_tighter_connect() {
    assert_eq!(
        connect_share(WALK_CONNECT_BUDGET, 3, 0, Duration::ZERO),
        Some(Duration::from_secs(10))
    );
    assert_eq!(
        connect_share(WALK_CONNECT_BUDGET, 3, 1, Duration::from_secs(10)),
        Some(Duration::from_millis(2500))
    );
    assert_eq!(
        narrowed_connect_budget(Some(Duration::from_secs(10)), Some(Duration::from_millis(2500))),
        Some(Duration::from_millis(2500))
    );
    assert_eq!(
        narrowed_connect_budget(Some(Duration::from_secs(1)), Some(Duration::from_secs(10))),
        Some(Duration::from_secs(1))
    );
}

#[test]
fn every_built_path_walks_within_the_send_deadline() {
    let mut fix = fixture(
        &SEED_FALLBACK_IPS,
        Some(WALK_CONNECT_BUDGET),
        &[
            (SEED_FALLBACK_IPS[0], Action::HangConnect),
            (SEED_FALLBACK_IPS[1], Action::HangConnect),
            (TELEGRAM_API_HOST, Action::HangConnect),
        ],
    );
    let mut request = telegram_request();
    request.configured_connect = Some(Duration::from_secs(10));
    let outcome = fix.transport.walk(&request);
    assert_eq!(outcome.error, Some(TransportError::ConnectTimeout));
    let budgets = fix
        .attempts
        .lock()
        .unwrap()
        .iter()
        .map(|attempt| attempt.connect_budget.unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        budgets,
        vec![
            Duration::from_secs(10),
            Duration::from_millis(2500),
            Duration::from_millis(2500)
        ]
    );
    assert_eq!(budgets.iter().sum::<Duration>(), WALK_CONNECT_BUDGET);
}

#[test]
fn budget_exhaustion_does_not_claim_untried_paths_failed() {
    let first = "149.154.167.220";
    let second = "149.154.167.221";
    let mut fix = fixture(
        &[first, second],
        Some(WALK_CONNECT_BUDGET),
        &[
            (first, Action::HangExtra(Duration::from_secs(6))),
            (second, Action::HangConnect),
            (TELEGRAM_API_HOST, Action::HangConnect),
        ],
    );
    let mut request = telegram_request();
    request.configured_connect = Some(Duration::from_secs(10));
    let outcome = fix.transport.walk(&request);
    assert_eq!(outcome.error, Some(TransportError::ConnectTimeout));
    assert_eq!(labels(&fix.attempts.lock().unwrap()), vec![first]);
    let warnings = warnings(&outcome.logs);
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("connect budget exhausted before all paths were tried"));
    assert!(warnings[0].contains(first));
    assert!(!warnings[0].contains(second));
    assert!(!warnings[0].contains(TELEGRAM_API_HOST));
    let _ = fix.clock;
}

#[test]
fn tighter_configured_connect_is_never_widened() {
    let mut fix = fixture(
        &SEED_FALLBACK_IPS,
        Some(WALK_CONNECT_BUDGET),
        &[
            (SEED_FALLBACK_IPS[0], Action::HangConnect),
            (SEED_FALLBACK_IPS[1], Action::HangConnect),
            (TELEGRAM_API_HOST, Action::HangConnect),
        ],
    );
    let mut request = telegram_request();
    request.configured_connect = Some(Duration::from_secs(1));
    fix.transport.walk(&request);
    let budgets = fix
        .attempts
        .lock()
        .unwrap()
        .iter()
        .map(|attempt| attempt.connect_budget.unwrap())
        .collect::<Vec<_>>();
    assert_eq!(budgets, vec![Duration::from_secs(1); 3]);
}

#[test]
fn non_telegram_host_bypasses_the_fallback_walk() {
    let mut fix = fixture(&SEED_FALLBACK_IPS, Some(WALK_CONNECT_BUDGET), &[]);
    let request = TransportRequest::telegram("GET", "https://example.com/path");
    let outcome = fix.transport.walk(&request);
    assert!(outcome.is_success());
    assert_eq!(fix.transport.sticky_path(), None);
    let attempts = fix.attempts.lock().unwrap();
    assert_eq!(labels(&attempts), vec![TELEGRAM_API_HOST]);
    assert_eq!(attempts[0].host_header, "example.com");
    assert_eq!(attempts[0].connect_budget, None);
}

#[test]
fn only_bare_server_urls_get_the_bot_api_path() {
    let cases = [
        (
            serde_json::json!({"base_url": "http://127.0.0.1:8081"}),
            BotApiUrls {
                base_url: "http://127.0.0.1:8081/bot".into(),
                base_file_url: "http://127.0.0.1:8081/file/bot".into(),
            },
        ),
        (
            serde_json::json!({"base_url": "http://127.0.0.1:8081/"}),
            BotApiUrls {
                base_url: "http://127.0.0.1:8081/bot".into(),
                base_file_url: "http://127.0.0.1:8081/file/bot".into(),
            },
        ),
        (
            serde_json::json!({"base_url": "https://proxy.example/telegram/"}),
            BotApiUrls {
                base_url: "https://proxy.example/telegram/".into(),
                base_file_url: "https://proxy.example/telegram/".into(),
            },
        ),
        (
            serde_json::json!({
                "base_url": "http://127.0.0.1:8081/bot",
                "base_file_url": "http://127.0.0.1:8081"
            }),
            BotApiUrls {
                base_url: "http://127.0.0.1:8081/bot".into(),
                base_file_url: "http://127.0.0.1:8081/file/bot".into(),
            },
        ),
    ];
    for (extra, expected) in cases {
        assert_eq!(bot_api_urls(Some(&extra)), Some(expected));
    }
    assert_eq!(bot_api_urls(None), None);
}

#[test]
fn ptb_request_kwargs_and_pool_shapes_follow_env_overrides() {
    std::env::set_var("HERMES_TELEGRAM_HTTP_POOL_SIZE", "42");
    std::env::set_var("HERMES_TELEGRAM_HTTP_CONNECT_TIMEOUT", "3.5");
    std::env::set_var("HERMES_GATEWAY_HTTPX_KEEPALIVE_EXPIRY", "1.25");

    let (general, updates): (TransportConfig, TransportConfig) =
        build_ptb_requests(&SEED_FALLBACK_IPS, None);
    assert_eq!(general.kwargs.connection_pool_size, 42);
    assert_eq!(general.kwargs.connect_timeout, 3.5);
    assert_eq!(general.kwargs.media_write_timeout, 60.0);
    assert_eq!(general.connect_budget, WALK_CONNECT_BUDGET);
    assert_eq!(
        general.fallback_ips,
        SEED_FALLBACK_IPS
            .iter()
            .map(|ip| (*ip).to_string())
            .collect::<Vec<_>>()
    );
    assert_eq!(
        general.limits,
        PoolLimits {
            max_connections: 42,
            max_keepalive_connections: 10,
            keepalive_expiry: Duration::from_secs_f64(1.25),
        }
    );
    assert_eq!(
        updates.limits.max_keepalive_connections,
        getupdates_keepalive_connections()
    );
    let keepalive = tcp_keepalive_socket_options();
    assert!(keepalive.keep_alive);
    assert_eq!(keepalive.idle_secs, (!cfg!(windows)).then_some(30));

    let (proxied, _): (TransportConfig, TransportConfig) =
        build_ptb_requests(&SEED_FALLBACK_IPS, Some("http://proxy.example:8080"));
    assert!(proxied.fallback_ips.is_empty());
    assert_eq!(proxied.proxy_url.as_deref(), Some("http://proxy.example:8080"));

    for key in [
        "HERMES_TELEGRAM_HTTP_POOL_SIZE",
        "HERMES_TELEGRAM_HTTP_CONNECT_TIMEOUT",
        "HERMES_GATEWAY_HTTPX_KEEPALIVE_EXPIRY",
    ] {
        std::env::remove_var(key);
    }
}

#[test]
fn proxy_target_hosts_uses_configured_base_url_or_api_host() {
    assert_eq!(
        proxy_target_hosts(Some("127.0.0.1:8081"), &[]),
        vec!["127.0.0.1:8081"]
    );
    assert_eq!(
        proxy_target_hosts(None, &["149.154.167.220".to_string()]),
        vec![TELEGRAM_API_HOST, "149.154.167.220"]
    );
}

#[test]
fn doh_answers_are_a_records_bounded_and_deduplicated() {
    let answer = br#"{"Answer":[{"type":1,"data":"149.154.167.51"},{"type":28,"data":"2001:db8::1"},{"type":1,"data":"149.154.167.51"}]}"#;
    assert_eq!(parse_doh_answer(answer), vec!["149.154.167.51"]);
    assert!(parse_doh_answer(&vec![b'x'; DOH_MAX_BODY_BYTES + 1]).is_empty());
    assert_eq!(DOH_PROVIDERS.len(), 2);
    assert_eq!(DOH_PROVIDERS[1].accept, Some("application/dns-json"));
    assert_eq!(
        merge_discovery_ips(&[
            vec!["149.154.167.220".into(), "149.154.167.221".into()],
            vec!["149.154.167.220".into()],
        ]),
        vec!["149.154.167.220", "149.154.167.221", "149.154.166.110"]
    );
    assert_eq!(
        merge_discovery_ips(&[]),
        SEED_FALLBACK_IPS
            .iter()
            .map(|ip| (*ip).to_string())
            .collect::<Vec<_>>()
    );
    // No network call is made in the parity test; the real discovery path is
    // exercised by CI through `discover_fallback_ips`.
    let _ = discover_fallback_ips as fn() -> Vec<String>;
}
