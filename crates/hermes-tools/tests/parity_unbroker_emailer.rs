//! Parity oracles for `optional-skills/security/unbroker/scripts/emailer.py`
//! @ a6d60ed (385 LOC) plus `tests/skills/test_unbroker_skill.py`.
//!
//! The SMTP/IMAP sockets are test doubles (allowed: fakes live in this
//! `tests/` file, never in production code). Every security property the
//! upstream hermetic tests pin is re-asserted here: recipient locking on
//! both lanes, STARTTLS-required login, no retry on downgrade or bad
//! certificates, verified-TLS upgrade order, and domain-scoped link picks.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use hermes_tools::unbroker_emailer::{
    available, broker_addresses, broker_domains, browser_send_payload, extract_verification_link,
    fetch_recent, find_verification_link, imap_settings, link_from_messages, message_text,
    parse_email_bytes, respect_rate_limit, send, smtp_settings, split_subject_body, Broker,
    BrokerDeletion, BrokerLink, BrokerOptout, BrokerSearch, EmailerError, ImapError, ImapSession,
    InboxMessage, SendOptions, SendSeams, SmtpError, SmtpSession,
};

fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

fn gmail_env() -> BTreeMap<String, String> {
    env(&[
        ("EMAIL_ADDRESS", "agent@gmail.com"),
        ("EMAIL_PASSWORD", "p"),
    ])
}

fn radaris() -> Broker {
    Broker {
        id: "radaris".to_string(),
        optout: BrokerOptout {
            email: Some("privacy@radaris.example".to_string()),
            ..Default::default()
        },
        search: None,
    }
}

// --- settings inference -----------------------------------------------------

#[test]
fn smtp_settings_infer_gmail_defaults() {
    let settings = smtp_settings(&gmail_env()).expect("gmail infers");
    assert_eq!(settings.host, "smtp.gmail.com");
    assert_eq!(settings.port, 587);
    assert_eq!(settings.address, "agent@gmail.com");
}

#[test]
fn imap_settings_infer_gmail_defaults() {
    let settings = imap_settings(&gmail_env()).expect("gmail infers");
    assert_eq!(settings.host, "imap.gmail.com");
    assert_eq!(settings.port, 993);
}

#[test]
fn settings_need_credentials() {
    assert!(smtp_settings(&env(&[])).is_none());
    assert!(imap_settings(&env(&[])).is_none());
    assert!(smtp_settings(&env(&[("EMAIL_ADDRESS", "a@gmail.com")])).is_none());
    assert!(imap_settings(&env(&[("EMAIL_PASSWORD", "p")])).is_none());
}

#[test]
fn settings_reject_unknown_provider_without_explicit_host() {
    let unknown = env(&[
        ("EMAIL_ADDRESS", "agent@corp.example"),
        ("EMAIL_PASSWORD", "p"),
    ]);
    assert!(smtp_settings(&unknown).is_none());
    assert!(imap_settings(&unknown).is_none());
    let explicit = env(&[
        ("EMAIL_ADDRESS", "agent@corp.example"),
        ("EMAIL_PASSWORD", "p"),
        ("EMAIL_SMTP_HOST", "mail.corp.example"),
        ("EMAIL_SMTP_PORT", "465"),
        ("EMAIL_IMAP_HOST", "imap.corp.example"),
    ]);
    let smtp = smtp_settings(&explicit).expect("explicit host");
    assert_eq!((smtp.host.as_str(), smtp.port), ("mail.corp.example", 465));
    let imap = imap_settings(&explicit).expect("explicit host");
    assert_eq!((imap.host.as_str(), imap.port), ("imap.corp.example", 993));
}

#[test]
fn availability_flags_match_settings() {
    let both = available(&gmail_env());
    assert!(both.smtp && both.imap);
    let none = available(&env(&[]));
    assert!(!none.smtp && !none.imap);
}

// --- broker addresses -------------------------------------------------------

