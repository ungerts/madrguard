//! Paths and other foreign text in messages and reports for people.

use std::path::Path;

use madrguard_core::ConfigError;

/// `path` for display, on one line; see [`on_one_line`]. Never use the result to
/// open, compare or look up a file.
#[must_use]
pub fn show(path: &Path) -> String {
    on_one_line(&path.display().to_string())
}

/// `text` with escaped control characters and `##[`, and otherwise unchanged. A
/// line break in a name must not start a new line, which GitHub Actions could
/// take for a command, and an escape character must not reach the terminal.
/// `##[`, the older form of a command, counts anywhere in a line.
///
/// Backslashes stay as they are, because Windows separates paths with them. The
/// result is therefore for people, and cannot be converted back.
#[must_use]
pub fn on_one_line(text: &str) -> String {
    escape(text, false, |_| ())
}

/// Like [`on_one_line`] for text from documents and configurations. Tabs stay:
/// they are common there, and harmless.
#[must_use]
pub fn text_on_one_line(text: &str) -> String {
    escape(text, true, |_| ())
}

/// Calls `width` with the length of the result for each character of `text`.
fn escape(text: &str, keep_tabs: bool, mut width: impl FnMut(usize)) -> String {
    let mut line = String::with_capacity(text.len());
    let mut hashes = 0;
    for c in text.chars() {
        if c.is_control() && !(keep_tabs && c == '\t') {
            line.extend(c.escape_default());
            width(c.escape_default().len());
        } else if c == '[' && hashes >= 2 {
            line.extend(c.escape_unicode());
            width(c.escape_unicode().len());
        } else {
            line.push(c);
            width(1);
        }
        hashes = if c == '#' { hashes + 1 } else { 0 };
    }
    line
}

/// `shown`, an escaped text, for the start of a line: GitHub Actions takes a line
/// for a command if it begins with `::`, also after spaces.
#[must_use]
pub fn at_line_start(shown: String) -> String {
    let text = shown.trim_start();
    if text.starts_with("::") {
        let spaces = &shown[..shown.len() - text.len()];
        return format!("{spaces}{}{}", ':'.escape_unicode(), &text[1..]);
    }
    shown
}

/// A line of a document or configuration, as [`text_on_one_line`] shows it, for
/// markers below it: escaping makes characters wider.
#[derive(Debug)]
pub struct ShownLine {
    text: String,
    /// The shown columns before each character and after the last one; `None` if
    /// nothing is escaped.
    columns: Option<Vec<usize>>,
}

impl ShownLine {
    /// Escapes `line`.
    #[must_use]
    pub fn new(line: &str) -> Self {
        let mut columns = vec![0];
        let mut end = 0;
        let text = escape(line, true, |width| {
            end += width;
            columns.push(end);
        });
        let is_escaped = text.len() != line.len();
        Self {
            text,
            columns: is_escaped.then_some(columns),
        }
    }

    /// The line as shown.
    #[must_use]
    pub fn text(&self) -> &str {
        &self.text
    }

    /// How many characters are shown for the first `characters` of the line.
    /// Beyond its end, each counts as one.
    #[must_use]
    pub fn column(&self, characters: usize) -> usize {
        match &self.columns {
            None => characters,
            Some(columns) => {
                let last = columns.len() - 1;
                columns[characters.min(last)] + characters.saturating_sub(last)
            }
        }
    }

    /// Widens `marker`, a line for below the unescaped one.
    fn widen(&self, marker: &str) -> String {
        let mut widened = String::with_capacity(marker.len());
        for (i, c) in marker.chars().enumerate() {
            widened.extend(std::iter::repeat_n(c, self.column(i + 1) - self.column(i)));
        }
        widened
    }
}

/// The message of `error` for people. Text from the configuration cannot start a
/// line; the lines that the error itself consists of stay.
#[must_use]
pub fn config_error(error: &ConfigError) -> String {
    let message = error.to_string();
    match error {
        ConfigError::Parse(details) => {
            let introduction = message.strip_suffix(details.as_str()).unwrap_or_default();
            format!("{introduction}{}", toml_error(details))
        }
        ConfigError::UnknownRule { .. } | ConfigError::InvalidValue { .. } => {
            text_on_one_line(&message)
        }
    }
}

