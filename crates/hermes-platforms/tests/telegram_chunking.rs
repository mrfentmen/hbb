//! Parity tests for the pinned `plugins/platforms/telegram/telegram_chunking.py` port.
//! Mirrors `tests/gateway/test_telegram_split_entities.py`: a chunk that lands inside an
//! inline entity is closed and reopened, literal markers stay literal, and a dense-punctuation
//! reply is re-cut by the escape ratio. `truncate_message` is supplied by the same local test
//! double for both split paths; production code is not mocked.

use hermes_platforms::telegram_chunking::{
    open_mdv2_entities, separate_chunk_indicator_from_fence, split_formatted_mdv2,
    split_raw_carrying_emphasis, ENTITY_CARRY_RESERVE,
};
use std::cell::RefCell;

fn utf16_len(s: &str) -> usize {
    s.chars().map(|c| c.len_utf16()).sum()
}

/// Whitespace splitter with the upstream indicator reserve: the real `truncate_message`
/// contract the chunking module consumes (newline/space split, `(N/M)` markers).
fn truncate_at_whitespace(content: &str, budget: usize) -> Vec<String> {
    let reserve = 12;
    let mut pieces = Vec::new();
    let mut remaining = content.to_string();
    loop {
        let limit = budget.saturating_sub(reserve).max(1);
        if utf16_len(&remaining) <= limit {
            pieces.push(remaining);
            break;
        }
        let chars: Vec<char> = remaining.chars().collect();
        let region = chars.len().min(limit);
        let mut split = region;
        if let Some(p) = chars[..region].iter().rposition(|&c| c == '\n') {
            if p >= region / 2 {
                split = p;
            }
        }
        if split == region {
            if let Some(p) = chars[..region].iter().rposition(|&c| c == ' ') {
                if p >= region / 2 {
                    split = p;
                }
            }
        }
        if split < 1 {
            split = region.max(1);
        }
        pieces.push(chars[..split].iter().copied().collect());
        remaining = chars[split..]
            .iter()
            .copied()
            .collect::<String>()
            .trim_start()
            .to_string();
        if remaining.is_empty() {
            break;
        }
    }
    let total = pieces.len();
    pieces
        .into_iter()
        .enumerate()
        .map(|(i, piece)| format!("{} ({}/{})", piece, i + 1, total))
        .collect()
}

/// Text before a raw ` (N/M)` or escaped ` \(N/M\)` marker.
fn body_of(chunk: &str) -> &str {
    let Some(end) = chunk.strip_suffix(')').map(|s| s.len()) else {
        return chunk;
    };
    let tail = chunk[..end].strip_suffix('\\').unwrap_or(&chunk[..end]);
    let Some(slash) = tail.rfind('/') else {
        return chunk;
    };
    let m = &tail[slash + 1..];
    let Some(open) = tail[..slash].rfind('(') else {
        return chunk;
    };
    let n = &tail[open + 1..slash];
    if n.is_empty()
        || m.is_empty()
        || !n.bytes().all(|b| b.is_ascii_digit())
        || !m.bytes().all(|b| b.is_ascii_digit())
    {
        return chunk;
    }
    let before = &tail[..open];
    if before.ends_with(" \\") {
        &chunk[..before.len() - 2]
    } else if before.ends_with(' ') {
        &chunk[..before.len() - 1]
    } else {
        chunk
    }
}

fn count_special(s: &str) -> usize {
    s.chars()
        .filter(|c| {
            matches!(
                c,
                '_' | '*'
                    | '['
                    | ']'
                    | '('
                    | ')'
                    | '~'
                    | '`'
                    | '>'
                    | '#'
                    | '+'
                    | '-'
                    | '='
                    | '|'
                    | '{'
                    | '}'
                    | '.'
                    | '!'
                    | '\\'
            )
        })
        .count()
}

#[test]
fn chunk_indicator_on_a_fence_moves_to_its_own_line() {
    assert_eq!(
        separate_chunk_indicator_from_fence("``` \\(1/2\\)"),
        "```\n\\(1/2\\)"
    );
    assert_eq!(
        separate_chunk_indicator_from_fence("prefix\n``` (2/3)\nrest"),
        "prefix\n```\n(2/3)\nrest"
    );
    assert_eq!(
        separate_chunk_indicator_from_fence("``` text\ncode"),
        "``` text\ncode"
    );
    assert_eq!(
        separate_chunk_indicator_from_fence("``` \\(1/2\\)x"),
        "``` \\(1/2\\)x"
    );
}

#[test]
fn open_entities_follow_the_bot_api_parser() {
    assert_eq!(open_mdv2_entities("*bold"), vec!["*".to_owned()]);
    assert_eq!(open_mdv2_entities("*bold*"), Vec::<String>::new());
    assert_eq!(
        open_mdv2_entities("__a *b"),
        vec!["__".to_owned(), "*".to_owned()]
    );
    assert_eq!(open_mdv2_entities("a \\*literal"), Vec::<String>::new());
    assert_eq!(open_mdv2_entities("`*code` *real"), vec!["*".to_owned()]);
    assert_eq!(
        open_mdv2_entities("[*link](url) *real"),
        vec!["*".to_owned()]
    );
    assert_eq!(open_mdv2_entities("**>quoted||"), Vec::<String>::new());
    assert_eq!(
        open_mdv2_entities("||spoiler|| ~strike"),
        vec!["~".to_owned()]
    );
}

