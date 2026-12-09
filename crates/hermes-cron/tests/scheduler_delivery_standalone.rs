//! Parity tests for `cron/scheduler_delivery_standalone.py` @ a6d60ed.
//!
//! Upstream tests: `tests/cron/test_cron_standalone_queue_gates.py`,
//! `test_cron_standalone_no_duplicate_replay.py`,
//! `test_cron_reconnect_only_rejection.py`, and the `compute_obligation_id`
//! contract in `tests/gateway/test_delivery_ledger.py`.
//!
//! The send and ledger dependencies are real seams: the test doubles below
//! record calls, while every gate, timeout, error classification, session key
//! and note comes from the ported module.

use std::cell::RefCell;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use hermes_cron::scheduler_delivery_standalone::{
    compute_obligation_id, delivery_state, is_reconnect_only, media_scaled_timeout,
    queue_for_live_reconnect, request_never_left, standalone_send, DeliveryLedger, ErrorChain,
    MediaFile, Obligation, StandaloneSendResult, StandaloneSender, TargetDelivery,
    PRE_SEND_LIVE_REJECTIONS,
};

fn target() -> TargetDelivery {
    TargetDelivery {
        job_id: "job-1".to_owned(),
        where_label: "telegram:-100:42".to_owned(),
        platform_name: "telegram".to_owned(),
        chat_id: "-100".to_owned(),
        thread_id: Some("42".to_owned()),
        notify_delivery: true,
        force_document: false,
        ..Default::default()
    }
}

#[derive(Default)]
struct RecordingLedger {
    enabled: bool,
    fail: bool,
    rows: RefCell<Vec<Obligation>>,
    failed: RefCell<Vec<(String, String)>>,
}

impl DeliveryLedger for RecordingLedger {
    fn enabled(&self) -> bool {
        self.enabled
    }

    fn record_obligation(&self, obligation: &Obligation) -> Result<(), String> {
        if self.fail {
            return Err("db unavailable".to_owned());
        }
        self.rows.borrow_mut().push(obligation.clone());
        Ok(())
    }

    fn mark_failed(&self, id: &str, error: &str) -> Result<(), String> {
        self.failed
            .borrow_mut()
            .push((id.to_owned(), error.to_owned()));
        Ok(())
    }
}

type SchedulerCalls = Arc<Mutex<Vec<(String, Option<String>)>>>;

struct RecordingScheduler {
    calls: SchedulerCalls,
}

impl RecordingScheduler {
    fn new() -> (Self, SchedulerCalls) {
        let calls = Arc::new(Mutex::new(Vec::new()));
        (
            Self {
                calls: Arc::clone(&calls),
            },
            calls,
        )
    }
}

impl StandaloneSender for RecordingScheduler {
    fn send(
        &self,
        _target: &TargetDelivery,
        _content: &str,
        _media: &[MediaFile],
        _notify: bool,
        _force_document: bool,
    ) -> Result<StandaloneSendResult, ErrorChain> {
        Ok(StandaloneSendResult::default())
    }
}

// --- live rejection classification -------------------------------------------------------------

#[test]
fn reconnect_only_error_is_trimmed_and_case_insensitive() {
    assert!(is_reconnect_only(Some("send_path_degraded")));
    assert!(is_reconnect_only(Some("  SEND_PATH_DEGRADED\n")));
    assert!(!is_reconnect_only(Some("Not connected")));
    assert!(!is_reconnect_only(None));
    assert_eq!(PRE_SEND_LIVE_REJECTIONS, ["Not connected"]);
}

#[test]
fn request_never_left_walks_causes_and_contexts() {
    let connect = ErrorChain {
        name: "ConnectError".to_owned(),
        ..Default::default()
    };
    let wrapped = ErrorChain {
        name: "NetworkError".to_owned(),
        cause: Some(Box::new(connect)),
        ..Default::default()
    };
    assert!(request_never_left(&wrapped));
    assert!(!request_never_left(&ErrorChain {
        name: "TimedOut".to_owned(),
        ..Default::default()
    }));
}

// --- queue gates --------------------------------------------------------------------------------

