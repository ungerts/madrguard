//! Bounds for the cost of a configuration that comes from another system.

use std::cell::RefCell;

use regex::{Error, RegexBuilder};

use super::{Config, ConfigError};

/// The setting that contains the patterns.
const PATTERNS: &str = "metadata.fields.pattern";

/// Compiled sizes that are tried first and last; each is twice the previous.
const SMALLEST: usize = 4 * 1024;
const LARGEST: usize = 16 * 1024 * 1024;

/// The limit that `regex` has for every pattern.
const MAXIMUM: usize = 10 * 1024 * 1024;

/// What a class such as `\w` counts in addition to its text, and what every
/// class counts in a pattern with `(?i)`. Parsing expands classes to thousands
/// of characters, and `(?i)` looks for variants of each of them. This happens
/// before the compiled size can be limited.
const CLASS_BYTES: usize = 32;
const FOLDED_CLASS_BYTES: usize = 128;

/// Compiled size of a glob for each byte of its text, for example for `?`.
const COMPILED_GLOB_BYTE: usize = 64;

/// Cost of repeating one byte of a pattern in a finding, in the unit of
/// [`Limits::matching`]. It keeps a long pattern that many values violate from
/// filling the memory.
const QUOTED_BYTE: usize = 1000;

/// Bounds for the patterns and globs of a configuration.
///
/// Nothing is limited by default: a project decides itself what its
/// `madrguard.toml` may cost. A front end that accepts configurations from
/// others sets the bounds with [`Limits::enforce`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Number of patterns.
    pub patterns: usize,
    /// Length of all patterns together, in bytes. Classes such as `\w`, `\d` and
    /// `\p{L}` count as 32 bytes more. In a pattern with `(?i)`, all classes and
    /// each operation on them, such as `&&`, count as 128 bytes more.
    pub pattern_bytes: usize,
    /// Size of all compiled patterns together, in bytes. The size of each is
    /// rounded up to a power of two, and to at least 4 KiB.
    pub compiled_bytes: usize,
    /// Length of all globs together, in bytes.
    pub glob_bytes: usize,
    /// Effort of comparing texts with patterns and globs: the sum of the
    /// length of each text, multiplied by the compiled size of what it is
    /// compared with.
    pub matching: u64,
}

/// What the work in progress may still cost.
#[derive(Debug)]
struct Remaining {
    limits: Limits,
    left: Limits,
    /// The setting that used up [`Limits::matching`].
    exhausted: Option<String>,
}

thread_local! {
    /// Deserialization creates patterns and offers no way to pass a parameter
    /// to them, hence a value that is only set during [`Limits::enforce`].
    static REMAINING: RefCell<Option<Remaining>> = const { RefCell::new(None) };
}

/// Restores the previous state, also after a panic.
struct Restore(Option<Remaining>);

impl Drop for Restore {
    fn drop(&mut self) {
        REMAINING.replace(self.0.take());
    }
}

impl Limits {
    /// Runs `work` with these bounds for all configurations that it
    /// deserializes and uses on this thread, in total.
    ///
    /// Reading or validating a configuration beyond the bounds fails like any
    /// other invalid configuration, before the excess is compiled.
    ///
    /// # Errors
    ///
    /// Returns an error if [`Limits::matching`] was exhausted. The result of
    /// `work` would be wrong then, because nothing matches from there on.
    pub fn enforce<T>(self, work: impl FnOnce() -> T) -> Result<T, ConfigError> {
        let _restore = Restore(REMAINING.replace(Some(Remaining {
            limits: self,
            left: self,
            exhausted: None,
        })));
        let result = work();
        match with(|r| r.exhausted.take()).flatten() {
            Some(key) => Err(ConfigError::InvalidValue {
                key,
                message: "comparing the documents with it takes too much effort; \
                          simplify it or check fewer documents at once"
                    .into(),
            }),
            None => Ok(result),
        }
    }
}

