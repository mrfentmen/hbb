//! Parity for `plugins/platforms/telegram/telegram_status_indicator.py` @ `a6d60ed`.
//!
//! Mirrors `tests/gateway/test_telegram_status_indicator.py` and
//! `tests/gateway/test_telegram_status_description_restore.py`: the opt-in indicator writes
//! "Online"/"Offline" to the bot's short description, captures the operator's own text once,
//! never mistakes a Hermes-written status for that text, and restores it when switched off.
//! The bot API is a test double; the capture file is real JSON on disk.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use hermes_platforms::telegram_status_indicator::{
    set_status_indicator, ShortDescriptionBot, StatusIndicator, DESCRIPTION_CAP, STATE_FILE,
};
use serde_json::Value;

#[derive(Debug, Default)]
struct BotState {
    text: String,
    read_fails: bool,
    reads: usize,
    writes: Vec<String>,
}

struct FakeBot {
    key: String,
    state: RefCell<BotState>,
}

impl FakeBot {
    fn new(text: &str) -> Self {
        Self {
            key: "4242".to_string(),
            state: RefCell::new(BotState {
                text: text.to_string(),
                ..BotState::default()
            }),
        }
    }

    fn set_text(&self, text: &str) {
        self.state.borrow_mut().text = text.to_string();
    }

    fn fail_reads(&self) {
        self.state.borrow_mut().read_fails = true;
    }

    fn allow_reads(&self) {
        self.state.borrow_mut().read_fails = false;
    }

    fn text(&self) -> String {
        self.state.borrow().text.clone()
    }

    fn writes(&self) -> Vec<String> {
        self.state.borrow().writes.clone()
    }

    fn reads(&self) -> usize {
        self.state.borrow().reads
    }
}

impl ShortDescriptionBot for FakeBot {
    fn key(&self) -> String {
        self.key.clone()
    }

    fn get_short_description(&self) -> Result<String, String> {
        let mut state = self.state.borrow_mut();
        state.reads += 1;
        if state.read_fails {
            Err("read timed out".to_string())
        } else {
            Ok(state.text.clone())
        }
    }

    fn set_short_description(&self, text: &str) -> Result<(), String> {
        let mut state = self.state.borrow_mut();
        state.text = text.to_string();
        state.writes.push(text.to_string());
        Ok(())
    }
}

static TEMP_SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl TempDir {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "hermes-tg-status-indicator-{}-{}-{}",
            std::process::id(),
            tag,
            TEMP_SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn state_path(dir: &Path) -> PathBuf {
    dir.join(STATE_FILE)
}

fn captures(dir: &Path) -> Value {
    let bytes = match fs::read(state_path(dir)) {
        Ok(bytes) => bytes,
        Err(_) => return Value::Null,
    };
    serde_json::from_slice(&bytes).expect("the state file is valid JSON")
}

#[test]
fn disabled_indicator_is_a_noop_and_writes_no_state() {
    let dir = TempDir::new("disabled");
    let bot = FakeBot::new("My bot");
    let mut indicator = StatusIndicator::new(dir.path(), false);

    set_status_indicator(&mut indicator, &bot, true);

    assert_eq!(bot.text(), "My bot");
    assert!(bot.writes().is_empty());
    assert_eq!(bot.reads(), 0);
    assert!(!state_path(dir.path()).exists());
}

#[test]
fn online_sets_default_text_and_captures_the_operator_once() {
    let dir = TempDir::new("online");
    let bot = FakeBot::new("My bot");
    let mut indicator = StatusIndicator::new(dir.path(), true);

    set_status_indicator(&mut indicator, &bot, true);

    assert_eq!(bot.text(), "Online");
    assert_eq!(bot.writes(), vec!["Online"]);
    assert_eq!(bot.reads(), 1);
    let data = captures(dir.path());
    let entry = &data["4242"];
    assert_eq!(entry["original"], "My bot");
    assert_eq!(entry["written"], serde_json::json!(["Offline", "Online"]));
}

#[test]
fn operator_text_survives_restart_and_returns_when_the_indicator_is_off() {
    let dir = TempDir::new("restore");
    let bot = FakeBot::new("Plans trips and books trains");

    let mut first = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut first, &bot, true);
    assert_eq!(bot.text(), "Online");

    // A crash left "Online" up: the next boot must not capture it as the operator's text.
    let mut second = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut second, &bot, true);
    set_status_indicator(&mut second, &bot, false);
    assert_eq!(bot.text(), "Offline");
    assert_eq!(
        captures(dir.path())["4242"]["original"],
        "Plans trips and books trains"
    );

    let mut off = StatusIndicator::new(dir.path(), false);
    set_status_indicator(&mut off, &bot, true);
    assert_eq!(bot.text(), "Plans trips and books trains");

    // Restored once and forgotten: a later BotFather edit is kept.
    bot.set_text("Edited later in BotFather");
    let mut off_again = StatusIndicator::new(dir.path(), false);
    set_status_indicator(&mut off_again, &bot, true);
    assert_eq!(bot.text(), "Edited later in BotFather");
    assert_eq!(captures(dir.path()).get("4242"), None);
}

