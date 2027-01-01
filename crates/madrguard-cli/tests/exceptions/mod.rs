//! Reads `list.toml`, the temporary exceptions from the architecture rules (ADR
//! 0021). The test of each rule applies them, and fails if one is not needed.

// Each test that contains this module uses only a part of it.
#![allow(dead_code)]

use std::collections::BTreeSet;

use madrguard_core::CalendarDate;
use toml::{Table, Value};

pub const LIST: &str = "crates/madrguard-cli/tests/exceptions/list.toml";

const RULES: &[&str] = &["dependencies", "forbidden_apis", "module_rules"];
const KEYS: &[&str] = &["issue", "place", "reason", "review-date", "rule"];

#[derive(Debug)]
pub struct Exception {
    pub rule: String,
    /// The file, and the place in it, in the form that `list.toml` describes.
    pub place: (String, String),
    pub issue: i64,
    pub review_date: CalendarDate,
}

/// The entries of a list, or everything that is missing or wrong in it.
pub fn parse(list: &str) -> Result<Vec<Exception>, Vec<String>> {
    let list: Table = list.parse().map_err(|e| vec![format!("{LIST}: {e}")])?;
    let mut failures = Vec::new();
    for key in list.keys().filter(|key| *key != "exception") {
        failures.push(format!("{LIST}: unknown key `{key}`"));
    }
    let entries = match list.get("exception") {
        None => &Vec::new(),
        Some(Value::Array(entries)) => entries,
        Some(_) => {
            failures.push(format!("{LIST}: an entry begins with [[exception]]"));
            &Vec::new()
        }
    };
    let mut exceptions = Vec::new();
    let mut places = BTreeSet::new();
    for (entry, number) in entries.iter().zip(1..) {
        match parse_entry(entry) {
            Ok(entry) if !places.insert((entry.rule.clone(), entry.place.clone())) => {
                failures.push(format!("{LIST}, entry {number}: the place has two entries"));
            }
            Ok(entry) => exceptions.push(entry),
            Err(problems) => failures.push(format!(
                "{LIST}, entry {number} is incomplete: {}",
                problems.join(", ")
            )),
        }
    }
    if failures.is_empty() {
        Ok(exceptions)
    } else {
        Err(failures)
    }
}

fn parse_entry(entry: &Value) -> Result<Exception, Vec<String>> {
    let text = |key: &str| {
        let value = entry.get(key).and_then(Value::as_str);
        value.unwrap_or_default().trim().to_owned()
    };
    let rule = text("rule");
    let place = text("place");
    let place = place.split_once(": ").unwrap_or_default();
    let issue = entry.get("issue").and_then(Value::as_integer);
    let review_date = text("review-date").parse();
    let mut problems = Vec::new();
    if !RULES.contains(&rule.as_str()) {
        problems.push(format!("`rule` is none of {}", RULES.join(", ")));
    }
    if place.0.is_empty() || place.1.is_empty() {
        problems.push("`place` is not `<file>: <place in it>`".to_owned());
    }
    if text("reason").is_empty() {
        problems.push("`reason` is missing".to_owned());
    }
    if issue.is_none_or(|issue| issue < 1) {
        problems.push("`issue` is not the number of an issue".to_owned());
    }
    if review_date.is_err() {
        problems.push("`review-date` is not a day in the form \"YYYY-MM-DD\"".to_owned());
    }
    let keys = entry.as_table().into_iter().flat_map(Table::keys);
    for key in keys.filter(|key| !KEYS.contains(&key.as_str())) {
        problems.push(format!("unknown key `{key}`"));
    }
    match (issue, review_date) {
        (Some(issue), Ok(review_date)) if problems.is_empty() => Ok(Exception {
            rule,
            place: (place.0.to_owned(), place.1.to_owned()),
            issue,
            review_date,
        }),
        _ => Err(problems),
    }
}

/// The places of all entries for a rule.
pub fn places(rule: &str) -> Vec<(String, String)> {
    let exceptions = parse(include_str!("list.toml"));
    let exceptions = exceptions.unwrap_or_else(|failures| panic!("\n{}\n", failures.join("\n")));
    let exceptions = exceptions.into_iter().filter(|entry| entry.rule == rule);
    exceptions.map(|entry| entry.place).collect()
}

/// A failure for each exception without which the check of its rule, which gets the
/// places to except, finds nothing more.
pub fn unused(
    places: &[(String, String)],
    check: impl Fn(&[(String, String)]) -> Vec<String>,
) -> Vec<String> {
    let failures = check(places);
    let unused = places.iter().enumerate().filter(|(index, _)| {
        let others = [&places[..*index], &places[index + 1..]].concat();
        check(&others).iter().all(|found| failures.contains(found))
    });
    unused.map(|(_, place)| show_unused(place)).collect()
}

pub fn show_unused((file, place): &(String, String)) -> String {
    format!(
        "the exception for `{file}: {place}` is not needed, or its place is wrong; remove or \
         correct it in {LIST}"
    )
}
