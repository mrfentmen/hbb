//! Parity oracles for `skills/research/arxiv/scripts/search_arxiv.py` @ a6d60ed.
//! No live network: the executor seam takes a fixture closure.

use hermes_tools::search_arxiv::{
    build_query_url, format_results, map_sort, parse_atom_xml, parse_cli_args, percent_encode,
    search_with_fetch, truncate_abstract, CliAction, SearchArxivError, SearchArxivParams,
    MISSING_QUERY_MESSAGE, NO_RESULTS_MESSAGE,
};

fn params(
    query: Option<&str>,
    author: Option<&str>,
    category: Option<&str>,
    ids: Option<&str>,
    max_results: u32,
    sort: &str,
) -> SearchArxivParams {
    SearchArxivParams {
        query: query.map(str::to_string),
        author: author.map(str::to_string),
        category: category.map(str::to_string),
        ids: ids.map(str::to_string),
        max_results,
        sort: sort.to_string(),
    }
}

const FEED_ONE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom" xmlns:opensearch="http://a9.com/-/spec/opensearch/1.1/">
<opensearch:totalResults>42</opensearch:totalResults>
<entry>
<title>Attention
Is All You Need</title>
<id>http://arxiv.org/abs/1706.03762v7</id>
<published>2017-06-12T17:57:34Z</published>
<updated>2023-05-29T00:00:00Z</updated>
<author><name>Ashish Vaswani</name></author>
<author><name>Illia Polosukhin</name></author>
<summary>We propose the Transformer, a novel neural network architecture based solely on attention mechanisms.</summary>
<category term="cs.CL" />
<category term="cs.LG" />
</entry>
</feed>"#;

const FEED_EMPTY: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns="http://www.w3.org/2005/Atom"><title>empty</title></feed>"#;

#[test]
fn query_only_builds_all_prefix() {
    let url = build_query_url(&params(Some("GRPO reinforcement learning"), None, None, None, 5, "relevance")).expect("url");
    assert_eq!(
        url,
        "https://export.arxiv.org/api/query?search_query=all:GRPO%20reinforcement%20learning&max_results=5&sortBy=relevance&sortOrder=descending"
    );
}

#[test]
fn combined_parts_join_with_and() {
    let url = build_query_url(&params(
        Some("transformer"),
        Some("Yann LeCun"),
        Some("cs.AI"),
        None,
        10,
        "date",
    ))
    .expect("url");
    assert_eq!(
        url,
        "https://export.arxiv.org/api/query?search_query=all:transformer+AND+au:Yann%20LeCun+AND+cat:cs.AI&max_results=10&sortBy=submittedDate&sortOrder=descending"
    );
}

#[test]
fn ids_path_uses_id_list_and_ignores_query_parts() {
    let url = build_query_url(&params(Some("ignored"), Some("ignored"), None, Some("2402.03300,2401.12345"), 5, "relevance")).expect("url");
    assert_eq!(
        url,
        "https://export.arxiv.org/api/query?id_list=2402.03300,2401.12345&max_results=5&sortBy=relevance&sortOrder=descending"
    );
}

#[test]
fn missing_selector_returns_upstream_message() {
    let err = build_query_url(&params(None, None, None, None, 5, "relevance")).expect_err("must fail");
    assert_eq!(
        err,
        SearchArxivError::MissingQuery(MISSING_QUERY_MESSAGE.to_string())
    );
    assert_eq!(err.to_string(), MISSING_QUERY_MESSAGE);
}

#[test]
fn sort_map_matches_upstream() {
    assert_eq!(map_sort("relevance"), "relevance");
    assert_eq!(map_sort("date"), "submittedDate");
    assert_eq!(map_sort("updated"), "lastUpdatedDate");
    assert_eq!(map_sort("submittedDate"), "submittedDate");
}

#[test]
fn quote_encodes_spaces_but_keeps_slash() {
    assert_eq!(percent_encode("a b/c"), "a%20b/c");
}

#[test]
fn parse_single_entry_matches_upstream_fields() {
    let feed = parse_atom_xml(FEED_ONE).expect("parse");
    assert_eq!(feed.total, Some(42));
    assert_eq!(feed.entries.len(), 1);
    let entry = &feed.entries[0];
    assert_eq!(entry.title, "Attention Is All You Need");
    assert_eq!(entry.arxiv_id, "1706.03762");
    assert_eq!(entry.version, "v7");
    assert_eq!(entry.full_id, "1706.03762v7");
    assert_eq!(entry.published, "2017-06-12");
    assert_eq!(entry.updated, "2023-05-29");
    assert_eq!(entry.authors, vec!["Ashish Vaswani", "Illia Polosukhin"]);
    assert_eq!(entry.categories, vec!["cs.CL", "cs.LG"]);
    assert_eq!(entry.abs_url(), "https://arxiv.org/abs/1706.03762");
    assert_eq!(entry.pdf_url(), "https://arxiv.org/pdf/1706.03762");
}

