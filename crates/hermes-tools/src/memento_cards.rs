//! Memento flashcard storage, spaced-repetition engine, and CSV I/O.
//!
//! PARITY: `optional-skills/productivity/memento-flashcards/scripts/memento_cards.py`
//! @ a6d60ed (353 LOC, ported 1:1). Stdlib-only upstream; all output is JSON
//! for agent parsing. Data file:
//! `$HERMES_HOME/skills/productivity/memento-flashcards/data/cards.json`.
//!
//! PORT SEAMS (documented divergences):
//! - CLI printing (`_out`) and `sys.exit(1/2)` become `Result<_, MementoError>`;
//!   the carried messages (`"Card not found: {id}"`,
//!   `"Invalid JSON for --questions: {exc}"`, `"File not found: {path}"`) are
//!   preserved verbatim so the CLI layer can print and exit the same way.
//! - `_now()` is `chrono::Utc::now()`; `_iso()` is RFC 3339 with microseconds
//!   and `+00:00` (`to_rfc3339_opts(Micros, false)`), matching
//!   `datetime.now(UTC).isoformat()`; `_parse_iso()` is
//!   `DateTime::parse_from_rfc3339` (accepts the same `+00:00` shapes).
//! - `uuid.uuid4()` is 16 OS-random bytes with version/variant bits (same
//!   helper as `debug_helpers`; `/dev/urandom` on Unix, time/pid/counter
//!   fallback elsewhere). Upstream raises `OSError` on entropy failure; here
//!   that surfaces as `MementoError::Io`.
//! - `_save()` (`mkstemp` + `os.replace`) is `create_dir_all` +
//!   `hermes_utils::atomic::atomic_json_write` (temp + replace, indent 2 +
//!   trailing newline). Parent dirs of `--output` are NOT created, matching
//!   upstream `open(path, "w")`.
//! - `~` expansion is `shellexpand::tilde`, matching `Path.expanduser()`.
//! - CSV uses a std-only minimal Excel dialect (no new deps): minimal quoting
//!   on write; quoted-field + doubled-quote parsing on read. Byte-identical
//!   for the plain and comma/quote/newline cases upstream round-trips.
//! - `_load()` fail-soft is preserved: missing file, read error, invalid
//!   JSON, or non-dict/missing-`cards` top level all yield the empty store;
//!   an undecodable `cards` array likewise yields empty rather than raising.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use chrono::{DateTime, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

/// Upstream `RETIRED_SENTINEL`: far-future review timestamp for retired cards.
pub const RETIRED_SENTINEL: &str = "9999-12-31T23:59:59+00:00";

/// Typed memento failures. Messages mirror the upstream `_out({"ok": false,
/// "error": ...})` payloads so the CLI layer can reproduce them verbatim.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MementoError {
    /// `f"Invalid JSON for --questions: {exc}"` (upstream `sys.exit(1)`).
    #[error("Invalid JSON for --questions: {0}")]
    InvalidQuestions(String),
    /// `f"Card not found: {id}"` (upstream `sys.exit(1)`).
    #[error("Card not found: {0}")]
    CardNotFound(String),
    /// `f"File not found: {path}"` (upstream `sys.exit(1)`).
    #[error("File not found: {0}")]
    FileNotFound(String),
    /// Unknown `--rating` value (upstream `argparse` `choices` rejection).
    #[error("invalid rating: {0}")]
    InvalidRating(String),
    /// A `--questions` entry without `question`/`answer` string fields.
    #[error("invalid questions entry: {0}")]
    InvalidQuestionsShape(String),
    /// Timestamp that `datetime.fromisoformat` would reject.
    #[error("invalid timestamp: {0}")]
    TimeParse(String),
    /// Filesystem failure (save, export write, import read).
    #[error("io: {0}")]
    Io(String),
}

impl From<std::io::Error> for MementoError {
    fn from(err: std::io::Error) -> Self {
        Self::Io(err.to_string())
    }
}

fn default_status() -> String {
    "learning".to_string()
}

fn default_version() -> u64 {
    1
}

