//! Parity oracles for
//! `optional-skills/research/osint-investigation/scripts/fetch_ofac_sdn.py`
//! @ a6d60ed (175 LOC). Upstream ships no dedicated test file; the contract
//! is the script itself: 12/6/5-column CSV shapes, `_strip_quotes` (+ the
//! `"-0-"` sentinel), type-map passthrough, the space-sensitive `--program`
//! filter bug, `"; "` program normalization, DOB/POB scrape from individual
//! remarks, address/alias joins, `QUOTE_MINIMAL` CSV with `\r\n`, parent-dir
//! creation, and the exact stdout wording.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use hermes_tools::osint_fetch_ofac_sdn::{
    build_rows, decode_latin1, escape_csv_field, extract_dob_pob, fetch_with_http,
    format_program_list, group_addresses, group_akas, host_of, is_valid_entity_type,
    map_csv_records, normalize_entity_type, parse_csv_records, program_matches, read_csv_mapped,
    rows_to_csv, strip_quotes, validate_entity_type, write_rows_csv, wrote_message, FetchParams,
    OfacFetchError, OfacHttp, ADD_COLS, ADD_URL, ALT_COLS, ALT_URL, COLUMNS, SDN_COLS, SDN_URL,
    VALID_ENTITY_TYPES,
};

fn map_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    let mut m = HashMap::new();
    for (k, v) in pairs {
        m.insert((*k).to_string(), (*v).to_string());
    }
    m
}

struct StubHttp {
    sdn: Vec<u8>,
    add: Vec<u8>,
    alt: Vec<u8>,
    fail_on: Option<String>,
}

impl OfacHttp for StubHttp {
    fn get_bytes(&self, url: &str) -> Result<Vec<u8>, OfacFetchError> {
        if self.fail_on.as_deref() == Some(url) {
            return Err(OfacFetchError::Transport("boom".to_string()));
        }
        if url == SDN_URL {
            Ok(self.sdn.clone())
        } else if url == ADD_URL {
            Ok(self.add.clone())
        } else if url == ALT_URL {
            Ok(self.alt.clone())
        } else {
            Err(OfacFetchError::Transport(format!("unexpected {url}")))
        }
    }
}

#[test]
fn constants_keep_upstream_shape() {
    assert_eq!(SDN_URL, "https://www.treasury.gov/ofac/downloads/sdn.csv");
    assert_eq!(ADD_URL, "https://www.treasury.gov/ofac/downloads/add.csv");
    assert_eq!(ALT_URL, "https://www.treasury.gov/ofac/downloads/alt.csv");
    assert_eq!(SDN_COLS.len(), 12);
    assert_eq!(SDN_COLS[0], "ent_num");
    assert_eq!(SDN_COLS[11], "remarks");
    assert_eq!(ADD_COLS.len(), 6);
    assert_eq!(ADD_COLS[2], "address");
    assert_eq!(ALT_COLS.len(), 5);
    assert_eq!(ALT_COLS[3], "alt_name");
    assert_eq!(
        COLUMNS,
        [
            "entity_id",
            "name",
            "entity_type",
            "program_list",
            "title",
            "nationalities",
            "aka_list",
            "addresses",
            "dob",
            "pob",
            "remarks",
            "last_updated",
        ]
    );
    assert_eq!(VALID_ENTITY_TYPES, ["individual", "entity", "vessel", "aircraft"]);
}

#[test]
fn strip_quotes_trims_unquotes_and_maps_sentinel() {
    assert_eq!(strip_quotes("  hello  "), "hello");
    assert_eq!(strip_quotes("\"hello\""), "hello");
    assert_eq!(strip_quotes("  \"hello\"  "), "hello");
    assert_eq!(strip_quotes("-0-"), "");
    assert_eq!(strip_quotes(" \"-0-\" "), "");
    assert_eq!(strip_quotes(""), "");
    assert_eq!(strip_quotes("\"\""), "");
    assert_eq!(strip_quotes("\""), "\"");
    // Inner doubled quotes are preserved (upstream only strips one outer pair).
    assert_eq!(strip_quotes("\"a\"\"b\""), "a\"\"b");
    // Inner spacing around the sentinel is kept (equality is exact).
    assert_eq!(strip_quotes("\" -0- \""), " -0- ");
}

#[test]
fn decode_latin1_maps_bytes_directly() {
    assert_eq!(decode_latin1(b"hello"), "hello");
    assert_eq!(decode_latin1(&[0x41, 0xE9]), "A\u{e9}");
    assert_eq!(decode_latin1(&[]), "");
}