#[test]
fn formatted_split_keeps_inline_entities_balanced() {
    let content = format!("{}*{}* tail", "x".repeat(9), "bold word ".repeat(500));
    let budgets = RefCell::new(Vec::new());
    let truncate = |text: &str, budget: usize| {
        budgets.borrow_mut().push(budget);
        truncate_at_whitespace(text, budget)
    };
    let chunks = split_formatted_mdv2(&content, 4096, &truncate);

    assert!(chunks.len() >= 2);
    assert!(budgets.borrow().contains(&(4096 - ENTITY_CARRY_RESERVE)));
    let mut carried = false;
    for chunk in &chunks {
        let body = body_of(chunk);
        assert_eq!(open_mdv2_entities(body), Vec::<String>::new(), "{body}");
        assert!(
            !body.contains("\\*") && !body.contains("\\~") && !body.contains("\\|"),
            "{body}"
        );
        assert!(utf16_len(chunk) <= 4096, "{}", utf16_len(chunk));
        if body.starts_with('*') || body.ends_with('*') {
            carried = true;
        }
    }
    assert!(carried, "no inline entity was carried: {chunks:?}");
}

#[test]
fn formatted_split_without_entities_keeps_the_plain_cut() {
    let content = "plain words in a long reply ".repeat(220);
    let budgets = RefCell::new(Vec::new());
    let truncate = |text: &str, budget: usize| {
        budgets.borrow_mut().push(budget);
        truncate_at_whitespace(text, budget)
    };
    let expected: Vec<String> = truncate_at_whitespace(&content, 4096)
        .into_iter()
        .map(|chunk| {
            let (body, indicator) = chunk.rsplit_once(" (").unwrap();
            let indicator = indicator.strip_suffix(')').unwrap();
            format!("{body} \\({indicator}\\)")
        })
        .collect();
    assert_eq!(split_formatted_mdv2(&content, 4096, &truncate), expected);
    assert_eq!(*budgets.borrow(), vec![4096]);
}

#[test]
fn raw_split_closes_and_reopens_bold_and_bold_italic() {
    let truncate = |text: &str, budget: usize| truncate_at_whitespace(text, budget);
    let len = |s: &str| utf16_len(s);
    for (wrapper, styled) in [("**", "**"), ("***", "***")] {
        let content = format!("{wrapper}{}done{wrapper}", "word ".repeat(6000));
        let (raw, carried) = split_raw_carrying_emphasis(&content, 4096, &truncate, &len, None);
        assert!(carried.len() > 3, "{}", carried.len());
        assert_eq!(carried.len(), raw.len());
        for chunk in &carried {
            let body = body_of(chunk);
            assert!(body.starts_with(styled) && body.ends_with(styled), "{body}");
        }
    }
}

#[test]
fn raw_split_leaves_literal_markers_and_a_final_backslash_alone() {
    let truncate = |text: &str, budget: usize| truncate_at_whitespace(text, budget);
    let len = |s: &str| utf16_len(s);
    let content = format!(
        "Use \\*args here. {}C:\\",
        "plain words in the reply ".repeat(220)
    );
    let (raw, carried) = split_raw_carrying_emphasis(&content, 4096, &truncate, &len, None);
    assert_eq!(carried, raw);
    let visible: String = raw.iter().map(|c| body_of(c)).collect();
    assert_eq!(visible.matches('*').count(), 1);
    assert!(visible.ends_with("C:\\"));

    let content = format!("_{}done_", "word ".repeat(1200));
    let (raw, carried) = split_raw_carrying_emphasis(&content, 4096, &truncate, &len, None);
    assert_eq!(carried, raw);
    let visible: String = raw.iter().map(|c| body_of(c)).collect();
    assert_eq!(visible.matches('_').count(), 2);
}

#[test]
fn dense_punctuation_rescales_the_raw_budget() {
    let truncate = |text: &str, budget: usize| truncate_at_whitespace(text, budget);
    let len = |s: &str| utf16_len(s);
    let formatted_len = |s: &str| utf16_len(s) + count_special(s);
    for content in [
        ".".repeat(10000),
        format!("```text\n{}\n```", ".".repeat(10000)),
    ] {
        let (_, chunks) =
            split_raw_carrying_emphasis(&content, 4096, &truncate, &len, Some(&formatted_len));
        assert!(chunks.len() <= 6, "{}", chunks.len());
        assert!(chunks.iter().all(|c| formatted_len(c) <= 4096));
        assert_eq!(
            chunks.iter().map(|c| c.matches('.').count()).sum::<usize>(),
            10000
        );
    }
}

#[test]
fn huge_bold_paragraph_carries_every_chunk() {
    let truncate = |text: &str, budget: usize| truncate_at_whitespace(text, budget);
    let len = |s: &str| utf16_len(s);
    let content = format!("**{}end**", "word \\* ".repeat(20000));
    let (_, carried) = split_raw_carrying_emphasis(&content, 4096, &truncate, &len, None);
    assert!(carried.len() > 30);
    assert!(carried.iter().all(|c| body_of(c).starts_with("**")));
}
