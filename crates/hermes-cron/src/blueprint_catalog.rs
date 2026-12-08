//! Automation Blueprints — one slot-schema definition per automation that every surface renders
//! natively: dashboard form ([`blueprint_form_schema`]), pre-filled `/blueprint` slash command
//! ([`blueprint_slash_command`]), agent seed prompt, docs deep-link ([`blueprint_deeplink`]).
//! [`fill_blueprint`] validates values into `cron.jobs.create_job` kwargs — there is no second job
//! engine. Users never type raw cron: `schedule_template` fixes the recurrence; only the human
//! parts (time, weekdays) are slots.
//!
//! PARITY: `cron/blueprint_catalog.py` @ a6d60ed. Upstream behavior tests:
//! `tests/cron/test_blueprint_catalog.py` @ a6d60ed.
//!
//! Divergences (RULES §2), all from surfaces not ported yet:
//! - Plugin blueprints (`ctx.register_automation_blueprint`) are not available until
//!   `cron.blueprint_plugins` lands; `list_blueprints` / `get_blueprint` resolve the built-in
//!   catalog only. No plugin lookup is faked.
//! - `CATALOG` is a function returning owned entries; a profile plugin manager may append to
//!   the result without mutating shared process state.
//! - Slot values are strings (the wire form from CLI flags, dashboard forms and deep-links),
//!   not upstream's `Any`; JSON `origin` is passed through verbatim.
//! - `BlueprintSlot` validates its type in [`BlueprintSlot::new`] (upstream dataclass
//!   `__post_init__` raises `ValueError` with the same message).
//! - URL encoding is local because no URL crate is in the workspace dependency set.

use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::fmt;

/// Raised when supplied slot values fail validation (upstream `BlueprintFillError`,
/// a `ValueError` subtype). Also used for the slot-type `ValueError`.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct BlueprintFillError {
    message: String,
}

impl BlueprintFillError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }

    /// The upstream exception message, without the Python exception type.
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Slot types the renderers understand.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotType {
    Time,
    Enum,
    Text,
    Weekdays,
}

impl SlotType {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "time" => Some(Self::Time),
            "enum" => Some(Self::Enum),
            "text" => Some(Self::Text),
            "weekdays" => Some(Self::Weekdays),
            _ => None,
        }
    }

    /// The lowercase name used in the form schema and slash command.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Time => "time",
            Self::Enum => "enum",
            Self::Text => "text",
            Self::Weekdays => "weekdays",
        }
    }
}

impl fmt::Display for SlotType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A single fillable field on a blueprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlueprintSlot {
    pub name: String,
    pub slot_type: SlotType,
    pub label: String,
    pub default: Option<String>,
    /// For `SlotType::Enum`: allowed values when `strict`.
    pub options: Vec<String>,
    pub optional: bool,
    /// When false, `options` are suggestions and any value is accepted (e.g. `deliver`,
    /// whose real set depends on the user's configured gateways and is validated by the
    /// cron scheduler downstream).
    pub strict: bool,
    pub help: String,
}

impl BlueprintSlot {
    /// Construct and validate a slot. Unknown types fail with the upstream message.
    pub fn new(
        name: impl Into<String>,
        slot_type: impl AsRef<str>,
        label: impl Into<String>,
    ) -> Result<Self, BlueprintFillError> {
        let name = name.into();
        let raw_type = slot_type.as_ref();
        let slot_type = match SlotType::parse(raw_type) {
            Some(kind) => kind,
            None => {
                let message = format!("unknown slot type '{raw_type}' (slot {name})");
                return Err(BlueprintFillError::new(message));
            }
        };
        Ok(Self {
            name,
            slot_type,
            label: label.into(),
            default: None,
            options: Vec::new(),
            optional: false,
            strict: true,
            help: String::new(),
        })
    }

    pub fn with_default(mut self, default: impl Into<String>) -> Self {
        self.default = Some(default.into());
        self
    }

    pub fn with_options(mut self, options: &[&str]) -> Self {
        self.options = options.iter().map(|option| (*option).to_owned()).collect();
        self
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = help.into();
        self
    }

    pub fn optional(mut self) -> Self {
        self.optional = true;
        self
    }

    pub fn non_strict(mut self) -> Self {
        self.strict = false;
        self
    }
}

