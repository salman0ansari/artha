//! Invented LTP records only. Do not read credentials or execute requests.
#![cfg(feature = "upstox")]

use artha_sources::{Error, LtpRequest, LtpSnapshot, parse_upstox_ltp};

const FIXTURE: &str = include_str!("fixtures/synthetic-ltp.json");
const FIRST: &str = "NSE_EQ|INZ000000001";
const SECOND: &str = "BSE_EQ|INZ000000002";
const THIRD: &str = "NSE_EQ|INZ000000003";
const FOURTH: &str = "BSE_EQ|INZ000000004";

fn request(keys: &[&str]) -> LtpRequest {
    LtpRequest::new(&keys.iter().map(|s| s.to_string()).collect::<Vec<_>>()).unwrap()
}

fn quote(token: &str) -> String {
    format!(
        r#"{{"instrument_token":"{token}","last_price":111.01,"ltq":2,"volume":700,"cp":110.91}}"#
    )
}

fn response(data: &str) -> String {
    format!(r#"{{"status":"success","data":{{{data}}}}}"#)
}

fn parse(raw: &str) -> Result<LtpSnapshot, Error> {
    parse_upstox_ltp(raw.as_bytes(), &request(&[FIRST, SECOND]))
}

#[test]
fn maps_by_instrument_token_and_reports_every_omission_in_request_order() {
    let input = request(&[THIRD, FIRST, FOURTH, SECOND]);
    let result = parse_upstox_ltp(FIXTURE.as_bytes(), &input).unwrap();
    assert_eq!(result.missing_keys, [THIRD, FOURTH]);
    assert_eq!(result.rows.len(), 2);
    let a = &result.rows[0];
    assert_eq!(
        (
            a.instrument_key.as_str(),
            a.last_price_paise,
            a.previous_close_paise
        ),
        (FIRST, 10125, 10000)
    );
    assert_eq!((a.last_quantity, a.volume), (10, 250));
    let b = &result.rows[1];
    assert_eq!(
        (
            b.instrument_key.as_str(),
            b.last_price_paise,
            b.previous_close_paise
        ),
        (SECOND, 9990, 10025)
    );
    assert_eq!((b.last_quantity, b.volume), (7, 720));
    let missing = parse(&response("")).unwrap();
    assert!(missing.rows.is_empty());
    assert_eq!(missing.missing_keys, [FIRST, SECOND]);

    // Neither a timestamp, a session state nor a derived market symbol is in
    // this contract. Untrusted server notes and map labels must not leak.
    let decorated = FIXTURE
        .replace("SYNTHETIC_ONE", "private-label")
        .replace(r#""status":"#, r#""note":"private-body","status":"#)
        .replace(
            r#""ltq": 10"#,
            r#""ltq": 10,"session":"unknown","token":"private-field""#,
        );
    let output = serde_json::to_value(parse(&decorated).unwrap()).unwrap();
    assert_eq!(output.as_object().unwrap().len(), 2);
    assert_eq!(output["rows"][0].as_object().unwrap().len(), 5);
    assert_eq!(output["rows"][0]["instrument_key"], FIRST);
    assert!(!output.to_string().contains("private"));
}

#[test]
fn require_one_to_five_hundred_unique_exact_equity_keys() {
    assert_eq!(LtpRequest::new(&[]), Err(Error::LtpRequest));
    assert_eq!(
        LtpRequest::new(&[FIRST.into(), FIRST.into()]),
        Err(Error::LtpRequest)
    );
    for key in [
        "",
        "NSE:ALPHA",
        "NSE_EQ|INZ00000000",
        "NSE_EQ|INZ00000000Z",
        "NSE_EQ|USZ000000001",
        "BSE_EQ|inz000000001",
        "NYSE_EQ|INZ000000001",
        "NSE_FO|1234",
        "NSE_INDEX|India VIX",
        "nse_eq|INZ000000001",
        "NSE_EQ%7CINZ000000001",
        "NSE_EQ|INZ000000001,XXX",
        "NSE_EQ|INZ0000/0001",
        "NSE_EQ|INZ000000001?token=secret",
        "NSE_EQ|INZ000000001\n",
        " NSE_EQ|INZ000000001",
    ] {
        let err = LtpRequest::new(&[key.into()]).unwrap_err();
        assert_eq!(err, Error::LtpRequest);
        assert!(!err.to_string().contains("secret"));
    }
    // A shared ISIN across venues still denotes two independent instruments.
    let both = [FIRST.to_owned(), FIRST.replace("NSE", "BSE")];
    assert!(LtpRequest::new(&both).is_ok());
    let keys: Vec<_> = (0..501).map(|i| format!("NSE_EQ|INZ{i:09}")).collect();
    assert_eq!(LtpRequest::new(&keys), Err(Error::LtpRequest));
    let max = LtpRequest::new(&keys[..500]).unwrap();
    let make_batch = |n| {
        response(
            &(0..n)
                .rev()
                .map(|i: usize| format!(r#""display{i}":{}"#, quote(&keys[i])))
                .collect::<Vec<_>>()
                .join(","),
        )
    };
    let quotes = parse_upstox_ltp(make_batch(500).as_bytes(), &max).unwrap();
    assert_eq!(quotes.rows.len(), 500);
    assert_eq!(quotes.rows[0].instrument_key, keys[0]);
    assert_eq!(quotes.rows[499].instrument_key, keys[499]);
    assert!(quotes.missing_keys.is_empty());
    assert_eq!(
        parse_upstox_ltp(make_batch(501).as_bytes(), &max),
        Err(Error::Response)
    );
}

#[test]
fn reject_duplicate_json_labels_tokens_extra_instruments_and_malformed_envelopes() {
    let a = quote(FIRST);
    let b = quote(SECOND);
    for data in [
        format!(r#""X":{a},"X":{b}"#),
        format!(r#""X":{a},"\u0058":{b}"#),
        format!(r#""X":{a},"Y":{a}"#),
        format!(r#""X":{a},"Y":{}"#, quote(THIRD)),
        format!(r#""X":{a},"Y":{}"#, quote("INJECTED-private")),
        format!(r#""":{a}"#),
        format!(r#""X":{a},"Y":null"#),
        format!(r#""X":{a},"Y":["{SECOND}",101.25,1,10,99]"#),
        format!(
            r#""X":{}"#,
            a.replace(r#""volume":700"#, r#""volume":700,"volume":500"#)
        ),
    ] {
        assert_eq!(parse(&response(&data)), Err(Error::Response));
    }
    for raw in [
        "",
        "{}",
        "null",
        "[]",
        r#"["success",{}]"#,
        r#"{"status":"success","data":[]}"#,
        r#"{"status":"success","data":{},"data":{}}"#,
        r#"{"status":"success","status":"success","data":{}}"#,
        r#"{"status":"error","data":{},"message":"private-provider-text"}"#,
        r#"{"status":"success","data":{}} trailing"#,
    ] {
        let err = parse(raw).unwrap_err();
        assert_eq!(err, Error::Response);
        assert!(!format!("{err:?} {err}").contains("private"));
    }
    assert_eq!(
        parse_upstox_ltp(&vec![b' '; 512 * 1024 + 1], &request(&[FIRST])),
        Err(Error::TooLarge)
    );
}

#[test]
fn no_rounding_or_coercion_from_malformed_quote_fields() {
    let large = FIXTURE
        .replace("101.25", "92233720368547758.07")
        .replace("100.25", "90071992547409.93")
        .replace(r#""ltq": 7"#, r#""ltq": 0"#)
        .replace(r#""volume": 720"#, r#""volume": 0"#);
    let result = parse(&large).unwrap();
    assert_eq!(result.rows[0].last_price_paise, i64::MAX);
    assert_eq!(result.rows[1].previous_close_paise, 9_007_199_254_740_993);
    assert_eq!(
        (result.rows[1].last_quantity, result.rows[1].volume),
        (0, 0)
    );
    for (before, after) in [
        ("101.25", "0"),
        ("101.25", "101.251"),
        ("101.25", "1.0125e2"),
        ("101.25", "92233720368547758.08"),
        ("101.25", "null"),
        ("101.25", r#""101.25""#),
        ("100.25", "0"),
        ("100.25", "-1"),
        ("100.25", "100.001"),
        (r#""ltq": 7"#, r#""ltq": -7"#),
        (r#""ltq": 7"#, r#""ltq": 7.0"#),
        (r#""volume": 720"#, r#""volume": 18446744073709551616"#),
        (r#""volume": 720"#, r#""volume": "720""#),
        (r#""cp": 100"#, r#""previous": 100"#),
        ("instrument_token", "instrument_key"),
    ] {
        assert_eq!(
            parse(&FIXTURE.replacen(before, after, 1)),
            Err(Error::Response),
            "{before} -> {after}"
        );
    }
}