/// An error of the TOML parser:
///
/// ```text
/// TOML parse error at line 2, column 1
///   |
/// 2 | <line of the configuration>
///   | ^^^
/// <description, which can quote keys and values>
/// ```
///
/// The first four line breaks are always its own: the quoted line has none, and
/// nothing before it comes from the configuration.
fn toml_error(error: &str) -> String {
    let parts: Vec<&str> = error.splitn(5, '\n').collect();
    let &[position, gutter, quoted, marker, description] = parts.as_slice() else {
        return toml_description(error);
    };
    if !position.starts_with("TOML parse error at line ") {
        return toml_description(error);
    }
    // Belongs to a line break of Windows.
    let (quoted, end) = quoted
        .strip_suffix('\r')
        .map_or((quoted, ""), |quoted| (quoted, "\r"));
    let quoted = ShownLine::new(quoted);
    format!(
        "{position}\n{gutter}\n{}{end}\n{}\n{}",
        quoted.text(),
        quoted.widen(marker),
        toml_description(description)
    )
}

fn toml_description(description: &str) -> String {
    let Some([introduction, quoted, marker, error]) = pattern_error(description) else {
        return text_on_one_line(description);
    };
    let quoted = ShownLine::new(quoted);
    format!(
        "{}\n{}\n{}\n{error}",
        text_on_one_line(introduction),
        quoted.text(),
        quoted.widen(marker)
    )
}