/// A parameterized automation blueprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutomationBlueprint {
    pub key: String,
    pub title: String,
    pub description: String,
    pub category: String,
    /// Cron expression with `{slot}` placeholders, e.g. `{minute} {hour} * * {dow}`.
    /// A literal cron string with no placeholders is a fixed schedule.
    pub schedule_template: String,
    /// Seed instruction for the agent / the cron job prompt; may contain `{slot}`s.
    pub prompt_template: String,
    pub slots: Vec<BlueprintSlot>,
    pub deliver_default: String,
    /// Skills the job loads before running.
    pub skills: Vec<String>,
    pub tags: Vec<String>,
    /// Registering plugin for a `ctx.register_automation_blueprint` entry
    /// (key `<plugin>:<key>`); empty for the in-repo catalog.
    pub plugin: String,
}

impl AutomationBlueprint {
    pub fn new(
        key: impl Into<String>,
        title: impl Into<String>,
        description: impl Into<String>,
        category: impl Into<String>,
        schedule_template: impl Into<String>,
        prompt_template: impl Into<String>,
    ) -> Self {
        Self {
            key: key.into(),
            title: title.into(),
            description: description.into(),
            category: category.into(),
            schedule_template: schedule_template.into(),
            prompt_template: prompt_template.into(),
            slots: Vec::new(),
            deliver_default: "origin".to_owned(),
            skills: Vec::new(),
            tags: Vec::new(),
            plugin: String::new(),
        }
    }

    pub fn with_slots(mut self, slots: Vec<BlueprintSlot>) -> Self {
        self.slots = slots;
        self
    }

    pub fn with_skills(mut self, skills: &[&str]) -> Self {
        self.skills = skills.iter().map(|skill| (*skill).to_owned()).collect();
        self
    }

    pub fn with_tags(mut self, tags: &[&str]) -> Self {
        self.tags = tags.iter().map(|tag| (*tag).to_owned()).collect();
        self
    }

    pub fn with_deliver_default(mut self, deliver_default: impl Into<String>) -> Self {
        self.deliver_default = deliver_default.into();
        self
    }

    pub fn with_plugin(mut self, plugin: impl Into<String>) -> Self {
        self.plugin = plugin.into();
        self
    }
}

/// Named weekday recurrences -> cron day-of-week field. Order is the upstream dict order,
/// used in validation error messages.
pub const WEEKDAY_PRESETS: [(&str, &str); 3] = [
    ("everyday", "*"),
    ("weekdays", "1-5"),
    ("weekends", "0,6"),
];

const DAY_TO_DOW: [(&str, &str); 7] = [
    ("sunday", "0"),
    ("monday", "1"),
    ("tuesday", "2"),
    ("wednesday", "3"),
    ("thursday", "4"),
    ("friday", "5"),
    ("saturday", "6"),
];

fn time_slot(default: &str) -> BlueprintSlot {
    BlueprintSlot::new("time", "time", "What time?")
        .expect("static slot type")
        .with_default(default)
        .with_help("24h local time, e.g. 08:00")
}

fn deliver_slot() -> BlueprintSlot {
    BlueprintSlot::new("deliver", "enum", "Where to deliver?")
        .expect("static slot type")
        .with_default("origin")
        .with_options(&["origin", "local", "telegram", "discord", "email"])
        .non_strict()
        .with_help(
            "origin = the chat you set this up from (or your configured home channel when \
             created from the dashboard); local = save only, no message; or any connected \
             platform name",
        )
}

fn weekday_keys() -> Vec<&'static str> {
    WEEKDAY_PRESETS.iter().map(|(key, _)| *key).collect()
}

fn weekday_slot(name: &str, label: &str, default: &str) -> BlueprintSlot {
    BlueprintSlot::new(name, "weekdays", label)
        .expect("static slot type")
        .with_default(default)
        .with_options(&weekday_keys())
}

fn enum_slot(name: &str, label: &str, default: &str, options: &[&str]) -> BlueprintSlot {
    BlueprintSlot::new(name, "enum", label)
        .expect("static slot type")
        .with_default(default)
        .with_options(options)
}

fn text_slot(name: &str, label: &str, default: &str) -> BlueprintSlot {
    BlueprintSlot::new(name, "text", label)
        .expect("static slot type")
        .with_default(default)
}

