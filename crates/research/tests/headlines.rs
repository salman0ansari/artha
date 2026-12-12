use artha_research::{HeadlineIndex, MAX_HEADLINE_LIMIT, headlines};
use std::io::Write;
use tempfile::NamedTempFile;

const SAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/headlines.csv");
const HEADER: &str = "instrument,published_at_utc,issuer,publisher,headline,link";
const ROW: &str = "NSE:ABC,2024-02-29T18:29:59.999Z,ABC,Wire,Notice,https://example.com/a";

fn parse(rows: &str) -> anyhow::Result<HeadlineIndex> {
    HeadlineIndex::from_csv(&format!("\u{feff}{HEADER}\r\n{rows}\r\n"))
}

#[test]
fn exact_instant_changes_the_same_day_result_without_rounding() {
    let utc = headlines(SAMPLE, " nse:alpha ", "2025-08-15T09:00:00Z", 0, 1).unwrap();
    assert_eq!(utc.instrument, "NSE:ALPHA");
    assert_eq!(utc.total, 5);
    assert_eq!(utc.rows[0].published_at_ist, "2025-08-15T14:30:00+05:30");
    assert_eq!(utc.rows[0].published_at_utc, utc.as_of_utc);
    assert_eq!(utc.next_offset, Some(1));
    let index = HeadlineIndex::load(SAMPLE).unwrap();
    let ist = index
        .page("NSE:ALPHA", "2025-08-15T14:30:00+05:30", 0, 1)
        .unwrap();
    assert_eq!(utc, ist);
    let second = index
        .page("NSE:ALPHA", "2025-08-15T09:00:00.125Z", 0, 2)
        .unwrap();
    assert_eq!(second.total, 6);
    assert_eq!(
        second.rows[0].published_at_ist,
        "2025-08-15T14:30:00.125+05:30"
    );
    assert_eq!(second.rows[1], utc.rows[0]);
    assert!(second.rows[0].headline.contains("2, 3"));
    let json = serde_json::to_value(second).unwrap();
    assert_eq!(json["rows"][0].as_object().unwrap().len(), 7);
    assert_eq!(json["rows"][0]["publisher"], "Synthetic wire");
    assert_eq!(json["rows"][0]["issuer"], "Alpha");
    assert_eq!(
        json["rows"][0]["link"],
        "https://example.com/alpha/maintenance"
    );
}

#[test]
fn indian_midnight_changes_the_visible_day_on_a_leap_day() {
    let midnight = ROW.replace("18:29:59.999", "18:30:00").replace("/a", "/b");
    let index = parse(&format!("{ROW}\n{midnight}")).unwrap();
    let prior = index.page("NSE:ABC", "2024-02-29", 0, 100).unwrap();
    assert_eq!(prior.as_of_utc, "2024-02-29T18:29:59.999Z");
    assert_eq!(prior.total, 1);
    assert_eq!(
        prior.rows[0].published_at_ist,
        "2024-02-29T23:59:59.999+05:30"
    );
    let after = index
        .page("NSE:ABC", "2024-03-01T00:00:00+05:30", 0, 2)
        .unwrap();
    assert_eq!(after.total, 2);
    assert_eq!(after.rows[0].published_at_ist, "2024-03-01T00:00:00+05:30");
    assert_eq!(
        index
            .page("NSE:ABC", "2024-02-29T18:29:59.998Z", 0, 1)
            .unwrap()
            .total,
        0
    );
}

#[test]
fn exact_exchange_and_symbol_only_even_for_shared_links_and_similar_tickers() {
    let bse = ROW.replace("NSE:ABC", "BSE:900001");
    let suffix = ROW.replace("NSE:ABC", "NSE:ABC-EQ");
    let index = parse(&format!("{ROW}\n{bse}\n{suffix}")).unwrap();
    for symbol in ["NSE:ABC", "BSE:900001", "NSE:ABC-EQ"] {
        let result = index.page(symbol, "2025-01-01", 0, 5).unwrap();
        assert_eq!(result.total, 1);
        assert_eq!(result.rows[0].instrument, symbol);
    }
    for symbol in ["NSE:AB", "NSE:900001", "BSE:900002"] {
        assert_eq!(index.page(symbol, "2025-01-01", 0, 5).unwrap().total, 0);
    }
}

#[test]
fn tie_break_pagination_and_deduplication_are_independent_of_input_order() {
    let b = ROW.replace("/a", "/b");
    let c = ROW.replace("/a", "/c");
    let duplicate = ROW.replace("example.com", "EXAMPLE.COM:443");
    let index = parse(&format!("{b}\n{c}\n{ROW}\n{duplicate}")).unwrap();
    let first = index.page("NSE:ABC", "2024-02-29", 0, 2).unwrap();
    let second = index
        .page("NSE:ABC", "2024-02-29", first.next_offset.unwrap(), 2)
        .unwrap();
    assert_eq!(first.total, 3);
    assert_eq!(first.rows.len(), 2);
    assert!(first.rows[0].link.ends_with("/a"));
    assert!(first.rows[1].link.ends_with("/b"));
    assert!(second.rows[0].link.ends_with("/c"));
    assert_eq!(second.next_offset, None);
    let reordered = parse(&format!("{ROW}\n{b}\n{c}")).unwrap();
    assert_eq!(
        reordered.page("NSE:ABC", "2024-02-29", 0, 2).unwrap(),
        first
    );
    assert_eq!(
        reordered.page("NSE:ABC", "2024-02-29", 2, 2).unwrap(),
        second
    );
    let beyond = index
        .page("NSE:ABC", "2024-02-29", usize::MAX, 100)
        .unwrap();
    assert!(beyond.rows.is_empty());
    assert_eq!(beyond.total, 3);
    assert_eq!(beyond.next_offset, None);
}