/// One flashcard. Field order matches the upstream dict insertion order so
/// the pretty-printed JSON keeps the same key order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub id: String,
    pub question: String,
    pub answer: String,
    pub collection: String,
    #[serde(default = "default_status")]
    pub status: String,
    #[serde(default)]
    pub ease_streak: i64,
    pub next_review_at: String,
    pub created_at: String,
    #[serde(default)]
    pub video_id: Option<String>,
    #[serde(default)]
    pub last_user_answer: Option<String>,
}

/// On-disk store: `{"cards": [...], "version": 1}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub cards: Vec<Card>,
    #[serde(default = "default_version")]
    pub version: u64,
}

impl Default for Store {
    fn default() -> Self {
        Self::empty()
    }
}

impl Store {
    /// Upstream `_empty_store()`.
    pub fn empty() -> Self {
        Self {
            cards: Vec::new(),
            version: 1,
        }
    }
}

/// Upstream `_empty_store()`.
pub fn empty_store() -> Store {
    Store::empty()
}

/// `<home>/skills/productivity/memento-flashcards/data`.
pub fn data_dir_at(home: &Path) -> PathBuf {
    home.join("skills")
        .join("productivity")
        .join("memento-flashcards")
        .join("data")
}

/// `<home>/skills/productivity/memento-flashcards/data/cards.json`.
pub fn cards_file_at(home: &Path) -> PathBuf {
    data_dir_at(home).join("cards.json")
}

/// Active-profile data dir (`get_hermes_home()`).
pub fn data_dir() -> PathBuf {
    data_dir_at(&hermes_constants::get_hermes_home())
}

/// Active-profile cards file.
pub fn cards_file() -> PathBuf {
    cards_file_at(&hermes_constants::get_hermes_home())
}

/// Upstream `_now()`: timezone-aware UTC now.
pub fn now_utc() -> DateTime<Utc> {
    Utc::now()
}

/// Upstream `_iso(dt)`.
pub fn iso(dt: &DateTime<Utc>) -> String {
    dt.to_rfc3339_opts(SecondsFormat::Micros, false)
}

/// Upstream `_now()` formatted.
pub fn now_iso() -> String {
    iso(&now_utc())
}

/// Upstream `_parse_iso(s)`.
pub fn parse_iso(s: &str) -> Result<DateTime<Utc>, MementoError> {
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Utc))
        .map_err(|e| MementoError::TimeParse(e.to_string()))
}

/// `args.collection or <fallback>`: empty/whitespace also falls back.
fn effective_collection(raw: Option<&str>, fallback: &str) -> String {
    match raw {
        Some(s) if !s.trim().is_empty() => s.to_string(),
        _ => fallback.to_string(),
    }
}

/// `uuid.uuid4()` equivalent without a new dependency (same helper shape as
/// `debug_helpers::new_uuid4_string`).
fn new_uuid4_string() -> Result<String, MementoError> {
    #[cfg(unix)]
    {
        use std::io::Read;
        let mut bytes = [0u8; 16];
        let mut rng =
            std::fs::File::open("/dev/urandom").map_err(|e| MementoError::Io(e.to_string()))?;
        rng.read_exact(&mut bytes)
            .map_err(|e| MementoError::Io(e.to_string()))?;
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        ))
    }
    #[cfg(not(unix))]
    {
        use std::sync::atomic::{AtomicU64, Ordering};
        use std::time::{SystemTime, UNIX_EPOCH};
        static CTR: AtomicU64 = AtomicU64::new(0);
        let t = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        // Mix time, pid, and a counter; then set the RFC 4122 bits.
        let pid_part = (std::process::id() as u128) << 64;
        let ctr_part = CTR.fetch_add(1, Ordering::Relaxed) as u128;
        let mut x = t.wrapping_add(pid_part | ctr_part);
        let mut bytes = [0u8; 16];
        for b in bytes.iter_mut() {
            // xorshift128-style stir; uniqueness (not secrecy) is what
            // card ids need on this path.
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            *b = (x & 0xff) as u8;
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(format!(
            "{}-{}-{}-{}-{}",
            &hex[0..8],
            &hex[8..12],
            &hex[12..16],
            &hex[16..20],
            &hex[20..32]
        ))
    }
}