/// The result of `f`, or `None` if nothing is limited.
fn with<T>(f: impl FnOnce(&mut Remaining) -> T) -> Option<T> {
    REMAINING.with_borrow_mut(|remaining| remaining.as_mut().map(f))
}

/// Subtracts `amount`, or returns false if less is left.
fn take(left: &mut usize, amount: usize) -> bool {
    let rest = left.checked_sub(amount);
    *left = rest.unwrap_or(0);
    rest.is_some()
}

/// Accounts for a pattern before it is compiled and returns its compiled size,
/// rounded up; 0 if nothing is limited or if the pattern is invalid. If it is
/// not 0, the pattern is valid.
pub(super) fn admit_pattern(source: &str) -> Result<usize, String> {
    let admitted = with(|r| {
        if !take(&mut r.left.patterns, 1) {
            return Err(format!("more than {} patterns", r.limits.patterns));
        }
        let length = weighted_length(source);
        if !take(&mut r.left.pattern_bytes, length) {
            return Err(format!(
                "the patterns are longer than {} bytes in total, where a class such as \
                 `\\w` or `\\p{{L}}` counts as {CLASS_BYTES} more, or as \
                 {FOLDED_CLASS_BYTES} more with `(?i)`",
                r.limits.pattern_bytes
            ));
        }
        // `regex` does not tell the size, only whether it exceeds a limit. It
        // stops at the limit, so this costs about as much as compiling twice.
        // Parsing does not stop there. For long patterns, the sizes that they
        // exceed in any case are therefore left out.
        let mut size = length.saturating_mul(32).next_power_of_two();
        size = size.clamp(SMALLEST, LARGEST);
        loop {
            if size > r.left.compiled_bytes {
                return Err(format!(
                    "the compiled patterns need more than {} bytes in total; \
                     repetitions such as `\\w{{40}}` are large",
                    r.limits.compiled_bytes
                ));
            }
            match RegexBuilder::new(source)
                .size_limit(size.min(MAXIMUM))
                .build()
            {
                Ok(_) => break,
                Err(Error::CompiledTooBig(_)) if size < LARGEST => size *= 2,
                // Reported by the caller, who compiles it as well.
                Err(_) => return Ok(0),
            }
        }
        r.left.compiled_bytes -= size;
        Ok(size)
    });
    admitted
        .unwrap_or(Ok(0))
        .map_err(|message| format!("invalid value for `{PATTERNS}`: {message}"))
}

/// The length of a pattern together with the additions for its classes. Escaped
/// characters may be mistaken for classes, but no class is overlooked.
fn weighted_length(source: &str) -> usize {
    let ignores_case = source.split("(?").skip(1).any(|group| {
        group
            .bytes()
            .take_while(|b| b.is_ascii_alphabetic() || *b == b'-')
            .any(|flag| flag == b'i')
    });
    let additions = source.as_bytes().windows(2).map(|pair| match pair {
        [b'\\', b'd' | b'D' | b'p' | b'P' | b's' | b'S' | b'w' | b'W'] if !ignores_case => {
            CLASS_BYTES
        }
        [b'\\', b'd' | b'D' | b'p' | b'P' | b's' | b'S' | b'w' | b'W']
        | [b'[', _]
        | [b'&', b'&']
        | [b'-', b'-']
        | [b'~', b'~']
            if ignores_case =>
        {
            FOLDED_CLASS_BYTES
        }
        _ => 0,
    });
    source.len() + additions.sum::<usize>()
}

/// Checks the length of all globs before they are compiled.
pub(super) fn check_globs(config: &Config) -> Result<(), ConfigError> {
    let Some(limit) = with(|r| r.limits.glob_bytes) else {
        return Ok(());
    };
    let conditions = config.metadata.fields.iter().filter_map(|field| {
        let when = field.required_when.as_ref()?;
        Some(("metadata.fields.required_when.paths", &when.paths))
    });
    let mut left = limit;
    for (key, globs) in [
        ("files.include", &config.files.include),
        ("files.exclude", &config.files.exclude),
        ("organization.ignore", &config.organization.ignore),
    ]
    .into_iter()
    .chain(conditions)
    {
        if !globs.iter().all(|glob| take(&mut left, glob.len())) {
            return Err(ConfigError::InvalidValue {
                key: key.into(),
                message: format!(
                    "the globs of all settings are longer than {limit} bytes in total"
                ),
            });
        }
    }
    Ok(())
}