#[test]
fn broker_addresses_collect_primary_deletion_and_mailto() {
    let broker = Broker {
        id: "x".to_string(),
        optout: BrokerOptout {
            email: Some("Privacy@X.example".to_string()),
            deletion: Some(BrokerDeletion {
                email: Some("privacy@x.example".to_string()),
            }),
            links: vec![
                BrokerLink {
                    url: "mailto:extra@x.example?subject=hi".to_string(),
                },
                BrokerLink {
                    url: "https://x.example/optout".to_string(),
                },
            ],
            ..Default::default()
        },
        search: None,
    };
    assert_eq!(
        broker_addresses(&broker),
        vec![
            "Privacy@X.example".to_string(),
            "extra@x.example".to_string(),
        ]
    );
}

// --- subject split ----------------------------------------------------------

#[test]
fn split_subject_body_uses_first_line_header() {
    let (subject, body) = split_subject_body("Subject: Remove my listing\n\nBody here");
    assert_eq!(subject, "Remove my listing");
    assert_eq!(body, "Body here");
}

#[test]
fn split_subject_body_defaults_without_header() {
    let (subject, body) = split_subject_body("just a body");
    assert_eq!(subject, "Data removal request");
    assert_eq!(body, "just a body");
}

// --- fake SMTP --------------------------------------------------------------

#[derive(Debug, Default)]
struct SmtpLog {
    constructed: usize,
    ehlo_calls: usize,
    starttls_calls: usize,
    logins: Vec<(String, String)>,
    sent: Vec<String>,
}

#[derive(Debug, Clone)]
struct FakeSmtp {
    log: Rc<RefCell<SmtpLog>>,
    tls: bool,
    starttls_err: Option<SmtpError>,
    login_err: Option<SmtpError>,
    send_err: Option<SmtpError>,
    fail_count: Rc<RefCell<usize>>,
    fail_first_sends: usize,
}

impl FakeSmtp {
    fn clean(log: Rc<RefCell<SmtpLog>>, tls: bool) -> Self {
        Self {
            log,
            tls,
            starttls_err: None,
            login_err: None,
            send_err: None,
            fail_count: Rc::new(RefCell::new(0)),
            fail_first_sends: 0,
        }
    }
}

impl SmtpSession for FakeSmtp {
    fn ehlo(&mut self) -> Result<(), SmtpError> {
        self.log.borrow_mut().ehlo_calls += 1;
        Ok(())
    }
    fn starttls(&mut self) -> Result<(), SmtpError> {
        self.log.borrow_mut().starttls_calls += 1;
        if let Some(err) = self.starttls_err.clone() {
            return Err(err);
        }
        self.tls = true;
        Ok(())
    }
    fn login(&mut self, user: &str, password: &str) -> Result<(), SmtpError> {
        if let Some(err) = self.login_err.clone() {
            return Err(err);
        }
        self.log
            .borrow_mut()
            .logins
            .push((user.to_string(), password.to_string()));
        Ok(())
    }
    fn send_message(&mut self, raw: &str) -> Result<(), SmtpError> {
        if let Some(err) = self.send_err.clone() {
            return Err(err);
        }
        let mut n = self.fail_count.borrow_mut();
        if *n < self.fail_first_sends {
            *n += 1;
            return Err(SmtpError::Transient("421 busy".to_string()));
        }
        self.log.borrow_mut().sent.push(raw.to_string());
        Ok(())
    }
    fn is_tls(&self) -> bool {
        self.tls
    }
}

fn send_now(
    broker: &Broker,
    body: &str,
    to: Option<&str>,
    env_map: &BTreeMap<String, String>,
    open: impl FnMut(&str, u16) -> Result<FakeSmtp, SmtpError>,
    opts: &SendOptions,
    sleeps: &mut Vec<f64>,
    clock: &mut f64,
) -> Result<hermes_tools::unbroker_emailer::SendReceipt, EmailerError> {
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let state = tmp.path().join("email-rate.json");
    let mut sleep = |d: f64| sleeps.push(d);
    let mut now = || *clock;
    send(
        broker,
        body,
        to,
        env_map,
        open,
        opts,
        SendSeams {
            sleep: &mut sleep,
            now: &mut now,
            rate_state: Some(&state),
        },
    )
}