/// The curated in-repo catalog, in upstream order.
pub fn catalog() -> Vec<AutomationBlueprint> {
    vec![
        AutomationBlueprint::new(
            "morning-brief",
            "Morning briefing",
            "A short daily briefing: today's calendar, weather, and anything urgent waiting on you.",
            "daily",
            "{minute} {hour} * * *",
            "Produce a concise morning briefing for the user: today's calendar events, the local \
             weather, and any urgent items. Read calendar and mail from whatever the user has \
             connected (connected apps such as Gmail, Google Calendar or Outlook, or a set-up \
             mail/calendar skill). Use today's exact local day window; flag overlapping or \
             back-to-back meetings; note prep for meetings that a recent email relates to; list \
             mail that needs a reply or has a deadline today. Suggest actions in the brief, but \
             do not send mail, edit events, or create tasks. Keep it short and scannable. If no \
             calendar or mail source is connected, give a brief good-morning with the date and \
             weather and offer to connect calendar/email.",
        )
        .with_slots(vec![time_slot("08:00"), deliver_slot()])
        .with_tags(&["daily", "briefing"]),
        AutomationBlueprint::new(
            "important-mail",
            "Important-mail monitor",
            "Check your inbox periodically and ping you ONLY about mail that actually needs attention.",
            "email",
            "*/{interval_min} * * * *",
            "Check the user's inbox for new messages since the last run. Surface ONLY mail \
             matching: {criteria}. Score candidates with the urgency classifier and deliver only \
             what clears the bar; if nothing does, respond with [SILENT]. Requires a connected \
             mail source; if none is configured, explain how to connect one and stop.",
        )
        .with_slots(vec![
            enum_slot("interval_min", "How often?", "30", &["15", "30", "60"])
                .with_help("minutes between checks"),
            text_slot(
                "criteria",
                "Only notify me if the mail…",
                "needs a reply today, is from my manager or family, or mentions a deadline",
            ),
            deliver_slot(),
        ])
        .with_skills(&["email-inbox-triage"])
        .with_tags(&["email", "monitor"]),
        AutomationBlueprint::new(
            "weekly-review",
            "Weekly review",
            "A weekly recap: what got done, what's still open, and what's coming up.",
            "weekly",
            "{minute} {hour} * * {dow}",
            "Run the weekly-review-planning skill's procedure for the user: review the completed \
             week and coming 1-2 weeks across connected calendar, tasks, notes, and email; surface \
             commitments, stalled projects, and waiting items; build a capacity-aware plan for \
             next week. Recommendations and drafts only — no mutations without approval. Keep the \
             output in the skill's seven-section shape.",
        )
        .with_slots(vec![
            time_slot("18:00"),
            enum_slot(
                "day",
                "Which day?",
                "sunday",
                &["sunday", "monday", "friday", "saturday"],
            ),
            deliver_slot(),
        ])
        .with_skills(&["weekly-review-planning"])
        .with_tags(&["weekly", "review"]),
        AutomationBlueprint::new(
            "workday-start",
            "Workday start reminder",
            "A weekday nudge with your agenda and top priorities.",
            "daily",
            "{minute} {hour} * * 1-5",
            "Give the user a brief weekday start-of-day nudge: today's calendar and the 1-3 \
             highest-priority things to focus on, inferred from recent context and any task tools. \
             Encouraging, short, one message.",
        )
        .with_slots(vec![time_slot("09:00"), deliver_slot()])
        .with_tags(&["daily", "focus"]),
        AutomationBlueprint::new(
            "custom-reminder",
            "Custom reminder",
            "A recurring reminder in your own words, on your schedule.",
            "general",
            "{minute} {hour} * * {dow}",
            "Remind the user: {what}",
        )
        .with_slots(vec![
            text_slot("what", "Remind me to…", "take a break and stretch"),
            time_slot("14:00"),
            weekday_slot("recurrence", "Repeat on", "everyday"),
            deliver_slot(),
        ])
        .with_tags(&["reminder"]),
        AutomationBlueprint::new(
            "evening-winddown",
            "Evening wind-down",
            "An end-of-day check-in: tomorrow's calendar at a glance and anything you should prep tonight.",
            "daily",
            "{minute} {hour} * * *",
            "Give the user a short evening wind-down: tomorrow's calendar, any early commitments \
             to prep for, and one gentle nudge to wrap up loose ends from today. Keep it calm and \
             brief — one message. If no calendar is connected, just offer a friendly sign-off and \
             the weather for tomorrow.",
        )
        .with_slots(vec![time_slot("21:00"), deliver_slot()])
        .with_tags(&["daily", "evening"]),
        AutomationBlueprint::new(
            "news-digest",
            "Topic news digest",
            "A recurring digest on a topic you care about — deduped against what was already sent, \
             so only genuinely new items land.",
            "general",
            "{minute} {hour} * * {dow}",
            "Search the web for new and noteworthy items about: {topic}. Dedupe against what you \
             sent in previous runs — only include genuinely new developments. Deliver a tight \
             digest of at most {count} bullets, each one line with a link. If nothing new since \
             last run, respond with [SILENT].",
        )
        .with_slots(vec![
            text_slot("topic", "What topic?", "AI and technology")
                .with_help("a subject, product, person, or search phrase"),
            time_slot("18:00"),
            weekday_slot("recurrence", "Repeat on", "weekdays"),
            enum_slot("count", "How many bullets?", "5", &["3", "5", "8"]),
            deliver_slot(),
        ])
        .with_tags(&["digest", "research"]),
        AutomationBlueprint::new(
            "bill-renewal-watch",
            "Bills & renewals reminder",
            "A heads-up before a recurring payment, subscription renewal, or due date — so nothing \
             auto-charges by surprise.",
            "general",
            "{minute} {hour} * * {dow}",
            "Remind the user about an upcoming payment or renewal: {what}. Phrase it as an \
             actionable heads-up (e.g. 'review or cancel before it renews'), not just a \
             notification. One short message.",
        )
        .with_slots(vec![
            text_slot("what", "What's due?", "my streaming subscription renews soon"),
            time_slot("10:00"),
            weekday_slot("recurrence", "Repeat on", "everyday"),
            deliver_slot(),
        ])
        .with_tags(&["reminder", "finance"]),
        AutomationBlueprint::new(
            "price-watch",
            "Price & availability watch",
            "Watch an exact product, flight, hotel, or listing and alert when your price or \
             availability condition is met.",
            "general",
            "0 */{interval_h} * * *",
            "Load the product-price-monitor skill and run the tick for this watch: {item}. Alert \
             condition: {condition}. Compare the normalized all-in price/availability against \
             stored state, suppress duplicate alerts, and never overwrite last-known-good state \
             with a failed fetch. If no condition is met, respond with [SILENT]. On the first run, \
             execute the skill's setup phase first: pin the exact item, verify one live fetch, and \
             write the watch contract state file.",
        )
        .with_slots(vec![
            text_slot(
                "item",
                "What exactly to watch?",
                "a product URL or exact flight/hotel/listing description",
            )
            .with_help("URL or precise description — variant, dates, seller"),
            text_slot(
                "condition",
                "Alert me when…",
                "the all-in price drops below my target",
            )
            .with_help("threshold price (state the currency), availability, or terms change"),
            enum_slot("interval_h", "How often?", "6", &["1", "3", "6", "12", "24"])
                .with_help("hours between checks — be gentle with rate limits"),
            deliver_slot(),
        ])
        .with_skills(&["product-price-monitor"])
        .with_tags(&["prices", "shopping", "travel", "monitor"]),
        AutomationBlueprint::new(
            "competitor-watch",
            "Competitor news watch",
            "Track named companies for material news — launches, pricing, funding, filings — with \
             a cited digest.",
            "general",
            "{minute} {hour} * * {dow}",
            "Load the competitor-news-monitor skill and run the tick for this watch: companies \
             {companies}; event categories {categories}. Collect incrementally from the last \
             cutoff, deduplicate by underlying event, score materiality against the watch contract, \
             and deliver a cited digest of material events only. If there are no material events, \
             respond with [SILENT]. On the first run, execute the skill's setup phase first: freeze \
             the watchlist, build source coverage, and write the watch contract state file.",
        )
        .with_slots(vec![
            text_slot(
                "companies",
                "Which companies?",
                "two or three competitors, by canonical name",
            )
            .with_help("canonical names and domains; aliases help dedup"),
            text_slot(
                "categories",
                "Which events matter?",
                "product launches, pricing changes, funding, partnerships, executive moves, incidents",
            ),
            time_slot("09:00"),
            weekday_slot("recurrence", "Repeat on", "monday"),
            deliver_slot(),
        ])
        .with_skills(&["competitor-news-monitor"])
        .with_tags(&["competitors", "news", "monitor", "research"]),
        AutomationBlueprint::new(
            "habit-checkin",
            "Habit check-in",
            "A recurring nudge to keep a habit on track and reflect on whether you did it.",
            "general",
            "{minute} {hour} * * {dow}",
            "Nudge the user about their habit: {habit}. Ask whether they did it today, keep it warm \
             and non-judgmental, and offer a one-line word of encouragement. One short message.",
        )
        .with_slots(vec![
            text_slot("habit", "Which habit?", "20 minutes of reading"),
            time_slot("20:00"),
            weekday_slot("recurrence", "Repeat on", "everyday"),
            deliver_slot(),
        ])
        .with_tags(&["habit", "wellbeing"]),
        AutomationBlueprint::new(
            "hydration-move",
            "Hydration & movement nudge",
            "A periodic nudge during the day to drink water, stand up, and stretch.",
            "general",
            // Minute-field steps (*/90) wrap per hour; the hour field carries the chosen cadence.
            "0 {start_hour}-{end_hour}/{interval_hours} * * 1-5",
            "Send the user a brief, friendly nudge to drink some water, stand up, and stretch for \
             a moment. Vary the wording each time so it doesn't feel robotic. One short line.",
        )
        .with_slots(vec![
            enum_slot("interval_hours", "How often?", "1", &["1", "2", "3"])
                .with_help("hours between nudges"),
            enum_slot("start_hour", "Start hour", "9", &["7", "8", "9", "10"])
                .with_help("first hour of the active window (24h)"),
            enum_slot("end_hour", "End hour", "17", &["16", "17", "18", "19"])
                .with_help("last hour of the active window (24h)"),
            deliver_slot(),
        ])
        .with_tags(&["wellbeing", "focus"]),
        AutomationBlueprint::new(
            "meal-plan",
            "Weekly meal plan",
            "A weekly meal plan plus a consolidated grocery list, tuned to your diet and how much \
             time you have to cook.",
            "weekly",
            "{minute} {hour} * * {dow}",
            "Build the user a meal plan for the coming week: {meals} per day, suited to a {diet} \
             diet and roughly {effort} cooking effort. Include a consolidated grocery list grouped \
             by aisle. Keep blueprints simple and skimmable.",
        )
        .with_slots(vec![
            enum_slot(
                "diet",
                "Diet?",
                "no restrictions",
                &["no restrictions", "vegetarian", "vegan", "high-protein", "low-carb"],
            ),
            enum_slot(
                "meals",
                "Meals per day?",
                "dinner only",
                &["dinner only", "lunch and dinner", "all three"],
            ),
            enum_slot("effort", "Cooking effort?", "quick", &["quick", "medium", "ambitious"]),
            time_slot("17:00"),
            enum_slot(
                "day",
                "Which day?",
                "sunday",
                &["sunday", "monday", "friday", "saturday"],
            ),
            deliver_slot(),
        ])
        .with_tags(&["weekly", "food"]),
        AutomationBlueprint::new(
            "learn-daily",
            "Daily learning drip",
            "One bite-sized lesson a day on a topic you want to learn, building progressively over time.",
            "daily",
            "{minute} {hour} * * {dow}",
            "Teach the user one bite-sized lesson about: {topic}. Build on earlier lessons so it \
             progresses rather than repeating. Keep it to a couple of short paragraphs with one \
             concrete example, and end with a single question to check understanding.",
        )
        .with_slots(vec![
            text_slot("topic", "Learn about…", "Spanish vocabulary"),
            time_slot("08:30"),
            weekday_slot("recurrence", "Repeat on", "weekdays"),
            deliver_slot(),
        ])
        .with_tags(&["learning", "daily"]),
        AutomationBlueprint::new(
            "gratitude-journal",
            "Gratitude & reflection prompt",
            "A gentle evening prompt to reflect on the day and note what went well.",
            "general",
            "{minute} {hour} * * {dow}",
            "Send the user a short, warm reflection prompt for the end of the day — invite them to \
             note one thing that went well, one thing they are grateful for, and one small win. If \
             they reply, acknowledge it kindly. One message.",
        )
        .with_slots(vec![
            time_slot("21:30"),
            weekday_slot("recurrence", "Repeat on", "everyday"),
            deliver_slot(),
        ])
        .with_tags(&["wellbeing", "reflection"]),
        AutomationBlueprint::new(
            "on-this-day",
            "On-this-day discovery",
            "A daily dose of curiosity: a notable historical event, fact, or word for the day.",
            "daily",
            "{minute} {hour} * * *",
            "Give the user one interesting '{flavor}' item for today — keep it short, surprising, \
             and genuinely interesting. One or two sentences, no filler.",
        )
        .with_slots(vec![
            enum_slot(
                "flavor",
                "What kind?",
                "on this day in history",
                &[
                    "on this day in history",
                    "word of the day",
                    "science fact",
                    "quote of the day",
                ],
            ),
            time_slot("07:30"),
            deliver_slot(),
        ])
        .with_tags(&["daily", "curiosity"]),
    ]
}

