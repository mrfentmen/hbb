//! Readable, distinguishable button labels for the Telegram `/model` picker (@ `a6d60ed`).
//!
//! PARITY: `plugins/platforms/telegram/telegram_picker_labels.py` — display-only labels; callback
//! data still carries the catalog index, so the full model id is what gets selected. A shared
//! namespace is stripped, over-budget ids lose their middle, and look-alikes are re-shortened
//! around the span where they differ before a stable catalog ordinal is used.
//!
//! Divergences: `os.path.commonprefix` and Python's character-based slicing are rebuilt from
//! `chars()`; the plan-word suffix comes from a caller callback instead of the adapter's config.
//! No crate env reads are needed — every input is passed in.

use std::collections::HashMap;

/// What a full-width phone button shows before the client ellipsizes it.
pub const MODEL_LABEL_BUDGET: usize = 44;

/// Upstream `shared_label_prefix`: the namespace every id shares, cut after a dot. Only when
/// some id is over budget, computed over the whole list so labels stay stable across pages.
pub fn shared_label_prefix(model_ids: &[String]) -> String {
    if model_ids.len() < 2
        || model_ids
            .iter()
            .map(|id| id.chars().count())
            .max()
            .unwrap_or(0)
            <= MODEL_LABEL_BUDGET
    {
        return String::new();
    }
    let common = common_prefix_many(model_ids);
    // Python regex `m.end()` is a character index, so count dots in chars, not bytes.
    let mut cut = 0usize;
    for (index, character) in common.chars().enumerate() {
        if character == '.' {
            cut = index + 1;
        }
    }
    if model_ids.iter().all(|id| id.chars().count() > cut) {
        common.chars().take(cut).collect()
    } else {
        String::new()
    }
}

fn common_prefix_chars(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(a, b)| a == b)
        .count()
}

fn common_prefix_many(names: &[String]) -> String {
    let Some(first) = names.first() else {
        return String::new();
    };
    let mut common = first.clone();
    for name in &names[1..] {
        let length = common_prefix_chars(&common, name);
        common = common.chars().take(length).collect();
    }
    common
}

fn strip(model_id: &str, prefix: &str) -> String {
    let short = if !prefix.is_empty() {
        model_id.strip_prefix(prefix).unwrap_or(model_id)
    } else {
        model_id
    };
    short.rsplit('/').next().unwrap_or(short).to_string()
}

fn with_suffix(short: &str, suffix: &str) -> String {
    if suffix.is_empty() {
        short.to_string()
    } else {
        format!("{short} · {suffix}")
    }
}

fn room(suffix: &str) -> usize {
    MODEL_LABEL_BUDGET.saturating_sub(if suffix.is_empty() {
        0
    } else {
        suffix.chars().count() + 3
    })
}

/// Upstream `model_button_label`: namespace stripped; over budget, the middle goes so the
/// distinguishing tail (family, version, date) stays visible.
pub fn model_button_label(model_id: &str, prefix: &str, suffix: &str) -> String {
    let short = strip(model_id, prefix);
    let room = room(suffix);
    let characters: Vec<char> = short.chars().collect();
    let short = if characters.len() > room {
        let head = (room / 3).max(4).min(room.saturating_sub(1));
        let tail = room.saturating_sub(head + 1);
        let mut label: String = characters[..head].iter().collect();
        label.push('…');
        if tail > 0 {
            label.extend(characters[characters.len() - tail..].iter());
        }
        label
    } else {
        short
    };
    with_suffix(&short, suffix)
}

/// Upstream `_around_difference`: keep a short head, then a window starting just before the
/// first character where `name` differs from its look-alikes.
fn around_difference(name: &str, others: &[&str], room: usize) -> String {
    let characters: Vec<char> = name.chars().collect();
    if characters.len() <= room {
        return name.to_string();
    }
    let mut difference = 0usize;
    for other in others {
        difference = difference.max(common_prefix_chars(name, other));
    }
    if difference < room.saturating_sub(4) {
        let end = room.saturating_sub(1).min(characters.len());
        let mut label: String = characters[..end].iter().collect();
        label.push('…');
        return label;
    }
    let head = (room / 4).max(4).min(room.saturating_sub(1));
    let start = difference
        .saturating_sub(4)
        .max(head + 1)
        .min(characters.len());
    let end = (start + room.saturating_sub(head + 1)).min(characters.len());
    let mut body = characters[start..end].to_vec();
    if end < characters.len() && !body.is_empty() {
        body.pop();
        body.push('…');
    }
    let mut label: String = characters[..head].iter().collect();
    label.push('…');
    label.extend(body);
    label
}

/// Groups of two or more equal labels, ordered by first occurrence.
fn clashes(labels: &[String]) -> Vec<Vec<usize>> {
    let mut groups: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, label) in labels.iter().enumerate() {
        groups.entry(label.as_str()).or_default().push(index);
    }
    let mut duplicates: Vec<Vec<usize>> = groups
        .into_values()
        .filter(|group| group.len() > 1)
        .collect();
    duplicates.sort_by_key(|group| group[0]);
    duplicates
}

/// Upstream `model_button_labels`: labels for the WHOLE catalog, unique within it. Ids whose
/// head/tail names collide are re-shortened around their difference; a catalog-position ordinal
/// is the last resort so two buttons never read the same while selecting different models.
pub fn model_button_labels<F>(model_ids: &[String], suffix_for: F) -> Vec<String>
where
    F: Fn(&str) -> String,
{
    let prefix = shared_label_prefix(model_ids);
    let names = model_ids.to_vec();
    let suffixes: Vec<String> = model_ids.iter().map(|id| suffix_for(id)).collect();
    let mut labels: Vec<String> = model_ids
        .iter()
        .zip(&suffixes)
        .map(|(id, suffix)| model_button_label(id, &prefix, suffix))
        .collect();

    // Clashes resolve on full ids: `org/` can be all that differs. Compare without the plan word.
    let plain: Vec<String> = model_ids
        .iter()
        .map(|id| model_button_label(id, &prefix, ""))
        .collect();
    for group in clashes(&plain) {
        for index in &group {
            let mut others: Vec<&str> = group
                .iter()
                .filter(|other| names[**other] != names[*index])
                .map(|other| names[**other].as_str())
                .collect();
            if others.is_empty() {
                others.push("");
            }
            labels[*index] = with_suffix(
                &around_difference(&names[*index], &others, room(&suffixes[*index])),
                &suffixes[*index],
            );
        }
    }

    for group in clashes(&labels) {
        for index in &group {
            let tag = format!(" #{}", *index + 1);
            let reduced = room(&suffixes[*index]).saturating_sub(tag.chars().count());
            let base = around_difference(&names[*index], &[""], reduced);
            labels[*index] = with_suffix(&format!("{base}{tag}"), &suffixes[*index]);
        }
    }
    labels
}