// --- send: recipient lock ----------------------------------------------------

#[test]
fn send_locks_recipient_to_broker() {
    let broker = radaris();
    let log = Rc::new(RefCell::new(SmtpLog::default()));
    let mut sleeps = Vec::new();
    let mut clock = 1000.0;
    let l = log.clone();
    let out = send_now(
        &broker,
        "Subject: Remove my listing\n\nBody here",
        None,
        &gmail_env(),
        move |_, _| {
            l.borrow_mut().constructed += 1;
            Ok(FakeSmtp::clean(l.clone(), false))
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect("send");
    assert_eq!(out.to, "privacy@radaris.example");
    assert_eq!(out.from, "agent@gmail.com");
    assert_eq!(out.subject, "Remove my listing");
    assert_eq!(out.attempts, 1);
    assert!(!out.message_id.is_empty());
    let sent = log.borrow().sent.clone();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].contains("Subject: Remove my listing"));
    assert!(sent[0].contains("Body here"));
    assert!(sent[0].contains("privacy@radaris.example"));

    let mut sleeps2 = Vec::new();
    let mut clock2 = 2000.0;
    let err = send_now(
        &broker,
        "Subject: x\n\nb",
        Some("victim@example.com"),
        &gmail_env(),
        move |_, _| {
            Ok(FakeSmtp::clean(
                Rc::new(RefCell::new(SmtpLog::default())),
                false,
            ))
        },
        &SendOptions::default(),
        &mut sleeps2,
        &mut clock2,
    )
    .expect_err("arbitrary recipient must be refused");
    assert!(matches!(err, EmailerError::RecipientNotAllowed { .. }));
}

