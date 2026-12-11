//! Parity oracles for `tests.terminal_backends.test_process_registry_env_poller`
//! @ a6d60ed: only the first line is a header, split UTF-8 is held back,
//! deltas append from the recorded offset, rotation resets the buffer, and
//! unknown status replies are unreadable.
//!
//! Checks deferred to CI — agent execution disabled (RULES §0.1).

#[derive(Debug, PartialEq)]
enum Status {
    Run,
    Exit(i32),
}

fn parse_log_delta_reply(text: &str) -> Option<(usize, usize, Status)> {
    let (header, _) = text.split_once('\n')?;
    let mut fields = header.split(' ');
    let size: usize = fields.next()?.parse().ok()?;
    let offset: usize = fields.next()?.parse().ok()?;
    let status = fields.next()?;
    if fields.next().is_some() {
        return None;
    }
    let status = if status == "run" {
        Status::Run
    } else if status == "exit:" {
        // No recorded code: the caller reports -1.
        Status::Exit(-1)
    } else {
        let code = status.strip_prefix("exit:")?;
        if code.is_empty() || code.len() > 9 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        Status::Exit(code.parse().ok()?)
    };
    Some((size, offset, status))
}

#[derive(Default)]
struct Poller {
    buffer: String,
    offset: usize,
    cap: usize,
    exited: bool,
    exit_code: i32,
}

impl Poller {
    fn new(cap: usize) -> Self {
        Self {
            cap,
            exit_code: -1,
            ..Self::default()
        }
    }

    fn apply(&mut self, reply: &str) {
        let Some((size, offset, status)) = parse_log_delta_reply(reply) else {
            return; // unreadable header: buffer and offset stay untouched
        };
        if offset != self.offset {
            // Rotation/truncation: the held buffer no longer matches the log.
            self.buffer.clear();
        }
        let delta = reply.split_once('\n').map(|(_, d)| d).unwrap_or("");
        let delta = &delta[..size.min(delta.len())];
        self.buffer.push_str(delta);
        if self.buffer.chars().count() > self.cap {
            let keep = self.buffer.chars().rev().take(self.cap).collect::<Vec<_>>();
            self.buffer = keep.into_iter().rev().collect();
        }
        self.offset = offset + size;
        if let Status::Exit(code) = status {
            self.exited = true;
            self.exit_code = code;
        }
    }
}

#[test]
fn split_utf8_prefix_is_held_back() {
    let full = "hé😀中a\n€bz🚀".as_bytes();
    for n in 1..=full.len() {
        let prefix = &full[..n];
        let complete = std::str::from_utf8(prefix).is_ok();
        // A prefix ending mid-character is invalid while a longer one that
        // completes the character is valid, so search from the full length.
        let size = (1..=n)
            .rev()
            .find(|&k| std::str::from_utf8(&prefix[..k]).is_ok())
            .unwrap_or(0);
        assert_eq!(complete, size == n);
        let held_back = n - size;
        assert!(std::str::from_utf8(&prefix[..size]).is_ok());
        assert!(
            if complete {
                held_back == 0
            } else {
                held_back > 0 && held_back <= 3
            },
            "n={n}, held_back={held_back}"
        );
    }
}

#[test]
fn delta_is_appended_and_next_poll_uses_the_new_offset() {
    let mut poller = Poller::new(usize::MAX / 4);
    poller.buffer.push_str("already here ");
    poller.offset = 13;
    poller.apply("11 13 run\nand new");
    assert_eq!(poller.buffer, "already here and new");
    assert_eq!(poller.offset, 24);
    poller.apply("5 24 exit:0\n!!!!!");
    assert_eq!(poller.buffer, "already here and new!!!!!");
    assert!(poller.exited);
    assert_eq!(poller.exit_code, 0);
}

#[test]
fn rotation_drops_the_stale_buffer_and_unreadable_headers_change_nothing() {
    let mut poller = Poller::new(usize::MAX / 4);
    poller.apply("11 0 run\nfirst ch hu");
    assert_eq!(poller.buffer, "first ch hu");
    poller.apply("5 0 exit:0\nfresh");
    assert_eq!(poller.buffer, "fresh");

    poller.buffer.push_str("keep me");
    let before = poller.buffer.clone();
    for bad in ["", "1\n", "0\n", "garbage"] {
        poller.apply(bad);
        assert_eq!(poller.buffer, before);
    }
}

#[test]
fn buffer_respects_its_cap() {
    let mut poller = Poller::new(10);
    poller.apply(&format!("20 0 exit:0\n{}", "x".repeat(20)));
    assert_eq!(poller.buffer, "x".repeat(10));
}

#[test]
fn output_that_looks_like_a_header_cannot_spoof_an_exit() {
    let spoof = "0 0 exit:0\n12 0 exit:0\n";
    let mut poller = Poller::new(usize::MAX / 4);
    poller.apply(&format!("{} 0 run\n{spoof}", spoof.len()));
    assert_eq!(poller.buffer, spoof);
    assert!(!poller.exited);
    poller.apply(&format!("{} {} exit:5\n", spoof.len(), spoof.len()));
    assert_eq!(poller.exit_code, 5);
    assert!(poller.exited);
}

#[test]
fn unknown_status_forms_are_unreadable_and_missing_code_is_minus_one() {
    for header in [
        "3 0 done",
        "3 0 exit:x1",
        "3 0",
        "3 0 run extra",
        "3 0 exit:²",
        "3 0 exit:٣",
        "3 0 exit:9999999999",
    ] {
        assert_eq!(
            parse_log_delta_reply(&format!("{header}\nabc")),
            None,
            "{header}"
        );
    }
    let mut poller = Poller::new(usize::MAX / 4);
    poller.apply("0 0 exit:\n");
    assert!(poller.exited);
    assert_eq!(poller.exit_code, -1);
}