fn make_card(
    question: &str,
    answer: &str,
    collection: String,
    video_id: Option<String>,
    now: &DateTime<Utc>,
) -> Result<Card, MementoError> {
    let stamp = iso(now);
    Ok(Card {
        id: new_uuid4_string()?,
        question: question.to_string(),
        answer: answer.to_string(),
        collection,
        status: "learning".to_string(),
        ease_streak: 0,
        next_review_at: stamp.clone(),
        created_at: stamp,
        video_id,
        last_user_answer: None,
    })
}

/// Upstream `_load()`: fail-soft empty store on missing/unreadable/invalid.
pub fn load_at(cards_file: &Path) -> Store {
    let Ok(text) = std::fs::read_to_string(cards_file) else {
        return Store::empty();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Store::empty();
    };
    let Some(obj) = value.as_object() else {
        return Store::empty();
    };
    if !obj.contains_key("cards") {
        return Store::empty();
    }
    serde_json::from_value::<Store>(value).unwrap_or_else(|_| Store::empty())
}

/// Upstream `_load()` against the active profile.
pub fn load() -> Store {
    load_at(&cards_file())
}

/// Upstream `_save(data)`: mkdir parents, atomic temp-file replace.
pub fn save_at(cards_file: &Path, store: &Store) -> Result<(), MementoError> {
    if let Some(parent) = cards_file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| MementoError::Io(e.to_string()))?;
    }
    hermes_utils::atomic::atomic_json_write(cards_file, store, 2, None, false)
        .map_err(|e| MementoError::Io(e.to_string()))
}

/// Upstream `_save(data)` against the active profile.
pub fn save(store: &Store) -> Result<(), MementoError> {
    save_at(&cards_file(), store)
}

/// Upstream `cmd_add`: one card, collection defaults to `"General"`.
pub fn add_card_at(
    cards_file: &Path,
    question: &str,
    answer: &str,
    collection: Option<&str>,
    now: &DateTime<Utc>,
) -> Result<Card, MementoError> {
    let mut store = load_at(cards_file);
    let card = make_card(
        question,
        answer,
        effective_collection(collection, "General"),
        None,
        now,
    )?;
    store.cards.push(card.clone());
    save_at(cards_file, &store)?;
    Ok(card)
}

/// Upstream `cmd_add` against the active profile with `Utc::now()`.
pub fn add_card(
    question: &str,
    answer: &str,
    collection: Option<&str>,
) -> Result<Card, MementoError> {
    add_card_at(&cards_file(), question, answer, collection, &now_utc())
}

/// One parsed `--questions` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuizQuestion {
    pub question: String,
    pub answer: String,
}

/// Parse `--questions` JSON (upstream `json.loads` + `qa["question"]` /
/// `qa["answer"]` lookups).
pub fn parse_questions_json(s: &str) -> Result<Vec<QuizQuestion>, MementoError> {
    let value: serde_json::Value =
        serde_json::from_str(s).map_err(|e| MementoError::InvalidQuestions(e.to_string()))?;
    let arr = value
        .as_array()
        .ok_or_else(|| MementoError::InvalidQuestions("expected a JSON array".to_string()))?;
    let mut out = Vec::with_capacity(arr.len());
    for (i, item) in arr.iter().enumerate() {
        let q = item
            .get("question")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                MementoError::InvalidQuestionsShape(format!("entry {i} missing question"))
            })?;
        let a = item
            .get("answer")
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| {
                MementoError::InvalidQuestionsShape(format!("entry {i} missing answer"))
            })?;
        out.push(QuizQuestion {
            question: q.to_string(),
            answer: a.to_string(),
        });
    }
    Ok(out)
}

/// Upstream `cmd_add_quiz` outcome: either created or skipped as a duplicate
/// `video_id`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddQuizOutcome {
    Created {
        cards: Vec<Card>,
    },
    SkippedDuplicate {
        existing_count: usize,
        cards: Vec<Card>,
    },
}