/// The catalog every surface lists: the built-ins. Resolved per call; plugin blueprints will be
/// appended here when the plugin manager is ported (no stub/shadow entry is invented).
pub fn list_blueprints() -> Vec<AutomationBlueprint> {
    catalog()
}

/// Look up a built-in blueprint by key. A `plugin:key` lookup returns None until
/// `cron.blueprint_plugins` is ported.
pub fn get_blueprint(key: &str) -> Option<AutomationBlueprint> {
    catalog().into_iter().find(|blueprint| blueprint.key == key)
}

/// First slot matching any of `names` or `slot_type`, else None.
fn slot<'a>(
    blueprint: &'a AutomationBlueprint,
    names: &[&str],
    slot_type: Option<SlotType>,
) -> Option<&'a BlueprintSlot> {
    blueprint.slots.iter().find(|slot| {
        names.contains(&slot.name.as_str()) || slot_type.is_some_and(|kind| slot.slot_type == kind)
    })
}

fn slot_default(blueprint: &AutomationBlueprint, names: &[&str]) -> Option<&str> {
    slot(blueprint, names, None)
        .and_then(|slot| slot.default.as_deref())
        .filter(|value| !value.is_empty())
}

// --- Renderers --------------------------------------------------------------------------------

/// Emit the JSON a form renderer (dashboard / GUI) needs for this blueprint.
pub fn blueprint_form_schema(blueprint: &AutomationBlueprint) -> Value {
    json!({
        "key": blueprint.key,
        "title": blueprint.title,
        "description": blueprint.description,
        "category": blueprint.category,
        "tags": blueprint.tags,
        "fields": blueprint.slots.iter().map(|slot| json!({
            "name": slot.name,
            "type": slot.slot_type.as_str(),
            "label": slot.label,
            "default": slot.default,
            "options": slot.options,
            "optional": slot.optional,
            "strict": slot.strict,
            "help": slot.help,
        })).collect::<Vec<_>>(),
    })
}

