//! Checks the list of temporary exceptions from the architecture rules (ADR 0021).
//! Whether an exception is still needed is checked by the test of its rule.

mod exceptions;

use exceptions::{Exception, LIST, parse};
use madrguard_core::CalendarDate;

/// The exceptions whose review date is today or in the past, as in rule MG207.
fn expired(exceptions: &[Exception], today: CalendarDate) -> Vec<String> {
    let expired = exceptions.iter().filter(|entry| entry.review_date <= today);
    let expired = expired.map(|entry| {
        let (file, place) = &entry.place;
        format!(
            "the exception for `{file}: {place}` has expired on {} (issue #{}); correct the code \
             and remove the entry from {LIST}, or ask the maintainer for a new date",
            entry.review_date, entry.issue
        )
    });
    expired.collect()
}

#[test]
fn every_exception_is_complete() {
    if let Err(failures) = parse(include_str!("exceptions/list.toml")) {
        panic!("\n{}\n", failures.join("\n"));
    }
}

/// Depends on the date, so it must not fail a release or a pull request. Only
/// `.github/workflows/architecture-exceptions.yml` runs it, on `main`.
#[test]
#[ignore = "needs the current date in ARCHITECTURE_TODAY"]
fn no_exception_has_expired() {
    let today = std::env::var("ARCHITECTURE_TODAY").expect("ARCHITECTURE_TODAY=YYYY-MM-DD");
    let today = today.parse().expect("ARCHITECTURE_TODAY=YYYY-MM-DD");
    let exceptions = parse(include_str!("exceptions/list.toml")).expect("complete entries");
    let failures = expired(&exceptions, today);
    assert!(failures.is_empty(), "\n{}\n", failures.join("\n"));
}

const VALID: &str = r#"
    [[exception]]
    rule = "module_rules"
    place = "crates/madrguard-core/src/source.rs: crate::config::Config"
    reason = "until the library is corrected"
    issue = 58
    review-date = "2028-02-29"
"#;

#[test]
fn a_complete_exception_is_valid_until_its_review_date() {
    let exceptions = parse(VALID).expect("complete");
    let expired = |today: &str| expired(&exceptions, today.parse().expect("date"));
    assert_eq!(expired("2028-02-28"), [""; 0]);
    for today in ["2028-02-29", "2028-03-01"] {
        let failures = expired(today);
        assert_eq!(failures.len(), 1);
        assert!(failures[0].contains("source.rs: crate::config::Config"));
        assert!(failures[0].contains("expired on 2028-02-29 (issue #58)"));
    }
}

#[test]
fn incomplete_exceptions_fail() {
    for (line, replacement, problem) in [
        ("rule = \"module_rules\"", "", "`rule`"),
        ("\"module_rules\"", "\"modules\"", "`rule`"),
        ("source.rs: crate", "source.rs crate", "`place`"),
        ("\"until the library is corrected\"", "\" \"", "`reason`"),
        ("issue = 58", "", "`issue`"),
        ("issue = 58", "issue = 0", "`issue`"),
        ("review-date = \"2028-02-29\"", "", "`review-date`"),
        ("2028-02-29", "2027-02-29", "`review-date`"),
        ("2028-02-29", "29.02.2028", "`review-date`"),
        ("review-date", "review_date", "unknown key `review_date`"),
        ("[[exception]]", "[exception]", "begins with [[exception]]"),
        ("[[exception]]", "[[exceptions]]", "unknown key"),
        ("issue = 58", "issue = #58", "TOML"),
    ] {
        assert!(VALID.contains(line), "{line}");
        let failures = parse(&VALID.replace(line, replacement)).expect_err(replacement);
        assert_eq!(failures.len(), 1, "{failures:#?}");
        assert!(failures[0].contains(problem), "{problem}: {}", failures[0]);
    }
    let failures = parse(&VALID.repeat(2)).expect_err("twice");
    assert!(failures[0].contains("two entries"), "{failures:#?}");
}