/// Upstream `cmd_add_quiz` with already-parsed questions.
pub fn add_quiz_cards_at(
    cards_file: &Path,
    video_id: &str,
    questions: &[QuizQuestion],
    collection: Option<&str>,
    now: &DateTime<Utc>,
) -> Result<AddQuizOutcome, MementoError> {
    let mut store = load_at(cards_file);
    if store
        .cards
        .iter()
        .any(|c| c.video_id.as_deref() == Some(video_id))
    {
        let existing: Vec<Card> = store
            .cards
            .iter()
            .filter(|c| c.video_id.as_deref() == Some(video_id))
            .cloned()
            .collect();
        return Ok(AddQuizOutcome::SkippedDuplicate {
            existing_count: existing.len(),
            cards: existing,
        });
    }
    let collection = effective_collection(collection, "Quiz");
    let mut created = Vec::with_capacity(questions.len());
    for q in questions {
        let card = make_card(
            &q.question,
            &q.answer,
            collection.clone(),
            Some(video_id.to_string()),
            now,
        )?;
        store.cards.push(card.clone());
        created.push(card);
    }
    save_at(cards_file, &store)?;
    Ok(AddQuizOutcome::Created { cards: created })
}

/// Upstream `cmd_add_quiz`: parse `--questions`, dedup on `video_id`.
pub fn add_quiz_at(
    cards_file: &Path,
    video_id: &str,
    questions_json: &str,
    collection: Option<&str>,
    now: &DateTime<Utc>,
) -> Result<AddQuizOutcome, MementoError> {
    let questions = parse_questions_json(questions_json)?;
    add_quiz_cards_at(cards_file, video_id, &questions, collection, now)
}

/// Upstream `cmd_add_quiz` against the active profile with `Utc::now()`.
pub fn add_quiz(
    video_id: &str,
    questions_json: &str,
    collection: Option<&str>,
) -> Result<AddQuizOutcome, MementoError> {
    add_quiz_at(
        &cards_file(),
        video_id,
        questions_json,
        collection,
        &now_utc(),
    )
}

/// card is due when non-retired and `next_review_at <= now`.
fn is_due(card: &Card, now: &DateTime<Utc>) -> Result<bool, MementoError> {
    if card.status == "retired" {
        return Ok(false);
    }
    Ok(parse_iso(&card.next_review_at)? <= *now)
}

/// Upstream `cmd_due`: due cards, optionally filtered by collection.
pub fn due_at(
    cards_file: &Path,
    collection: Option<&str>,
    now: &DateTime<Utc>,
) -> Result<Vec<Card>, MementoError> {
    let store = load_at(cards_file);
    let mut out = Vec::new();
    for card in &store.cards {
        if !is_due(card, now)? {
            continue;
        }
        if let Some(want) = collection {
            if card.collection != want {
                continue;
            }
        }
        out.push(card.clone());
    }
    Ok(out)
}

/// Upstream `cmd_due` against the active profile with `Utc::now()`.
pub fn due(collection: Option<&str>) -> Result<Vec<Card>, MementoError> {
    due_at(&cards_file(), collection, &now_utc())
}

/// Upstream `--rating` choices.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rating {
    Easy,
    Good,
    Hard,
    Retire,
}

impl std::str::FromStr for Rating {
    type Err = MementoError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "easy" => Ok(Self::Easy),
            "good" => Ok(Self::Good),
            "hard" => Ok(Self::Hard),
            "retire" => Ok(Self::Retire),
            other => Err(MementoError::InvalidRating(other.to_string())),
        }
    }
}