#[test]
fn send_needs_configuration_and_recipient() {
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let err = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &env(&[]),
        move |_, _| {
            Ok(FakeSmtp::clean(
                Rc::new(RefCell::new(SmtpLog::default())),
                false,
            ))
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect_err("unconfigured");
    assert_eq!(err, EmailerError::SmtpNotConfigured);

    let empty = Broker {
        id: "x".to_string(),
        ..Default::default()
    };
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let err = send_now(
        &empty,
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            Ok(FakeSmtp::clean(
                Rc::new(RefCell::new(SmtpLog::default())),
                false,
            ))
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect_err("no recipient");
    assert_eq!(err, EmailerError::NoRecipient("x".to_string()));
}

// --- send: TLS policy -------------------------------------------------------

#[test]
fn send_refuses_login_when_starttls_is_stripped() {
    let log = Rc::new(RefCell::new(SmtpLog::default()));
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let l = log.clone();
    let err = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            l.borrow_mut().constructed += 1;
            let mut s = FakeSmtp::clean(l.clone(), false);
            s.starttls_err = Some(SmtpError::TlsNotOffered(
                "server did not offer STARTTLS on a plaintext connection. Refusing to log in: the account password and the request would go out unencrypted.".to_string(),
            ));
            Ok(s)
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect_err("downgrade must fail");
    assert!(matches!(err, EmailerError::TlsNotOffered(_)));
    let log = log.borrow();
    assert!(log.logins.is_empty());
    assert_eq!(log.constructed, 1);
    assert!(sleeps.is_empty());
}

#[test]
fn send_accepts_already_tls_connection() {
    let log = Rc::new(RefCell::new(SmtpLog::default()));
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let l = log.clone();
    let out = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            l.borrow_mut().constructed += 1;
            Ok(FakeSmtp::clean(l.clone(), true))
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect("already-TLS sends");
    assert_eq!(out.attempts, 1);
    let log = log.borrow();
    assert_eq!(log.sent.len(), 1);
    assert_eq!(log.starttls_calls, 0);
}

#[test]
fn send_does_not_retry_certificate_failure() {
    let log = Rc::new(RefCell::new(SmtpLog::default()));
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let l = log.clone();
    let err = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            l.borrow_mut().constructed += 1;
            let mut s = FakeSmtp::clean(l.clone(), false);
            s.starttls_err = Some(SmtpError::CertFailed(
                "certificate verify failed: self-signed certificate".to_string(),
            ));
            Ok(s)
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect_err("bad cert must fail");
    assert!(
        matches!(&err, EmailerError::CertVerificationFailed(m) if m.contains("certificate verify failed"))
    );
    let log = log.borrow();
    assert!(log.logins.is_empty());
    assert_eq!(log.constructed, 1);
    assert!(sleeps.is_empty());
}

#[test]
fn send_upgrades_plaintext_before_login() {
    let log = Rc::new(RefCell::new(SmtpLog::default()));
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let l = log.clone();
    send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            l.borrow_mut().constructed += 1;
            Ok(FakeSmtp::clean(l.clone(), false))
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect("upgrade then send");
    let log = log.borrow();
    assert_eq!(log.starttls_calls, 1);
    assert_eq!(log.ehlo_calls, 2);
    assert_eq!(log.logins.len(), 1);
}

// --- send: retry classification ----------------------------------------------

#[test]
fn send_retries_transient_then_succeeds_with_backoff() {
    let log = Rc::new(RefCell::new(SmtpLog::default()));
    let fail_count = Rc::new(RefCell::new(0usize));
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let l = log.clone();
    let fc = fail_count.clone();
    let out = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            l.borrow_mut().constructed += 1;
            let mut s = FakeSmtp::clean(l.clone(), true);
            s.fail_count = fc.clone();
            s.fail_first_sends = 1;
            Ok(s)
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect("retry succeeds");
    assert_eq!(out.attempts, 2);
    assert_eq!(sleeps, vec![1.0]);
    assert_eq!(log.borrow().sent.len(), 1);
}

#[test]
fn send_permanent_refusal_does_not_retry() {
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let err = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            let mut s = FakeSmtp::clean(Rc::new(RefCell::new(SmtpLog::default())), true);
            s.login_err = Some(SmtpError::Permanent("535 auth failed".to_string()));
            Ok(s)
        },
        &SendOptions::default(),
        &mut sleeps,
        &mut clock,
    )
    .expect_err("auth failure is permanent");
    assert!(matches!(err, EmailerError::SmtpPermanent(_)));
    assert!(sleeps.is_empty());
}

#[test]
fn send_exhausts_transient_retries() {
    let mut sleeps = Vec::new();
    let mut clock = 0.0;
    let opts = SendOptions {
        min_interval_secs: 0.0,
        max_retries: 1,
    };
    let err = send_now(
        &radaris(),
        "Subject: s\n\nb",
        None,
        &gmail_env(),
        move |_, _| {
            let mut s = FakeSmtp::clean(Rc::new(RefCell::new(SmtpLog::default())), true);
            s.send_err = Some(SmtpError::Transient("421 busy".to_string()));
            Ok(s)
        },
        &opts,
        &mut sleeps,
        &mut clock,
    )
    .expect_err("retries run out");
    assert_eq!(
        err,
        EmailerError::SmtpFailed {
            attempts: 2,
            message: "421 busy".to_string(),
        }
    );
    assert_eq!(sleeps, vec![1.0]);
}

// --- browser lane ------------------------------------------------------------

#[test]
fn browser_send_payload_is_recipient_locked() {
    let broker = radaris();
    let payload = browser_send_payload(&broker, "Subject: Remove my listing\n\nBody here", None)
        .expect("payload");
    assert_eq!(payload.to, "privacy@radaris.example");
    assert_eq!(payload.subject, "Remove my listing");
    assert!(payload.body.contains("Body here"));
    let err = browser_send_payload(&broker, "Subject: x\n\nb", Some("victim@example.com"))
        .expect_err("browser lane refuses strangers");
    assert!(matches!(err, EmailerError::RecipientNotAllowed { .. }));
}

// --- rate limit -----------------------------------------------------------------

