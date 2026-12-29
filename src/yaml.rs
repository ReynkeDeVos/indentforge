use crate::Options;
use saphyr_parser::{Event, Parser, ScalarStyle};
use std::borrow::Cow;

/// Ends a line of spaces in a block scalar, which would lose them otherwise.
const MARK: char = '\u{e000}';

pub fn format(text: &str, opts: &Options) -> Result<String, String> {
    let mut config = pretty_yaml::config::FormatOptions::default();
    config.layout.print_width = opts.width;
    config.layout.indent_width = opts.tab_width;
    config.language.trim_trailing_whitespaces = false;
    let format = |text: &str| {
        pretty_yaml::format_text(text, &config)
            .map_err(|e| format!("YAML at byte {}: {}", e.offset(), e.message()))
    };
    let output = keep_ending(text, format(text)?);
    if verify(text, &output).is_err()
        && let Some(marked) = mark_blank_lines(text)
        && let Ok(marked) = format(&marked)
    {
        let marked = keep_ending(text, marked.replace(MARK, ""));
        if verify(text, &marked).is_ok() {
            return Ok(marked);
        }
    }
    Ok(output)
}

/// A final block scalar can include every line break at the end in its value.
fn keep_ending(text: &str, mut output: String) -> String {
    output.truncate(output.trim_end_matches('\n').len());
    // Spaces can follow the last one. If they belong to the value, the output has them.
    let breaks = |text: &str| text[text.trim_ascii_end().len()..].matches('\n').count();
    let missing = breaks(text).saturating_sub(breaks(&output));
    output.push_str(&"\n".repeat(missing));
    output
}

/// None if no line in a block scalar has only spaces that belong to its value.
fn mark_blank_lines(text: &str) -> Option<String> {
    let blank = |line: &str| !line.is_empty() && line.trim_matches([' ', '\t']).is_empty();
    if text.contains(MARK) || !text.lines().any(blank) {
        return None;
    }
    let mut lines: Vec<_> = text.split('\n').map(Cow::Borrowed).collect();
    for event in Parser::new_from_str(text) {
        let (event, span) = event.ok()?;
        if !matches!(
            event,
            Event::Scalar(_, ScalarStyle::Literal | ScalarStyle::Folded, _, _)
        ) {
            continue;
        }
        // The lines after the one with the `|`.
        let end = span.end.line() - usize::from(span.end.col() == 0);
        let end = end.min(lines.len());
        let body = lines.get_mut(span.start.line()..end)?;
        let spaces = |line: &str| line.len() - line.trim_start_matches(' ').len();
        let Some(first) = body.iter().find(|line| !line.trim().is_empty()) else {
            continue;
        };
        let indent = spaces(first);
        for line in body {
            if blank(line) && line.len() > indent {
                line.to_mut().push(MARK);
            }
        }
    }
    Some(lines.join("\n"))
}

// Compare decoded scalars and structure, including tags, aliases and script whitespace.
pub fn verify(input: &str, output: &str) -> anyhow::Result<bool> {
    fn events(text: &str) -> impl Iterator<Item = Result<Event<'_>, saphyr_parser::ScanError>> {
        Parser::new_from_str(text).map(|event| {
            let (mut value, _) = event?;
            if let Event::Scalar(_, style @ ScalarStyle::SingleQuoted, _, _) = &mut value {
                *style = ScalarStyle::DoubleQuoted;
            }
            Ok(value)
        })
    }
    let mut last_block = false;
    let mut after = events(output);
    for before in events(input) {
        let before = before?;
        if let Event::Scalar(_, style, _, _) = &before {
            last_block = matches!(style, ScalarStyle::Literal | ScalarStyle::Folded);
        }
        anyhow::ensure!(
            Some(before) == after.next().transpose()?,
            "refusing to change YAML structure or values"
        );
    }
    anyhow::ensure!(after.next().is_none(), "unexpected extra YAML content");
    Ok(last_block)
}