/// Build the flattened `/blueprint <key> slot=val …` command string. Uses each slot's default
/// when `values` is omitted (ready-to-paste for docs/dashboard). Free-text slots are quoted.
pub fn blueprint_slash_command(
    blueprint: &AutomationBlueprint,
    values: Option<&BTreeMap<String, String>>,
) -> String {
    let empty = BTreeMap::new();
    let values = values.unwrap_or(&empty);
    let mut parts = vec![format!("/blueprint {}", blueprint.key)];
    for slot in &blueprint.slots {
        let mut rendered = values
            .get(&slot.name)
            .or(slot.default.as_ref())
            .map_or("", String::as_str)
            .to_owned();
        if rendered.is_empty() && slot.optional {
            continue;
        }
        if slot.slot_type == SlotType::Text || rendered.contains(' ') {
            rendered = format!("\"{}\"", rendered.replace('"', "\\\""));
        }
        parts.push(format!("{}={}", slot.name, rendered));
    }
    parts.join(" ")
}

/// Percent-encode one URL component (`urllib.parse.quote_plus` for query parts; spaces become
/// `+`). Unreserved bytes stay literal, everything else becomes `%XX`.
fn url_encode(value: &str, plus_space: bool) -> String {
    let mut out = String::new();
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(byte as char)
            }
            b' ' if plus_space => out.push('+'),
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// Build the `hermes://blueprint/<key>?slot=val` deep-link URL.
pub fn blueprint_deeplink(
    blueprint: &AutomationBlueprint,
    values: Option<&BTreeMap<String, String>>,
) -> String {
    let empty = BTreeMap::new();
    let values = values.unwrap_or(&empty);
    let query: Vec<String> = blueprint
        .slots
        .iter()
        .filter_map(|slot| {
            let value = values.get(&slot.name).or(slot.default.as_ref())?;
            if value.is_empty() {
                return None;
            }
            Some(format!("{}={}", url_encode(&slot.name, true), url_encode(value, true)))
        })
        .collect();
    let qs = if query.is_empty() {
        String::new()
    } else {
        format!("?{}", query.join("&"))
    };
    format!("hermes://blueprint/{}{qs}", url_encode(&blueprint.key, false))
}