#[test]
fn csv_parser_handles_quotes_commas_and_crlf() {
    let body = "a,\"b,c\",\"d\"\"e\"\r\nx,y,z\n";
    let rows = parse_csv_records(body);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0], vec!["a".to_string(), "b,c".to_string(), "d\"e".to_string()]);
    assert_eq!(rows[1], vec!["x".to_string(), "y".to_string(), "z".to_string()]);
    // Embedded newline inside quotes stays in the field.
    let body2 = "1,\"line1\nline2\",3\n";
    let rows2 = parse_csv_records(body2);
    assert_eq!(rows2.len(), 1);
    assert_eq!(rows2[0][1], "line1\nline2");
}

#[test]
fn map_pads_truncates_and_skips_empty() {
    let out = map_csv_records(vec![vec!["a".to_string()]], &["c1", "c2"]);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].get("c1").unwrap(), "a");
    assert_eq!(out[0].get("c2").unwrap(), "");
    let out2 = map_csv_records(vec![vec!["a".to_string(), "b".to_string(), "c".to_string()]], &["c1"]);
    assert_eq!(out2.len(), 1);
    assert_eq!(out2[0].len(), 1);
    assert_eq!(out2[0].get("c1").unwrap(), "a");
    let out3: Vec<HashMap<String, String>> = map_csv_records(vec![vec![]], &["c1"]);
    assert!(out3.is_empty());
}

#[test]
fn read_csv_mapped_parses_and_shapes() {
    let body = "1234,\"DOE, JOHN\",individual\n";
    let rows = read_csv_mapped(body, &SDN_COLS);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].get("ent_num").unwrap(), "1234");
    assert_eq!(rows[0].get("sdn_name").unwrap(), "DOE, JOHN");
    assert_eq!(rows[0].get("sdn_type").unwrap(), "individual");
    // Missing trailing columns pad to "".
    assert_eq!(rows[0].get("remarks").unwrap(), "");
    assert_eq!(rows[0].len(), 12);
}

#[test]
fn type_map_lowercases_known_and_passes_unknown_through() {
    assert_eq!(normalize_entity_type("Individual"), "individual");
    assert_eq!(normalize_entity_type("  ENTITY  "), "entity");
    assert_eq!(normalize_entity_type("\"Vessel\""), "vessel");
    assert_eq!(normalize_entity_type("AIRCRAFT"), "aircraft");
    assert_eq!(normalize_entity_type("XYZ"), "XYZ");
    assert_eq!(normalize_entity_type(""), "");
}

#[test]
fn program_filter_keeps_upstream_space_bug() {
    // No filter matches everything.
    assert!(program_matches("SDGT", None));
    assert!(program_matches("SDGT", Some("")));
    // Case-insensitive exact cell match.
    assert!(program_matches("SDGT", Some("sdgt")));
    assert!(program_matches("SDGT;SYRIA", Some("SYRIA")));
    // Bug: cells are not trimmed before comparison.
    assert!(!program_matches("SDGT; IRAN", Some("IRAN")));
    assert!(program_matches("SDGT; IRAN", Some(" IRAN")));
    assert!(!program_matches("", Some("SDGT")));
}

#[test]
fn program_list_normalizes_with_strip_and_drop() {
    assert_eq!(format_program_list("SDGT"), "SDGT");
    assert_eq!(format_program_list("SDGT; IRAN "), "SDGT; IRAN");
    assert_eq!(format_program_list("SDGT;; ;SYRIA;"), "SDGT; SYRIA");
    assert_eq!(format_program_list(""), "");
}

#[test]
fn dob_pob_scrape_matches_upstream() {
    let (dob, pob) = extract_dob_pob("individual", "DOB 01 Jan 1970; POB Havana, Cuba");
    assert_eq!(dob, "01 Jan 1970");
    assert_eq!(pob, "Havana, Cuba");
    // Non-individuals never scrape, even with DOB text.
    assert_eq!(extract_dob_pob("entity", "DOB 01 Jan 1970"), (String::new(), String::new()));
    // Bare markers with no value yield "".
    assert_eq!(extract_dob_pob("individual", "DOB; POB"), (String::new(), String::new()));
    // Last chunk wins; POB-only works.
    let (dob2, pob2) = extract_dob_pob("individual", "DOB 1960; DOB 1970; POB Paris");
    assert_eq!(dob2, "1970");
    assert_eq!(pob2, "Paris");
    // Case-insensitive markers, values keep original case.
    let (dob3, _) = extract_dob_pob("individual", "dob 12 Mar 1980");
    assert_eq!(dob3, "12 Mar 1980");
    // Empty remarks yield empties.
    assert_eq!(extract_dob_pob("individual", ""), (String::new(), String::new()));
}