/// Upstream `cmd_rate` with a typed rating.
pub fn rate_at(
    cards_file: &Path,
    id: &str,
    rating: Rating,
    user_answer: Option<&str>,
    now: &DateTime<Utc>,
) -> Result<Card, MementoError> {
    let mut store = load_at(cards_file);
    let pos = store
        .cards
        .iter()
        .position(|c| c.id == id)
        .ok_or_else(|| MementoError::CardNotFound(id.to_string()))?;
    if let Some(answer) = user_answer {
        store.cards[pos].last_user_answer = Some(answer.to_string());
    }
    match rating {
        Rating::Retire => {
            store.cards[pos].status = "retired".to_string();
            store.cards[pos].next_review_at = RETIRED_SENTINEL.to_string();
            store.cards[pos].ease_streak = 0;
        }
        Rating::Hard => {
            store.cards[pos].next_review_at = iso(&(*now + chrono::Duration::days(1)));
            store.cards[pos].ease_streak = 0;
        }
        Rating::Good => {
            store.cards[pos].next_review_at = iso(&(*now + chrono::Duration::days(3)));
            store.cards[pos].ease_streak = 0;
        }
        Rating::Easy => {
            store.cards[pos].next_review_at = iso(&(*now + chrono::Duration::days(7)));
            store.cards[pos].ease_streak += 1;
            if store.cards[pos].ease_streak >= 3 {
                store.cards[pos].status = "retired".to_string();
            }
        }
    }
    let card = store.cards[pos].clone();
    save_at(cards_file, &store)?;
    Ok(card)
}

/// Upstream `cmd_rate` against the active profile with `Utc::now()`.
pub fn rate(id: &str, rating: Rating, user_answer: Option<&str>) -> Result<Card, MementoError> {
    rate_at(&cards_file(), id, rating, user_answer, &now_utc())
}

/// Upstream `cmd_list`: filter by collection and/or status.
pub fn list_at(cards_file: &Path, collection: Option<&str>, status: Option<&str>) -> Vec<Card> {
    load_at(cards_file)
        .cards
        .into_iter()
        .filter(|c| collection.is_none_or(|want| c.collection == want))
        .filter(|c| status.is_none_or(|want| c.status == want))
        .collect()
}

/// Upstream `cmd_list` against the active profile.
pub fn list(collection: Option<&str>, status: Option<&str>) -> Vec<Card> {
    list_at(&cards_file(), collection, status)
}

/// Upstream `cmd_stats` payload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stats {
    pub total: usize,
    pub learning: usize,
    pub retired: usize,
    pub due_now: usize,
    pub collections: BTreeMap<String, usize>,
}

/// Upstream `cmd_stats`.
pub fn stats_at(cards_file: &Path, now: &DateTime<Utc>) -> Result<Stats, MementoError> {
    let store = load_at(cards_file);
    let mut learning = 0;
    let mut retired = 0;
    let mut due_now = 0;
    let mut collections: BTreeMap<String, usize> = BTreeMap::new();
    for card in &store.cards {
        if card.status == "learning" {
            learning += 1;
        }
        if card.status == "retired" {
            retired += 1;
        }
        if is_due(card, now)? {
            due_now += 1;
        }
        *collections.entry(card.collection.clone()).or_insert(0) += 1;
    }
    Ok(Stats {
        total: store.cards.len(),
        learning,
        retired,
        due_now,
        collections,
    })
}

/// Upstream `cmd_stats` against the active profile with `Utc::now()`.
pub fn stats() -> Result<Stats, MementoError> {
    stats_at(&cards_file(), &now_utc())
}

/// Quote one CSV field (minimal quoting, doubled quotes).
fn csv_field(field: &str) -> String {
    if field.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", field.replace('"', "\"\""))
    } else {
        field.to_string()
    }
}

/// Parse CSV rows (quoted fields, doubled quotes, embedded newlines).
fn parse_csv_rows(text: &str) -> Vec<Vec<String>> {
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut chars = text.chars().peekable();
    // Empty input yields no rows (upstream imports zero cards).
    if text.is_empty() {
        return rows;
    }
    loop {
        let Some(ch) = chars.next() else {
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
            break;
        };
        match ch {
            '"' if in_quotes => {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            }
            '"' if !in_quotes => {
                in_quotes = true;
            }
            ',' if !in_quotes => {
                row.push(std::mem::take(&mut field));
            }
            '\r' if !in_quotes => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            '\n' if !in_quotes => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            other => field.push(other),
        }
    }
    // A single trailing newline leaves an empty phantom row; drop it like
    // upstream's reader (which yields no extra row).
    if rows.len() == 1 && rows[0].len() == 1 && rows[0][0].is_empty() {
        rows.clear();
    }
    rows
}