#[test]
fn parse_empty_feed_returns_no_entries() {
    let feed = parse_atom_xml(FEED_EMPTY).expect("parse");
    assert!(feed.entries.is_empty());
    assert_eq!(feed.total, None);
    assert_eq!(format_results(&feed), format!("{NO_RESULTS_MESSAGE}\n"));
}

#[test]
fn format_results_matches_upstream_layout() {
    let feed = parse_atom_xml(FEED_ONE).expect("parse");
    let out = format_results(&feed);
    assert!(out.starts_with("Found 42 results (showing 1)\n\n"));
    assert!(out.contains("1. Attention Is All You Need\n"));
    assert!(out.contains("   ID: 1706.03762v7 | Published: 2017-06-12 | Updated: 2023-05-29\n"));
    assert!(out.contains("   Authors: Ashish Vaswani, Illia Polosukhin\n"));
    assert!(out.contains("   Categories: cs.CL, cs.LG\n"));
    assert!(out.contains("   Abstract: We propose the Transformer"));
    assert!(out.contains("   Links: https://arxiv.org/abs/1706.03762 | https://arxiv.org/pdf/1706.03762\n"));
}

#[test]
fn abstract_truncates_at_300_chars_with_ellipsis() {
    let long = "a".repeat(301);
    let truncated = truncate_abstract(&long);
    assert_eq!(truncated.len(), 303);
    assert!(truncated.ends_with("..."));
    assert_eq!(truncate_abstract(&"a".repeat(300)).len(), 300);
}

#[test]
fn old_format_id_without_abs_keeps_first_v_split() {
    let xml = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><entry><title>t</title><id>hep-th/0601001v2</id><published>2006-01-01T00:00:00Z</published><updated>2006-01-02T00:00:00Z</updated><summary>s</summary></entry></feed>"#;
    let feed = parse_atom_xml(xml).expect("parse");
    assert_eq!(feed.entries[0].full_id, "hep-th/0601001v2");
    assert_eq!(feed.entries[0].arxiv_id, "hep-th/0601001");
    assert_eq!(feed.entries[0].version, "v2");
}

#[test]
fn search_with_fetch_uses_pure_url_and_fixture() {
    let p = params(Some("GRPO"), None, None, None, 5, "relevance");
    let expected_url = build_query_url(&p).expect("url");
    let feed = search_with_fetch(&p, |url| {
        assert_eq!(url, expected_url.as_str());
        Ok(FEED_ONE.to_string())
    })
    .expect("search");
    assert_eq!(feed.entries.len(), 1);
    assert_eq!(feed.entries[0].arxiv_id, "1706.03762");
}

#[test]
fn search_with_fetch_propagates_missing_query_without_calling_fetch() {
    let p = params(None, None, None, None, 5, "relevance");
    let err = search_with_fetch(&p, |_| panic!("fetch must not run")).expect_err("must fail");
    assert!(matches!(err, SearchArxivError::MissingQuery(_)));
}

#[test]
fn cli_parses_positional_query_and_flags() {
    let argv: Vec<String> = ["transformer", "attention", "--max", "10", "--sort", "date"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    match parse_cli_args(&argv).expect("parse") {
        CliAction::Search(p) => {
            assert_eq!(p.query.as_deref(), Some("transformer attention"));
            assert_eq!(p.max_results, 10);
            assert_eq!(p.sort, "date");
        }
        CliAction::Help => panic!("expected search"),
    }
}

#[test]
fn cli_parses_author_category_and_id() {
    let argv: Vec<String> = ["--author", "Yann LeCun", "--category", "cs.AI", "--id", "2402.03300"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    match parse_cli_args(&argv).expect("parse") {
        CliAction::Search(p) => {
            assert_eq!(p.author.as_deref(), Some("Yann LeCun"));
            assert_eq!(p.category.as_deref(), Some("cs.AI"));
            assert_eq!(p.ids.as_deref(), Some("2402.03300"));
        }
        CliAction::Help => panic!("expected search"),
    }
}

#[test]
fn cli_help_on_empty_and_flags() {
    assert_eq!(parse_cli_args(&[]).expect("parse"), CliAction::Help);
    assert_eq!(
        parse_cli_args(&["-h".to_string()]).expect("parse"),
        CliAction::Help
    );
    assert_eq!(
        parse_cli_args(&["--help".to_string()]).expect("parse"),
        CliAction::Help
    );
}

#[test]
fn cli_rejects_non_integer_max() {
    let argv: Vec<String> = ["--max", "many"].iter().map(|s| s.to_string()).collect();
    let err = parse_cli_args(&argv).expect_err("must fail");
    assert!(matches!(err, SearchArxivError::InvalidMaxResults(_)));
}