#[test]
fn retryable_pre_send_rejection_queues_one_failed_obligation() {
    let mut t = target();
    t.live_error = Some("Not connected".to_owned());
    t.live_retryable = true;
    t.adapter_profile = Some("primary".to_owned());
    let (scheduler, calls) = RecordingScheduler::new();
    t.flood_scheduler = Some(Arc::new(move |platform, profile| {
        scheduler
            .calls
            .lock()
            .unwrap()
            .push((platform.to_owned(), profile.map(str::to_owned)));
    }));
    t.has_loop = true;
    let ledger = RecordingLedger {
        enabled: true,
        ..Default::default()
    };
    let mut errors = Vec::new();

    let outcome = queue_for_live_reconnect(&t, "the report", &[], &ledger, &mut errors).unwrap();

    let obligation = outcome.obligation.expect("queued");
    assert_eq!(obligation.session_key, "cron:telegram:-100:42");
    assert_eq!(obligation.platform, "telegram");
    assert_eq!(obligation.chat_id, "-100");
    assert_eq!(obligation.thread_id.as_deref(), Some("42"));
    assert_eq!(obligation.content, "the report");
    assert_eq!(obligation.adapter_profile.as_deref(), Some("primary"));
    assert_eq!(obligation.error, "Not connected");
    assert_eq!(
        ledger.rows.borrow().as_slice(),
        std::slice::from_ref(&obligation)
    );
    assert_eq!(
        ledger.failed.borrow().as_slice(),
        &[(obligation.id.clone(), "Not connected".to_owned())]
    );
    assert!(outcome
        .note
        .as_deref()
        .unwrap()
        .contains("queued text for telegram:-100:42"));
    assert_eq!(errors, vec![outcome.note.clone().unwrap()]);
    assert_eq!(
        calls.lock().unwrap().as_slice(),
        &[("telegram".to_owned(), Some("primary".to_owned()))]
    );
}

#[test]
fn same_wording_without_retryable_verdict_queues_nothing() {
    let mut t = target();
    t.live_error = Some("Not connected".to_owned());
    t.live_retryable = false;
    let ledger = RecordingLedger {
        enabled: true,
        ..Default::default()
    };
    let mut errors = Vec::new();

    let outcome = queue_for_live_reconnect(&t, "the report", &[], &ledger, &mut errors).unwrap();

    assert!(outcome.obligation.is_none());
    assert!(outcome.note.is_none());
    assert!(errors.is_empty());
    assert!(ledger.rows.borrow().is_empty());
}

#[test]
fn reconnect_only_rejection_queues_without_the_adapter_flag() {
    let mut t = target();
    t.live_error = Some("send_path_degraded".to_owned());
    t.live_retryable = false;
    let ledger = RecordingLedger {
        enabled: true,
        ..Default::default()
    };

    let outcome =
        queue_for_live_reconnect(&t, "the report", &[], &ledger, &mut Vec::new()).unwrap();

    assert_eq!(
        outcome.obligation.unwrap().error,
        "send_path_degraded".to_owned()
    );
}

#[test]
fn disabled_or_failing_ledger_queues_nothing_and_adds_no_note() {
    let mut t = target();
    t.live_error = Some("send_path_degraded".to_owned());
    let disabled = RecordingLedger::default();
    let mut errors = Vec::new();
    let outcome = queue_for_live_reconnect(&t, "the report", &[], &disabled, &mut errors).unwrap();
    assert!(outcome.obligation.is_none());
    assert!(outcome.note.is_none());
    assert!(errors.is_empty());

    let failing = RecordingLedger {
        enabled: true,
        fail: true,
        ..Default::default()
    };
    let outcome = queue_for_live_reconnect(&t, "the report", &[], &failing, &mut errors);
    assert!(outcome.is_err());
    assert!(errors.is_empty());
}