/// The lines of the only description with lines of its own, the error of a regular
/// expression, if they stay lines when they are shown:
///
/// ```text
/// invalid pattern `a(`: regex parse error:
///     a(
///      ^
/// error: unclosed group
/// ```
///
/// A pattern with line breaks cannot pass for this. If it imitates the first
/// lines, the real error still follows: in further lines, or after the
/// "`: " that ends the pattern.
fn pattern_error(description: &str) -> Option<[&str; 4]> {
    let lines: Vec<&str> = description.split('\n').collect();
    let lines: [&str; 4] = lines.try_into().ok()?;
    let [introduction, quoted, marker, error] = lines;
    let pattern = introduction
        .strip_prefix("invalid pattern `")?
        .strip_suffix("`: regex parse error:")?;
    let quotes_pattern = quoted.strip_prefix("    ").is_some_and(|quoted| {
        // Some patterns are only invalid within the group that is added to them.
        quoted == pattern || quoted == format!(r"\A(?:{pattern})\z")
    });
    let is_safe = quotes_pattern
        && marker.chars().all(|c| matches!(c, ' ' | '^'))
        && error.starts_with("error: ")
        && !error.contains("`: ")
        && !pattern.contains(|c: char| c.is_control() && c != '\t')
        // GitHub Actions ignores spaces before a command.
        && !pattern.trim_start().starts_with("::");
    is_safe.then_some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn control_characters_are_escaped() {
        assert_eq!(on_one_line("a\n::error::b"), r"a\n::error::b");
        assert_eq!(
            show(Path::new("c\r\u{1b}[31m\u{85}\t\u{7f}.md")),
            r"c\r\u{1b}[31m\u{85}\t\u{7f}.md"
        );
    }

    #[test]
    fn commands_are_escaped() {
        for (text, shown) in [
            ("a##[error]b", r"a##\u{5b}error]b"),
            ("###[##[#[", r"###\u{5b}##\u{5b}#["),
            ("##\t[##", "##\t[##"),
            ("#[a] ## [b] # [c] ##", "#[a] ## [b] # [c] ##"),
        ] {
            assert_eq!(text_on_one_line(text), shown);
        }
        for (text, shown) in [
            ("::error::a", r"\u{3a}:error::a"),
            (" \u{a0}::a", " \u{a0}\\u{3a}:a"),
            ("a::b.md", "a::b.md"),
            (":a::b", ":a::b"),
            (r"C:\a", r"C:\a"),
        ] {
            assert_eq!(at_line_start(text.to_owned()), shown);
        }
    }

    #[test]
    fn markers_fit_below_escaped_text() {
        let line = ShownLine::new("a##[b\t\u{1b}c");
        assert_eq!(line.text(), "a##\\u{5b}b\t\\u{1b}c");
        let columns: Vec<_> = (0..10).map(|n| line.column(n)).collect();
        assert_eq!(columns, [0, 1, 2, 3, 9, 10, 11, 17, 18, 19]);
        assert_eq!(line.widen("  ^^^"), "  ^^^^^^^^");
        assert_eq!(ShownLine::new("ä#[").column(2), 2);

        let (_, shown) = error("a = '##[' x\n");
        assert!(
            shown.contains("\n1 | a = '##\\u{5b}' x\n  |                ^\n"),
            "{shown}"
        );
        let (_, shown) = error("[[metadata.fields]]\nname = 'a'\npattern = '##[a'\n");
        let expected = "invalid pattern `##\\u{5b}a`: regex parse error:\n    \
            ##\\u{5b}a\n      ^^^^^^\nerror: unclosed character class";
        assert!(shown.ends_with(expected), "{shown}");
    }

    fn error(config: &str) -> (String, String) {
        let error = madrguard_core::Config::from_toml_str(config).expect_err(config);
        (error.to_string(), config_error(&error))
    }

    #[test]
    fn ordinary_configuration_errors_stay() {
        for config in [
            "[lint]\nselect = [\"MG999\"]\n",
            "[severity]\n\"ä\tb\" = \"error\"\n",
            "[files]\ninclude = [\"{C:\\\\new\"]\n",
            "[lint]\r\n\tselekt = 'ä'\t# C:\\new\r\n",
            "a = [\n",
            "[lint]\nfail_on = \"x\"\n",
            "[[metadata.fields]]\nrequired = true\n",
            "[[metadata.fields]]\nname = 'a'\npattern = 'ä\t('\n",
            "[[metadata.fields]]\nname = 'a'\npattern = '(?x) a # b'\n",
            "[[metadata.fields]]\nname = 'a'\npattern = '# [x] a::b #[('\n",
            "[[metadata.fields]]\nname = 'a'\npattern = '\\w{999}{999}'\n",
        ] {
            let (plain, shown) = error(config);
            assert_eq!(shown, plain);
        }
    }

    #[test]
    fn configuration_text_cannot_start_a_line() {
        let field = |pattern: &str| format!("[[metadata.fields]]\nname = 'a'\npattern = {pattern}");
        // Imitates the error of a pattern; the real one is about the size.
        let imitation = r#""x`: regex parse error:\n    x\n    ^\nerror: \\w{999}{999}""#;
        for (config, lines) in [
            (r#"lint.select = ["a\n::error::b\u001b"]"#.to_owned(), 1),
            (r#"severity = { "a\n::error::b" = "error" }"#.to_owned(), 1),
            (r#"files.include = ["{\n::error::b"]"#.to_owned(), 1),
            (r#""a\n  ::error::b" = 1"#.to_owned(), 5),
            (r#"lint.fail_on = "a\n::error::b""#.to_owned(), 5),
            ("a = \"\u{1b}[31m\r::error::b\"".to_owned(), 5),
            (field("'::error::b('"), 5),
            (field("' ::error::b('"), 5),
            (field(r#""a\n::error::b(""#), 5),
            (field(r#""a\r::error::b(""#), 5),
            (field(imitation), 5),
            (field(&imitation.replace(r"\\w{999}{999}", "(")), 5),
        ] {
            let (_, shown) = error(&config);
            assert_eq!(shown.split(['\n', '\r']).count(), lines, "{shown}");
            assert!(!shown.contains('\u{1b}'), "{shown}");
            let is_command = |line: &str| line.trim_start().starts_with("::");
            assert!(!shown.lines().any(is_command), "{shown}");
        }
    }

    #[test]
    fn everything_else_stays() {
        for path in [
            r"C:\new\table\0001 x.md",
            r"\\?\C:\repo",
            "/a/ä 日本 'q' \"d\" `b`/\u{1f600}.md",
            "",
        ] {
            assert_eq!(show(Path::new(path)), path);
        }
    }
}