/// A short human-readable description of when a blueprint runs (defaults).
fn humanize_schedule(blueprint: &AutomationBlueprint) -> String {
    let sched = &blueprint.schedule_template;
    if let Some(step) = sched.strip_prefix("*/") {
        let every = slot_default(blueprint, &["interval_min"]).map_or_else(
            || step.split_whitespace().next().unwrap_or("").to_owned(),
            |value| value.to_owned(),
        );
        return format!("every {every} minutes");
    }
    if sched.contains("{interval_hours}") {
        let every = slot_default(blueprint, &["interval_hours"]).unwrap_or("1");
        let scope = if sched.contains("* * 1-5") {
            "weekdays, "
        } else {
            ""
        };
        return if every == "1" {
            format!("{scope}every hour")
        } else {
            format!("{scope}every {every} hours")
        };
    }
    let when = slot(blueprint, &[], Some(SlotType::Time))
        .and_then(|slot| slot.default.as_deref())
        .filter(|value| !value.is_empty());
    if sched.contains("* * 1-5") {
        return match when {
            Some(when) => format!("weekdays at {when}"),
            None => "every weekday".to_owned(),
        };
    }
    if sched.contains("{dow}") {
        let scope = slot_default(blueprint, &["day", "recurrence"]).unwrap_or("");
        return match (scope, when) {
            (scope, Some(when)) if !scope.is_empty() => format!("{scope} at {when}"),
            (_, Some(when)) => format!("at {when}"),
            _ => "on a schedule".to_owned(),
        };
    }
    match when {
        Some(when) => format!("daily at {when}"),
        None => "on a schedule".to_owned(),
    }
}