#[test]
fn new_botfather_text_replaces_the_capture() {
    let dir = TempDir::new("botfather-replace");
    let bot = FakeBot::new("v1 text");

    let mut first = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut first, &bot, true);
    bot.set_text("v2 text");
    let mut second = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut second, &bot, true);

    let mut off = StatusIndicator::new(dir.path(), false);
    set_status_indicator(&mut off, &bot, true);

    assert_eq!(bot.text(), "v2 text");
}

#[test]
fn a_failed_capture_writes_no_status_and_labels_are_capped_and_remembered() {
    let dir = TempDir::new("cap");
    let bot = FakeBot::new("Plans trips and books trains");
    bot.fail_reads();

    let mut unsaved = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut unsaved, &bot, true);
    set_status_indicator(&mut unsaved, &bot, false);
    assert_eq!(bot.text(), "Plans trips and books trains");
    assert!(bot.writes().is_empty());
    assert!(!state_path(dir.path()).exists());

    bot.allow_reads();
    let long_label = format!("Online {}", "x".repeat(200));
    let mut long = StatusIndicator::new(dir.path(), true);
    long.online_text = long_label.clone();
    set_status_indicator(&mut long, &bot, true);
    let expected = long_label.chars().take(DESCRIPTION_CAP).collect::<String>();
    assert_eq!(bot.text(), expected);
    assert_eq!(
        captures(dir.path())["4242"]["original"],
        "Plans trips and books trains"
    );

    // Renamed labels: the old Hermes text is still in the saved `written` list, so it is ours.
    let mut renamed = StatusIndicator::new(dir.path(), true);
    renamed.online_text = "Up".to_string();
    renamed.offline_text = "Down".to_string();
    set_status_indicator(&mut renamed, &bot, true);
    let mut off = StatusIndicator::new(dir.path(), false);
    set_status_indicator(&mut off, &bot, true);
    assert_eq!(bot.text(), "Plans trips and books trains");
}

#[test]
fn turning_the_indicator_off_keeps_a_newer_botfather_text() {
    let dir = TempDir::new("newer-text");
    let bot = FakeBot::new("v1 text");

    let mut run = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut run, &bot, true);
    set_status_indicator(&mut run, &bot, false);
    bot.set_text("v2 text");

    let mut off = StatusIndicator::new(dir.path(), false);
    set_status_indicator(&mut off, &bot, true);

    assert_eq!(bot.text(), "v2 text");
}

#[test]
fn a_botfather_edit_while_connected_survives_offline_and_comes_back() {
    let dir = TempDir::new("connected-edit");
    let bot = FakeBot::new("Original profile");

    let mut running = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut running, &bot, true);
    bot.set_text("New profile");
    set_status_indicator(&mut running, &bot, false);
    assert_eq!(bot.text(), "Offline");

    let mut off = StatusIndicator::new(dir.path(), false);
    set_status_indicator(&mut off, &bot, true);
    assert_eq!(bot.text(), "New profile");
}

#[test]
fn offline_before_capture_writes_nothing_and_a_corrupt_state_file_is_ignored() {
    let dir = TempDir::new("offline-first");
    let bot = FakeBot::new("My bot");
    let mut indicator = StatusIndicator::new(dir.path(), true);

    set_status_indicator(&mut indicator, &bot, false);
    assert_eq!(bot.text(), "My bot");
    assert!(bot.writes().is_empty());
    assert!(!state_path(dir.path()).exists());

    fs::write(state_path(dir.path()), b"{not json").unwrap();
    let mut fresh = StatusIndicator::new(dir.path(), true);
    set_status_indicator(&mut fresh, &bot, true);
    assert_eq!(bot.text(), "Online");
    assert_eq!(captures(dir.path())["4242"]["original"], "My bot");
}