#[test]
fn queueing_without_a_loop_handle_keeps_the_row_but_arms_no_drain() {
    let mut t = target();
    t.live_error = Some("send_path_degraded".to_owned());
    t.has_loop = false;
    let (scheduler, calls) = RecordingScheduler::new();
    t.flood_scheduler = Some(Arc::new(move |platform, profile| {
        scheduler
            .calls
            .lock()
            .unwrap()
            .push((platform.to_owned(), profile.map(str::to_owned)));
    }));
    let ledger = RecordingLedger {
        enabled: true,
        ..Default::default()
    };

    let outcome =
        queue_for_live_reconnect(&t, "the report", &[], &ledger, &mut Vec::new()).unwrap();

    assert!(outcome.obligation.is_some());
    assert!(calls.lock().unwrap().is_empty());
}

#[test]
fn attachments_are_reported_as_not_queued() {
    let mut t = target();
    t.live_error = Some("send_path_degraded".to_owned());
    let ledger = RecordingLedger {
        enabled: true,
        ..Default::default()
    };
    let media = vec![MediaFile::default(), MediaFile::default()];

    let outcome =
        queue_for_live_reconnect(&t, "the report", &media, &ledger, &mut Vec::new()).unwrap();

    assert_eq!(
        outcome.note.unwrap(),
        "queued text for telegram:-100:42 for redelivery once the live adapter reconnects \
         (2 attachment(s) not queued)"
    );
}

#[test]
fn obligation_id_is_stable_and_scoped_to_session_and_content() {
    let a = compute_obligation_id("cron:telegram:-100:42", "job:job-1", "the report");
    assert_eq!(a.len(), 24);
    assert!(a
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));
    assert_eq!(
        a,
        compute_obligation_id("cron:telegram:-100:42", "job:job-1", "the report")
    );
    assert_ne!(
        a,
        compute_obligation_id("cron:telegram:-100:43", "job:job-1", "the report")
    );
    assert_ne!(
        a,
        compute_obligation_id("cron:telegram:-100:42", "job:job-2", "the report")
    );
    assert_ne!(
        a,
        compute_obligation_id("cron:telegram:-100:42", "job:job-1", "other")
    );
}

// --- standalone send gates -----------------------------------------------------------------------

struct TestSender {
    result: Result<StandaloneSendResult, ErrorChain>,
    calls: Arc<Mutex<usize>>,
}

impl StandaloneSender for TestSender {
    fn send(
        &self,
        _target: &TargetDelivery,
        _content: &str,
        _media: &[MediaFile],
        _notify: bool,
        _force_document: bool,
    ) -> Result<StandaloneSendResult, ErrorChain> {
        *self.calls.lock().unwrap() += 1;
        match &self.result {
            Ok(value) => Ok(value.clone()),
            Err(err) => Err(err.clone()),
        }
    }
}

#[test]
fn shutdown_and_empty_payload_skip_before_the_sender_runs() {
    let calls = Arc::new(Mutex::new(0));
    let sender: Arc<dyn StandaloneSender> = Arc::new(TestSender {
        result: Ok(StandaloneSendResult::default()),
        calls: Arc::clone(&calls),
    });
    let mut t = target();
    t.where_label = "telegram:-100".to_owned();

    let outcome = standalone_send(&mut t, "the report", &[], 60.0, true, Arc::clone(&sender));
    assert_eq!(
        outcome.error.as_deref(),
        Some("delivery to telegram:-100 skipped — interpreter is shutting down")
    );
    assert!(!t.standalone_in_flight);

    let outcome = standalone_send(&mut t, "   ", &[], 60.0, false, Arc::clone(&sender));
    assert_eq!(
        outcome.error.as_deref(),
        Some("standalone send skipped (empty text and no media) for telegram:-100")
    );
    assert_eq!(*calls.lock().unwrap(), 0);
}

#[test]
fn timeout_marks_the_payload_in_flight_not_definitive() {
    struct Hanging;
    impl StandaloneSender for Hanging {
        fn send(
            &self,
            _target: &TargetDelivery,
            _content: &str,
            _media: &[MediaFile],
            _notify: bool,
            _force_document: bool,
        ) -> Result<StandaloneSendResult, ErrorChain> {
            thread::sleep(Duration::from_secs(2));
            Ok(StandaloneSendResult::default())
        }
    }

    let mut t = target();
    t.where_label = "telegram:-100".to_owned();
    let outcome = standalone_send(&mut t, "the report", &[], 0.05, false, Arc::new(Hanging));
    assert!(outcome.result.is_none());
    assert_eq!(
        outcome.error.as_deref(),
        Some("standalone send to telegram:-100 timed out after 0.05s (the send may still be in flight)")
    );
    assert!(t.standalone_in_flight);
}