/// Unified serializable shape (docs generator + dashboard API): form schema + ready-to-paste
/// slash command + deep-link URL + human-readable schedule.
pub fn blueprint_catalog_entry(blueprint: &AutomationBlueprint) -> Value {
    let mut entry = match blueprint_form_schema(blueprint) {
        Value::Object(entry) => entry,
        _ => unreachable!("form schema is always an object"),
    };
    let source = if blueprint.plugin.is_empty() {
        "builtin"
    } else {
        "plugin"
    };
    entry.insert("source".to_owned(), json!(source));
    entry.insert(
        "plugin".to_owned(),
        if blueprint.plugin.is_empty() {
            Value::Null
        } else {
            Value::String(blueprint.plugin.clone())
        },
    );
    entry.insert(
        "schedule".to_owned(),
        Value::String(blueprint.schedule_template.clone()),
    );
    entry.insert(
        "scheduleHuman".to_owned(),
        Value::String(humanize_schedule(blueprint)),
    );
    entry.insert(
        "command".to_owned(),
        Value::String(blueprint_slash_command(blueprint, None)),
    );
    entry.insert(
        "appUrl".to_owned(),
        Value::String(blueprint_deeplink(blueprint, None)),
    );
    Value::Object(entry)
}

// --- Fill + validate + translate to a create_job spec -----------------------------------------

fn placeholder_names(template: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else { break };
        names.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
    names
}

/// Replace `{slot}` placeholders from `values`, preserving literal text. A missing value uses
/// the caller's error context (upstream `str.format` `KeyError`).
fn interpolate(
    template: &str,
    values: &BTreeMap<String, String>,
    context: &str,
) -> Result<String, BlueprintFillError> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let Some(end) = after.find('}') else {
            out.push('{');
            rest = after;
            continue;
        };
        let name = &after[..end];
        let value = values.get(name).ok_or_else(|| {
            BlueprintFillError::new(format!("{context} missing value for '{name}'"))
        })?;
        out.push_str(value);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    Ok(out)
}

/// Match upstream `_TIME_RE = ^([01]?\d|2[0-3]):([0-5]\d)$` after `.strip()`.
fn parse_time(value: &str) -> Option<(u32, u32)> {
    let value = value.trim();
    let (hour, minute) = value.split_once(':')?;
    if hour.is_empty()
        || hour.len() > 2
        || minute.len() != 2
        || !hour.bytes().all(|byte| byte.is_ascii_digit())
        || !minute.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    let hour: u32 = hour.parse().ok()?;
    let minute: u32 = minute.parse().ok()?;
    (hour <= 23 && minute <= 59).then_some((hour, minute))
}