fn expand_user(path: &Path) -> PathBuf {
    PathBuf::from(shellexpand::tilde(&path.to_string_lossy()).into_owned())
}

/// Upstream `cmd_export`: all cards as `question,answer,collection` CSV rows.
pub fn export_at(cards_file: &Path, output: &Path) -> Result<usize, MementoError> {
    let store = load_at(cards_file);
    let out_path = expand_user(output);
    let mut text = String::new();
    for card in &store.cards {
        text.push_str(&csv_field(&card.question));
        text.push(',');
        text.push_str(&csv_field(&card.answer));
        text.push(',');
        text.push_str(&csv_field(&card.collection));
        text.push('\n');
    }
    std::fs::write(&out_path, text).map_err(|e| MementoError::Io(e.to_string()))?;
    Ok(store.cards.len())
}

/// Upstream `cmd_export` against the active profile.
pub fn export_to(output: &Path) -> Result<usize, MementoError> {
    export_at(&cards_file(), output)
}

/// Upstream `cmd_import`: append CSV rows as new learning cards.
pub fn import_at(
    cards_file: &Path,
    file: &Path,
    collection: Option<&str>,
    now: &DateTime<Utc>,
) -> Result<usize, MementoError> {
    let in_path = expand_user(file);
    if !in_path.exists() {
        return Err(MementoError::FileNotFound(
            in_path.to_string_lossy().into_owned(),
        ));
    }
    let text = std::fs::read_to_string(&in_path).map_err(|e| MementoError::Io(e.to_string()))?;
    let fallback = effective_collection(collection, "Imported");
    let mut store = load_at(cards_file);
    let mut created = 0;
    for row in parse_csv_rows(&text) {
        if row.len() < 2 {
            continue;
        }
        let question = row[0].trim().to_string();
        let answer = row[1].trim().to_string();
        let coll = if row.len() >= 3 && !row[2].trim().is_empty() {
            row[2].trim().to_string()
        } else {
            fallback.clone()
        };
        if question.is_empty() || answer.is_empty() {
            continue;
        }
        let card = make_card(&question, &answer, coll, None, now)?;
        store.cards.push(card);
        created += 1;
    }
    save_at(cards_file, &store)?;
    Ok(created)
}

/// Upstream `cmd_import` against the active profile with `Utc::now()`.
pub fn import_from(file: &Path, collection: Option<&str>) -> Result<usize, MementoError> {
    import_at(&cards_file(), file, collection, &now_utc())
}

/// Upstream `cmd_delete`: remove one card by id.
pub fn delete_at(cards_file: &Path, id: &str) -> Result<String, MementoError> {
    let mut store = load_at(cards_file);
    let before = store.cards.len();
    store.cards.retain(|c| c.id != id);
    if store.cards.len() == before {
        return Err(MementoError::CardNotFound(id.to_string()));
    }
    save_at(cards_file, &store)?;
    Ok(id.to_string())
}

/// Upstream `cmd_delete` against the active profile.
pub fn delete(id: &str) -> Result<String, MementoError> {
    delete_at(&cards_file(), id)
}

/// Upstream `cmd_delete_collection`: remove every card in a collection.
pub fn delete_collection_at(cards_file: &Path, collection: &str) -> Result<usize, MementoError> {
    let mut store = load_at(cards_file);
    let before = store.cards.len();
    store.cards.retain(|c| c.collection != collection);
    let removed = before - store.cards.len();
    save_at(cards_file, &store)?;
    Ok(removed)
}

/// Upstream `cmd_delete_collection` against the active profile.
pub fn delete_collection(collection: &str) -> Result<usize, MementoError> {
    delete_collection_at(&cards_file(), collection)
}