#[test]
fn a_proven_connect_failure_is_definitive_but_a_lost_answer_is_not() {
    let calls = Arc::new(Mutex::new(0));
    let mut t = target();
    t.where_label = "telegram:-100".to_owned();
    let refused: Arc<dyn StandaloneSender> = Arc::new(TestSender {
        result: Err(ErrorChain {
            name: "ConnectError".to_owned(),
            ..Default::default()
        }),
        calls: Arc::clone(&calls),
    });
    let outcome = standalone_send(&mut t, "the report", &[], 60.0, false, Arc::clone(&refused));
    assert_eq!(
        outcome.error.as_deref(),
        Some("delivery to telegram:-100 failed: ConnectError")
    );
    assert!(!t.standalone_in_flight);

    let lost: Arc<dyn StandaloneSender> = Arc::new(TestSender {
        result: Err(ErrorChain {
            name: "TimedOut".to_owned(),
            ..Default::default()
        }),
        calls: Arc::clone(&calls),
    });
    let outcome = standalone_send(&mut t, "the report", &[], 60.0, false, lost);
    assert!(outcome.error.unwrap().contains("failed: TimedOut"));
    assert!(t.standalone_in_flight);
    assert_eq!(*calls.lock().unwrap(), 2);
}

#[test]
fn the_live_notify_and_document_flags_reach_the_standalone_sender() {
    #[derive(Clone)]
    struct FlagSender {
        seen: Arc<Mutex<Vec<(bool, bool, String)>>>,
    }
    impl StandaloneSender for FlagSender {
        fn send(
            &self,
            _target: &TargetDelivery,
            content: &str,
            _media: &[MediaFile],
            notify: bool,
            force_document: bool,
        ) -> Result<StandaloneSendResult, ErrorChain> {
            self.seen
                .lock()
                .unwrap()
                .push((notify, force_document, content.to_owned()));
            Ok(StandaloneSendResult::default())
        }
    }

    let seen = Arc::new(Mutex::new(Vec::new()));
    let mut t = target();
    t.notify_delivery = true;
    t.force_document = false;
    let outcome = standalone_send(
        &mut t,
        "the report",
        &[],
        60.0,
        false,
        Arc::new(FlagSender {
            seen: Arc::clone(&seen),
        }),
    );
    assert!(outcome.error.is_none());
    assert!(outcome.result.is_some());
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        &[(true, false, "the report".to_owned())]
    );
}

#[test]
fn media_scales_the_timeout_but_never_shrinks_or_exceeds_the_cap() {
    assert_eq!(media_scaled_timeout(60.0, &[]), 60.0);
    let one_megabyte = vec![MediaFile {
        bytes: 128 * 1024,
        is_voice: false,
    }];
    assert_eq!(media_scaled_timeout(60.0, &one_megabyte), 61.5);
    let huge = vec![MediaFile {
        bytes: 128 * 1024 * 4096,
        is_voice: false,
    }];
    assert_eq!(media_scaled_timeout(60.0, &huge), 3600.0);
}

#[test]
fn delivery_state_only_none_licenses_a_replay() {
    assert_eq!(
        delivery_state(&StandaloneSendResult::default()),
        "delivered"
    );
    let refused = StandaloneSendResult {
        error: Some("Not connected".to_owned()),
        retryable: true,
        ..Default::default()
    };
    assert_eq!(delivery_state(&refused), "none");
    let ambiguous = StandaloneSendResult {
        error: Some("Internal Server Error".to_owned()),
        ..Default::default()
    };
    assert_eq!(delivery_state(&ambiguous), "uncertain");
    let partial = StandaloneSendResult {
        error: Some("connect refused".to_owned()),
        delivery: Some("partial".to_owned()),
        ..Default::default()
    };
    assert_eq!(delivery_state(&partial), "partial");
}