#[test]
fn rate_limit_sleeps_remainder_then_stamps() {
    let dir = tempfile::TempDir::new().expect("tempdir");
    let state = dir.path().join("email-rate.json");
    std::fs::write(&state, r#"{"last": 100.0}"#).expect("seed");
    let mut sleeps = Vec::new();
    let mut now = || 110.0;
    respect_rate_limit(60.0, &mut |d| sleeps.push(d), &mut now, Some(&state));
    assert_eq!(sleeps, vec![50.0]);
    let raw = std::fs::read_to_string(&state).expect("stamp");
    assert!(raw.contains("\"last\""));

    let mut sleeps = Vec::new();
    let mut now = || 1000.0;
    respect_rate_limit(60.0, &mut |d| sleeps.push(d), &mut now, Some(&state));
    assert!(sleeps.is_empty());
}

// --- message parsing ------------------------------------------------------------

#[test]
fn message_text_reads_singlepart_and_multipart() {
    let raw = b"From: a@x.example\r\nSubject: hi\r\nContent-Type: text/plain\r\n\r\nhello world";
    assert_eq!(message_text(raw), "hello world");

    let raw = b"From: a@x.example\r\nContent-Type: multipart/alternative; boundary=XYZ\r\n\r\n--XYZ\r\nContent-Type: text/plain\r\n\r\nplain part\r\n--XYZ\r\nContent-Type: text/html\r\n\r\n<html>html part</html>\r\n--XYZ--\r\n";
    assert_eq!(message_text(raw), "plain part\n<html>html part</html>");

    let raw = b"From: a@x.example\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\naGVsbG8gd29ybGQ=\r\n";
    assert_eq!(message_text(raw).trim(), "hello world");

    let raw = b"From: a@x.example\r\nContent-Type: text/plain\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\nhello=20world=21\r\n";
    assert_eq!(message_text(raw).trim(), "hello world!");
}

#[test]
fn parse_email_bytes_reads_headers() {
    let raw = b"From: no-reply@spokeo.com\r\nSubject: Confirm your opt out\r\nDate: Mon, 01 Jan 2024 00:00:00 +0000\r\nContent-Type: text/plain\r\n\r\nbody";
    let parsed = parse_email_bytes(raw);
    assert_eq!(parsed.from, "no-reply@spokeo.com");
    assert_eq!(parsed.subject, "Confirm your opt out");
    assert!(!parsed.date.is_empty());
    assert_eq!(parsed.text, "body");
}

// --- domains and links ------------------------------------------------------------

#[test]
fn broker_domains_use_registrable_tails() {
    let broker = Broker {
        id: "spokeo".to_string(),
        optout: BrokerOptout {
            email: Some("privacy@spokeo.com".to_string()),
            url: Some("https://www.spokeo.com/optout".to_string()),
            ..Default::default()
        },
        search: Some(BrokerSearch {
            url: Some("https://www.spokeo.com/".to_string()),
        }),
    };
    assert_eq!(broker_domains(&broker), vec!["spokeo.com".to_string()]);
}

#[test]
fn verification_link_is_domain_scoped() {
    let broker = Broker {
        id: "spokeo".to_string(),
        optout: BrokerOptout {
            url: Some("https://www.spokeo.com/optout".to_string()),
            ..Default::default()
        },
        search: Some(BrokerSearch {
            url: Some("https://www.spokeo.com/".to_string()),
        }),
    };
    let phish = InboxMessage {
        from: "phisher@evil.example".to_string(),
        subject: "verify now".to_string(),
        date: "".to_string(),
        text: "click https://evil.example/optout/verify?x=1".to_string(),
    };
    let real = InboxMessage {
        from: "no-reply@spokeo.com".to_string(),
        subject: "Confirm your opt out".to_string(),
        date: "".to_string(),
        text: "Confirm here: https://www.spokeo.com/optout/verify/abc123".to_string(),
    };
    let hit = link_from_messages(&[phish.clone(), real.clone()], &broker).expect("real link");
    assert_eq!(hit.link, "https://www.spokeo.com/optout/verify/abc123");
    assert_eq!(hit.from, "no-reply@spokeo.com");
    assert!(link_from_messages(&[phish], &broker).is_none());
    assert!(
        extract_verification_link("no links here", &broker).is_none(),
        "link-free body yields nothing"
    );
}

// --- fake IMAP ----------------------------------------------------------------------

#[derive(Debug)]
struct FakeImap {
    ids: Vec<String>,
    bodies: BTreeMap<String, Vec<u8>>,
    selected: bool,
    logged_out: Rc<RefCell<bool>>,
}

impl ImapSession for FakeImap {
    fn login(&mut self, _user: &str, _password: &str) -> Result<(), ImapError> {
        Ok(())
    }
    fn select_inbox_readonly(&mut self) -> Result<(), ImapError> {
        self.selected = true;
        Ok(())
    }
    fn search_since(&mut self, _since: &str) -> Result<Vec<String>, ImapError> {
        Ok(self.ids.clone())
    }
    fn fetch_rfc822(&mut self, id: &str) -> Result<Option<Vec<u8>>, ImapError> {
        Ok(self.bodies.get(id).cloned())
    }
    fn logout(&mut self) {
        *self.logged_out.borrow_mut() = true;
    }
}

fn spokeo() -> Broker {
    Broker {
        id: "spokeo".to_string(),
        optout: BrokerOptout {
            url: Some("https://www.spokeo.com/optout".to_string()),
            ..Default::default()
        },
        search: Some(BrokerSearch {
            url: Some("https://www.spokeo.com/".to_string()),
        }),
    }
}

#[test]
fn fetch_recent_empty_search_yields_nothing() {
    let logged_out = Rc::new(RefCell::new(false));
    let l = logged_out.clone();
    let messages = fetch_recent(&gmail_env(), 3, 30, move |_, _| {
        Ok::<FakeImap, ImapError>(FakeImap {
            ids: Vec::new(),
            bodies: BTreeMap::new(),
            selected: false,
            logged_out: l.clone(),
        })
    })
    .expect("empty inbox");
    assert!(messages.is_empty());
    assert!(*logged_out.borrow());
}

#[test]
fn fetch_recent_returns_newest_first_with_limit() {
    let logged_out = Rc::new(RefCell::new(false));
    let mut bodies = BTreeMap::new();
    for n in 1..=3 {
        bodies.insert(
            n.to_string(),
            format!(
                "From: a@spokeo.com\r\nSubject: m{n}\r\n\r\nhttps://www.spokeo.com/optout/v{n}"
            )
            .into_bytes(),
        );
    }
    let l = logged_out.clone();
    let messages = fetch_recent(&gmail_env(), 3, 2, move |_, _| {
        Ok::<FakeImap, ImapError>(FakeImap {
            ids: vec!["1".to_string(), "2".to_string(), "3".to_string()],
            bodies: bodies.clone(),
            selected: false,
            logged_out: l.clone(),
        })
    })
    .expect("fetch");
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0].subject, "m3");
    assert_eq!(messages[1].subject, "m2");
    assert!(*logged_out.borrow());
}

#[test]
fn find_verification_link_polls_inbox() {
    let logged_out = Rc::new(RefCell::new(false));
    let mut bodies = BTreeMap::new();
    bodies.insert(
        "9".to_string(),
        b"From: no-reply@spokeo.com\r\nSubject: Confirm\r\nContent-Type: text/plain\r\n\r\nConfirm here: https://www.spokeo.com/optout/verify/abc123".to_vec(),
    );
    let l = logged_out.clone();
    let hit = find_verification_link(&spokeo(), &gmail_env(), 3, move |_, _| {
        Ok::<FakeImap, ImapError>(FakeImap {
            ids: vec!["9".to_string()],
            bodies: bodies.clone(),
            selected: false,
            logged_out: l.clone(),
        })
    })
    .expect("poll")
    .expect("link found");
    assert_eq!(hit.link, "https://www.spokeo.com/optout/verify/abc123");
    assert!(*logged_out.borrow());
}