/// Fill the schedule_template placeholders from resolved slot values.
fn resolve_schedule(
    blueprint: &AutomationBlueprint,
    values: &BTreeMap<String, String>,
) -> Result<String, BlueprintFillError> {
    let sched = &blueprint.schedule_template;

    // A free-text `schedule` slot passes through verbatim (full flexibility).
    if let Some(schedule) = values.get("schedule").filter(|value| !value.is_empty()) {
        return Ok(schedule.clone());
    }

    let mut repl: BTreeMap<String, String> = BTreeMap::new();

    if sched.contains("{minute}") || sched.contains("{hour}") {
        let time = values
            .get("time")
            .filter(|value| !value.is_empty())
            .ok_or_else(|| BlueprintFillError::new("a time is required"))?;
        let (hour, minute) = parse_time(time).ok_or_else(|| {
            BlueprintFillError::new(format!("invalid time '{time}' — use HH:MM (24h)"))
        })?;
        repl.insert("hour".to_owned(), hour.to_string());
        repl.insert("minute".to_owned(), minute.to_string());
    }

    if sched.contains("{dow}") {
        if let Some(preset) = values.get("recurrence") {
            let preset = preset.to_ascii_lowercase();
            let dow = WEEKDAY_PRESETS
                .iter()
                .find(|(name, _)| *name == preset.as_str())
                .map(|(_, dow)| *dow)
                .ok_or_else(|| {
                    BlueprintFillError::new(format!(
                        "unknown recurrence '{preset}' — one of {}",
                        weekday_keys().join(", ")
                    ))
                })?;
            repl.insert("dow".to_owned(), dow.to_owned());
        } else if let Some(day) = values.get("day") {
            let day = day.to_ascii_lowercase();
            let dow = DAY_TO_DOW
                .iter()
                .find(|(name, _)| *name == day.as_str())
                .map(|(_, dow)| *dow)
                .ok_or_else(|| BlueprintFillError::new(format!("unknown day '{day}'")))?;
            repl.insert("dow".to_owned(), dow.to_owned());
        } else {
            repl.insert("dow".to_owned(), "*".to_owned());
        }
    }

    if sched.contains("{interval_min}") {
        let interval = values.get("interval_min").map_or("", String::as_str).trim();
        if interval.is_empty()
            || !interval.bytes().all(|byte| byte.is_ascii_digit())
            || !interval.bytes().any(|byte| byte != b'0')
        {
            return Err(BlueprintFillError::new(format!(
                "invalid interval '{interval}' — minutes as a positive integer"
            )));
        }
        repl.insert("interval_min".to_owned(), interval.to_owned());
    }

    // Remaining {slot} placeholders are filled verbatim from validated enum/text slots.
    for name in placeholder_names(sched) {
        if !repl.contains_key(&name) {
            if let Some(value) = values.get(&name) {
                repl.insert(name, value.clone());
            }
        }
    }

    interpolate(sched, &repl, "schedule template")
}

/// Validate `values` and return `cron.jobs.create_job` kwargs.
///
/// Missing required slots raise [`BlueprintFillError`] naming the slot (forms show field errors,
/// the agent knows what to ask). Unknown slot names are rejected (a typo'd `tiem=07:15` must not
/// silently create a job with the default time). Strict enums are checked against their options.
pub fn fill_blueprint(
    blueprint: &AutomationBlueprint,
    values: &BTreeMap<String, String>,
    origin: Option<Value>,
) -> Result<Map<String, Value>, BlueprintFillError> {
    let names: Vec<&str> = blueprint.slots.iter().map(|s| s.name.as_str()).collect();
    let unknown: Vec<&str> = values
        .keys()
        .map(String::as_str)
        .filter(|name| !names.contains(name))
        .collect();
    if !unknown.is_empty() {
        return Err(BlueprintFillError::new(format!(
            "unknown slot{}: {} — valid: {}",
            if unknown.len() > 1 { "s" } else { "" },
            unknown.join(", "),
            names.join(", ")
        )));
    }

    let mut resolved: BTreeMap<String, String> = BTreeMap::new();
    for slot in &blueprint.slots {
        let raw = values.get(&slot.name).or(slot.default.as_ref());
        if raw.is_none_or(|value| value.is_empty()) {
            if slot.optional {
                continue;
            }
            return Err(BlueprintFillError::new(format!(
                "missing required value: {} ({})",
                slot.name, slot.label
            )));
        }
        let raw = raw.expect("non-empty raw value");
        if slot.slot_type == SlotType::Enum
            && slot.strict
            && !slot.options.is_empty()
            && !slot.options.iter().any(|option| option == raw)
        {
            return Err(BlueprintFillError::new(format!(
                "{}='{}' not allowed — one of {}",
                slot.name,
                raw,
                slot.options.join(", ")
            )));
        }
        resolved.insert(slot.name.clone(), raw.clone());
    }

    let schedule = resolve_schedule(blueprint, &resolved)?;
    let prompt = interpolate(&blueprint.prompt_template, &resolved, "blueprint prompt")?;

    let mut spec = Map::new();
    spec.insert("prompt".to_owned(), Value::String(prompt));
    spec.insert("schedule".to_owned(), Value::String(schedule));
    spec.insert("name".to_owned(), Value::String(blueprint.title.clone()));
    spec.insert(
        "deliver".to_owned(),
        Value::String(
            resolved
                .get("deliver")
                .cloned()
                .unwrap_or_else(|| blueprint.deliver_default.clone()),
        ),
    );
    if !blueprint.skills.is_empty() {
        let skills: Vec<Value> = blueprint.skills.iter().map(|s| json!(s)).collect();
        spec.insert("skills".to_owned(), Value::Array(skills));
    }
    if let Some(origin) = origin {
        spec.insert("origin".to_owned(), origin);
    }
    Ok(spec)
}