#[test]
fn address_grouping_joins_nonempty_parts() {
    let adds = vec![
        map_of(&[
            ("ent_num", "1"),
            ("address", "123 Main St"),
            ("city_state_zip", "Havana"),
            ("country", "Cuba"),
        ]),
        map_of(&[("ent_num", "1"), ("address", "-0-"), ("city_state_zip", ""), ("country", "")]),
        map_of(&[("ent_num", "2"), ("address", ""), ("city_state_zip", ""), ("country", "")]),
    ];
    let grouped = group_addresses(&adds);
    assert_eq!(grouped.get("1").unwrap(), &vec!["123 Main St, Havana, Cuba".to_string()]);
    assert!(!grouped.contains_key("2"));
}

#[test]
fn aka_grouping_keeps_order_and_drops_empties() {
    let akas = vec![
        map_of(&[("ent_num", "1"), ("alt_name", "JOHN DOE")]),
        map_of(&[("ent_num", "1"), ("alt_name", "-0-")]),
        map_of(&[("ent_num", "1"), ("alt_name", "J. DOE")]),
    ];
    let grouped = group_akas(&akas);
    assert_eq!(
        grouped.get("1").unwrap(),
        &vec!["JOHN DOE".to_string(), "J. DOE".to_string()]
    );
}

#[test]
fn build_rows_joins_filters_and_extracts() {
    let sdn = vec![
        map_of(&[
            ("ent_num", "1"),
            ("sdn_name", "DOE, JOHN"),
            ("sdn_type", "individual"),
            ("program", "SDGT"),
            ("title", "Mr"),
            ("remarks", "DOB 01 Jan 1970; POB Havana, Cuba"),
        ]),
        map_of(&[
            ("ent_num", "2"),
            ("sdn_name", "ACME"),
            ("sdn_type", "entity"),
            ("program", "SYRIA"),
            ("remarks", ""),
        ]),
        map_of(&[("ent_num", ""), ("sdn_name", "BLANK"), ("sdn_type", "entity")]),
    ];
    let adds = vec![map_of(&[
        ("ent_num", "1"),
        ("address", "123 Main St"),
        ("city_state_zip", "Havana"),
        ("country", "Cuba"),
    ])];
    let akas = vec![map_of(&[("ent_num", "1"), ("alt_name", "JOHN DOE")])];
    // No filters: blank ent_num skipped, joins applied.
    let rows = build_rows(&sdn, &adds, &akas, None, None);
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].entity_id, "1");
    assert_eq!(rows[0].name, "DOE, JOHN");
    assert_eq!(rows[0].entity_type, "individual");
    assert_eq!(rows[0].program_list, "SDGT");
    assert_eq!(rows[0].title, "Mr");
    assert_eq!(rows[0].nationalities, "");
    assert_eq!(rows[0].aka_list, "JOHN DOE");
    assert_eq!(rows[0].addresses, "123 Main St, Havana, Cuba");
    assert_eq!(rows[0].dob, "01 Jan 1970");
    assert_eq!(rows[0].pob, "Havana, Cuba");
    assert_eq!(rows[0].remarks, "DOB 01 Jan 1970; POB Havana, Cuba");
    assert_eq!(rows[0].last_updated, "");
    assert_eq!(rows[1].entity_id, "2");
    assert_eq!(rows[1].dob, "");
    // Entity-type filter.
    let rows_e = build_rows(&sdn, &adds, &akas, None, Some("entity"));
    assert_eq!(rows_e.len(), 1);
    assert_eq!(rows_e[0].entity_id, "2");
    // Program filter.
    let rows_p = build_rows(&sdn, &adds, &akas, Some("SYRIA"), None);
    assert_eq!(rows_p.len(), 1);
    assert_eq!(rows_p[0].entity_id, "2");
    let rows_none = build_rows(&sdn, &adds, &akas, Some("IRAN"), None);
    assert!(rows_none.is_empty());
}