/// Accounts for a comparison of `text` with a pattern of this compiled size;
/// false if it must not take place.
pub(super) fn admit_match(text: &str, size: usize) -> bool {
    spend(PATTERNS, text.len(), size)
}

/// Like [`admit_match`] for a list of globs with this total length.
pub(super) fn admit_glob_match(key: &str, text: &str, glob_bytes: usize) -> bool {
    spend(
        key,
        text.len(),
        glob_bytes.saturating_mul(COMPILED_GLOB_BYTE),
    )
}

/// Accounts for a finding that repeats the pattern `source`.
pub(super) fn record_mismatch(source: &str) {
    spend(PATTERNS, source.len(), QUOTED_BYTE);
}

fn spend(key: &str, length: usize, size: usize) -> bool {
    with(|r| {
        let effort = (length as u64).saturating_mul(size as u64);
        match r.left.matching.checked_sub(effort) {
            Some(rest) if r.exhausted.is_none() => {
                r.left.matching = rest;
                true
            }
            _ => {
                r.exhausted.get_or_insert_with(|| key.to_owned());
                false
            }
        }
    })
    .unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{FileMatcher, Pattern};
    use crate::source::RelPath;

    const LIMITS: Limits = Limits {
        patterns: 2,
        pattern_bytes: 20,
        compiled_bytes: 3 * SMALLEST,
        glob_bytes: 100,
        matching: 10 * SMALLEST as u64,
    };

    fn read(patterns: &[&str]) -> Result<Config, ConfigError> {
        let fields: Vec<String> = patterns
            .iter()
            .enumerate()
            .map(|(i, p)| format!("[[metadata.fields]]\nname = \"f{i}\"\npattern = '{p}'\n"))
            .collect();
        Config::from_toml_str(&fields.concat())
    }

    #[track_caller]
    fn assert_error<T: std::fmt::Debug>(result: Result<T, ConfigError>, expected: &str) {
        let error = result.expect_err(expected).to_string();
        assert!(error.contains(expected), "{error}");
    }

    #[test]
    fn number_length_and_compiled_size_of_patterns_are_limited() {
        for (accepted, rejected, expected) in [
            (vec!["a", "b"], vec!["a", "b", "c"], "more than 2 patterns"),
            (
                vec!["aaaaaaaaaa", "bbbbbbbbbb"],
                vec!["aaaaaaaaaa", "bbbbbbbbbbb"],
                "longer than 20 bytes in total",
            ),
            (vec!["a"], vec![r"\d"], "longer than 20 bytes in total"),
            (
                vec!["[a]"],
                vec!["(?i)[a]"],
                "longer than 20 bytes in total",
            ),
            // 4 KiB and 8 KiB, then twice 8 KiB.
            (
                vec!["a", "a{200}"],
                vec!["a{200}", "b{200}"],
                "more than 12288 bytes in total",
            ),
        ] {
            let accepted = LIMITS.enforce(|| read(&accepted)).expect("no matching");
            assert!(accepted.is_ok(), "{accepted:?}");
            // Without limits, the same configuration is valid.
            assert!(read(&rejected).is_ok());
            let rejected = LIMITS.enforce(|| read(&rejected)).expect("no matching");
            assert_error(rejected.clone(), expected);
            assert_error(rejected, "invalid value for `metadata.fields.pattern`");
        }
    }

    #[test]
    fn classes_count_more_than_their_text() {
        for (pattern, additions) in [
            ("[a-z]+", 0),
            (r"\w\p{L}[\d]", 3 * CLASS_BYTES),
            ("(?:a)(?P<i>b)(?s-m:c)[d]", 0),
            (r"(?i)a\w[b]", 2 * FOLDED_CLASS_BYTES),
            ("(?s-i:a)[b&&c--d~~e]", 4 * FOLDED_CLASS_BYTES),
        ] {
            let length = weighted_length(pattern);
            assert_eq!(length, pattern.len() + additions, "{pattern}");
        }
    }

    #[test]
    fn invalid_patterns_are_reported_as_without_limits() {
        for patterns in [&["["][..], &["a", "a)(b"]] {
            let limited = LIMITS.enforce(|| read(patterns)).expect("no matching");
            assert_eq!(limited, read(patterns));
        }
        // Too large for every caller.
        let limits = Limits {
            pattern_bytes: 100,
            compiled_bytes: LARGEST,
            ..LIMITS
        };
        let limited = limits.enforce(|| read(&[r"\w{1000}"])).expect("ok");
        assert_error(limited.clone(), "exceeds size limit of 10485760 bytes");
        assert_eq!(limited, read(&[r"\w{1000}"]));
    }

    #[test]
    fn length_of_globs_is_limited_over_all_settings() {
        // `ignore` and `paths` have 10 bytes each.
        let text = |include: &str| {
            format!(
                "[files]\ninclude = [\"{include}\"]\n[organization]\nignore = [\"0123456789\"]\n\
                 [[metadata.fields]]\nname = \"f\"\nrequired_when = {{ paths = [\"0123\", \"456789\"] }}\n"
            )
        };
        let read = |text: &str| {
            let limits = Limits {
                glob_bytes: 30,
                ..LIMITS
            };
            limits
                .enforce(|| Config::from_toml_str(text))
                .expect("no matching")
        };
        assert!(read(&text("0123456789")).is_ok());
        let beyond = text("0123456789a");
        assert!(Config::from_toml_str(&beyond).is_ok());
        assert_error(
            read(&beyond),
            "invalid value for `metadata.fields.required_when.paths`: the globs",
        );
        assert_error(
            read(&text(&"a".repeat(31))),
            "invalid value for `files.include`",
        );
    }

    #[test]
    fn effort_of_matching_is_limited() {
        let matches = |length: usize| {
            LIMITS.enforce(|| {
                let config = read(&["a*"]).expect("valid");
                let pattern: &Pattern = config.metadata.fields[0].pattern.as_ref().expect("set");
                pattern.matches(&"a".repeat(length))
            })
        };
        assert_eq!(matches(10), Ok(true));
        assert_error(matches(11), "`metadata.fields.pattern`: comparing");

        // Findings repeat the pattern.
        let mismatches = |count: usize| {
            LIMITS.enforce(|| {
                let config = read(&["abcdefgh"]).expect("valid");
                let pattern = config.metadata.fields[0].pattern.as_ref().expect("set");
                (0..count).filter(|_| pattern.matches("")).count()
            })
        };
        assert_eq!(mismatches(5), Ok(0));
        assert_error(mismatches(6), "`metadata.fields.pattern`: comparing");

        let path = RelPath::new("docs/0001-a.md").expect("path");
        let globs = |count: usize| {
            let globs = vec!["d*/*.md".to_owned(); count];
            LIMITS.enforce(|| {
                let matcher = FileMatcher::new(&globs, "organization.ignore").expect("valid");
                matcher.matches(&path)
            })
        };
        assert_eq!(globs(6), Ok(true));
        assert_error(globs(7), "`organization.ignore`: comparing");
    }

    #[test]
    fn limits_end_with_the_work() {
        let used_up = LIMITS.enforce(|| read(&["a", "b", "c"]).is_err());
        assert_eq!(used_up, Ok(true));
        assert!(read(&["a", "b", "c"]).is_ok());
        let panicked = std::panic::catch_unwind(|| {
            LIMITS.enforce(|| -> () { std::panic::resume_unwind(Box::new("test")) })
        });
        assert!(panicked.is_err());
        assert!(read(&["a", "b", "c"]).is_ok());
    }
}