#[test]
fn conflicting_metadata_or_invalid_hidden_rows_fail_the_entire_file() {
    for other in [
        ROW.replace("Notice", "Rewritten"),
        ROW.replace("18:29:59.999", "18:30:00"),
        ROW.replace("Wire", "Other"),
        ROW.replace(",ABC,", ",Other,"),
        ROW.replace("NSE:ABC", "nse:abc"),
        ROW.replace("NSE:ABC", "BSE:000001"),
        ROW.replace("NSE:ABC", "ABC"),
        ROW.replace("2024-", "2025-"),
        ROW.replace("Z,", "+05:30,"),
        ROW.replace("18:29:59.999", "18:29:60"),
        ROW.replace("18:29:59.999", "18:29:59.9999"),
        ROW.replace("18:29:59.999", "24:00:00"),
        ROW.replace("2024-02-29T18:29:59.999", "9999-12-31T18:30:00"),
        ROW.replace("Wire", ""),
        ROW.replace("Notice", "  "),
        ROW.replace("Notice", &"x".repeat(257)),
        ROW.replace("Notice", "a\u{202e}b"),
        ROW.replace("Notice", "a\u{2028}b"),
        ROW.replace("Notice", "a\u{1b}b"),
        ROW.replace("Notice", "Headline,body"),
        ROW.replace("Notice", &"x".repeat(4096)),
        String::new(),
    ] {
        let error = parse(&format!("{ROW}\n{other}")).unwrap_err();
        assert_eq!(error.to_string(), "research CSV line 3");
    }
}

#[test]
fn public_https_syntax_only_and_never_echo_credentials_in_diagnostics() {
    for link in [
        "",
        "javascript:alert(1)",
        "data:text/plain,x",
        "file:///tmp/test",
        "http://example.com",
        "//example.com",
        "https:///example.com",
        "https://example",
        "https://localhost",
        "https://x.localhost",
        "https://office.local",
        "https://tenant.internal",
        "https://192.168.0.1",
        "https://127.1/",
        "https://0x7f000001/",
        "https://[::1]/",
        "https://user:PRIVATE@example.com",
        "https://@example.com",
        "https://example.com:8443/",
        "https://example.com\\@evil.com",
        "https://x..com",
        "https://-x.com/",
        "https://a_b.com/",
        "https://%65xample.com",
        "https://example.com/a b",
        "https://example.com/a%0d%0a",
        "https://example.com/%",
        "https://example.com/#access_token=PRIVATE",
        "https://example.com/?api_key=PRIVATE",
        "https://example.com/?%74oken=PRIVATE",
        "https://example.com/?X-Amz-Signature=PRIVATE",
        &format!("https://example.com/{}", "x".repeat(2048)),
    ] {
        let error = parse(&ROW.replace("https://example.com/a", link)).expect_err(link);
        assert!(!format!("{error:#}").contains("PRIVATE"));
    }
    let row = ROW
        .replace("Notice", "\"सूचना, \"\"नई\"\"\"")
        .replace("example.com/a", "EXAMPLE.COM:443/a%20b?id=4&lang=hi");
    let page = parse(&row)
        .unwrap()
        .page("NSE:ABC", "2024-02-29", 0, 1)
        .unwrap();
    assert_eq!(page.rows[0].headline, "सूचना, \"नई\"");
    assert_eq!(page.rows[0].link, "https://example.com/a%20b?id=4&lang=hi");
}

#[test]
fn malformed_queries_and_files_do_not_masquerade_as_empty_results() {
    let index = parse(ROW).unwrap();
    for cutoff in [
        "",
        "2025-02-29",
        "2024-02-29 12:00:00Z",
        "2024-02-29T09:00:00",
        "2024-02-29T09:00:00+01:00",
        "2024-02-29T09:00:00.1234Z",
        "2024-02-29T09:00:60Z",
        "0001-01-01T00:00:00+05:30",
        "2024-02-29T00:00:0हZ",
    ] {
        assert!(index.page("NSE:ABC", cutoff, 0, 1).is_err(), "{cutoff}");
    }
    assert!(index.page("ABC", "2024-02-29", 0, 1).is_err());
    for limit in [0, MAX_HEADLINE_LIMIT + 1, usize::MAX] {
        assert!(index.page("NSE:ABC", "2024-02-29", 0, limit).is_err());
    }
    assert!(HeadlineIndex::from_csv(HEADER).is_err());
    assert!(HeadlineIndex::from_csv(&"x".repeat(8 * 1024 * 1024 + 1)).is_err());
    assert!(HeadlineIndex::load(".").is_err());
    let mut csv = NamedTempFile::new().unwrap();
    csv.write_all(&[0xff]).unwrap();
    assert!(HeadlineIndex::load(csv.path()).is_err());
    csv.as_file().set_len(8 * 1024 * 1024 + 1).unwrap();
    assert!(
        HeadlineIndex::load(csv.path())
            .unwrap_err()
            .to_string()
            .contains("8 MiB")
    );
    #[cfg(unix)]
    {
        let tmp = tempfile::tempdir().unwrap();
        let link = tmp.path().join("news.csv");
        std::os::unix::fs::symlink(SAMPLE, &link).unwrap();
        assert!(HeadlineIndex::load(link).is_err());
    }
}