#[test]
fn csv_output_uses_minimal_quoting_and_crlf() {
    assert_eq!(escape_csv_field("plain"), "plain");
    assert_eq!(escape_csv_field("a,b"), "\"a,b\"");
    assert_eq!(escape_csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    let rows = build_rows(
        &[map_of(&[("ent_num", "1"), ("sdn_name", "A, B"), ("sdn_type", "entity")])],
        &[],
        &[],
        None,
        None,
    );
    let text = rows_to_csv(&rows);
    assert!(text.starts_with("entity_id,name,entity_type,program_list,title,nationalities,aka_list,addresses,dob,pob,remarks,last_updated\r\n"));
    assert!(text.ends_with("\r\n"));
    assert!(text.contains("1,\"A, B\",entity,,,,,,,,,\r\n"));
    // Header-only when empty.
    let header = rows_to_csv(&[]);
    assert_eq!(
        header,
        "entity_id,name,entity_type,program_list,title,nationalities,aka_list,addresses,dob,pob,remarks,last_updated\r\n"
    );
}

#[test]
fn write_creates_parents_and_writes_header() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out: PathBuf = dir.path().join("nested").join("sdn.csv");
    let rows = build_rows(
        &[map_of(&[("ent_num", "9"), ("sdn_name", "X")])],
        &[],
        &[],
        None,
        None,
    );
    write_rows_csv(&out, &rows).expect("write");
    let text = std::fs::read_to_string(&out).expect("read");
    assert!(text.contains("entity_id,"));
    assert!(text.contains(",X,"));
}

#[test]
fn messages_and_validation_keep_wording() {
    assert_eq!(
        wrote_message(2, Path::new("out.csv")),
        "Wrote 2 OFAC SDN rows to out.csv"
    );
    assert_eq!(wrote_message(0, Path::new("x/y.csv")), "Wrote 0 OFAC SDN rows to x/y.csv");
    assert!(is_valid_entity_type("individual"));
    assert!(is_valid_entity_type("vessel"));
    assert!(!is_valid_entity_type("person"));
    assert!(!is_valid_entity_type(""));
    assert!(validate_entity_type(None).is_ok());
    assert!(validate_entity_type(Some("")).is_ok());
    assert!(validate_entity_type(Some("entity")).is_ok());
    assert!(validate_entity_type(Some("nope")).is_err());
    assert_eq!(host_of("https://www.treasury.gov/ofac/downloads/sdn.csv"), "www.treasury.gov");
}

#[test]
fn fetch_with_stub_writes_joined_csv() {
    let sdn_clean = "1234,\"DOE, JOHN\",individual,SDGT,,,,,,,,\"DOB 01 Jan 1970; POB Havana, Cuba\"\n5678,ACME,entity,SYRIA,,,,,,,,\"\"\n";
    let add_clean = "1234,1,123 Main St,Havana,Cuba,\n";
    let alt_clean = "1234,1,a.k.a.,JOHN DOE,\n";
    let http = StubHttp {
        sdn: sdn_clean.as_bytes().to_vec(),
        add: add_clean.as_bytes().to_vec(),
        alt: alt_clean.as_bytes().to_vec(),
        fail_on: None,
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("sdn.csv");
    let params = FetchParams { program: None, entity_type: None };
    let n = fetch_with_http(&params, &out, &http).expect("fetch");
    assert_eq!(n, 2);
    let text = std::fs::read_to_string(&out).expect("read");
    assert!(text.starts_with("entity_id,"));
    assert!(text.contains("\"DOE, JOHN\""));
    assert!(text.contains("123 Main St, Havana, Cuba"));
    assert!(text.contains("JOHN DOE"));
    assert!(text.contains("01 Jan 1970"));
    // Program filter narrows to one row.
    let out2 = dir.path().join("sdn2.csv");
    let params2 = FetchParams { program: Some("SYRIA".to_string()), entity_type: None };
    let n2 = fetch_with_http(&params2, &out2, &http).expect("fetch filtered");
    assert_eq!(n2, 1);
    let text2 = std::fs::read_to_string(&out2).expect("read2");
    assert!(text2.contains("ACME"));
    assert!(!text2.contains("DOE"));
}

#[test]
fn fetch_rejects_bad_entity_type_without_network() {
    let http = StubHttp { sdn: vec![], add: vec![], alt: vec![], fail_on: None };
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("sdn.csv");
    let params = FetchParams { program: None, entity_type: Some("nope".to_string()) };
    let err = fetch_with_http(&params, &out, &http).expect_err("must reject");
    assert!(err.to_string().contains("invalid entity type"));
}

#[test]
fn fetch_transport_error_propagates() {
    let http = StubHttp {
        sdn: vec![],
        add: vec![],
        alt: vec![],
        fail_on: Some(SDN_URL.to_string()),
    };
    let dir = tempfile::tempdir().expect("tempdir");
    let out = dir.path().join("sdn.csv");
    let params = FetchParams { program: None, entity_type: None };
    let err = fetch_with_http(&params, &out, &http).expect_err("must fail");
    assert!(err.to_string().contains("boom"));
}
