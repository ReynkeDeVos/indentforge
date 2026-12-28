use crate::Options;
use dprint_plugin_json as json;
use dprint_plugin_typescript as ts;
use std::path::Path;

thread_local! {
    static TS_MEMORY: ts::FormatMemory = ts::FormatMemory::new();
    static JSON_MEMORY: json::FormatMemory = json::FormatMemory::new();
}

const NAMED: &str = "\u{e001}(";
const COMMENT: char = '\u{e000}';

enum Css {
    Byte(u8),
    /// Where the comment ends.
    Comment(usize),
}

/// Everything outside strings, with its position. None if a comment has no end.
fn scan_css(src: &str, scss: bool) -> Option<Vec<(usize, Css)>> {
    let mut found = vec![];
    // How many parentheses are open inside `url(//example.com)`, which has no comments.
    let mut url = 0;
    let mut i = 0;
    while i < src.len() {
        let start = i;
        match src.as_bytes()[i] {
            b'/' if url == 0 && src[i..].starts_with("/*") => {
                i += src[i + 2..].find("*/")? + 4;
                found.push((start, Css::Comment(i)));
                continue;
            }
            b'/' if url == 0 && scss && src[i..].starts_with("//") => {
                i += src[i..].find('\n').unwrap_or(src.len() - i);
            }
            b'\\' => i += 1,
            quote @ (b'"' | b'\'') => {
                let mut bytes = src.bytes().enumerate().skip(i + 1);
                while let Some((n, b)) = bytes.next() {
                    if b == b'\\' {
                        bytes.next();
                    } else if b == quote || b == b'\n' {
                        i = n;
                        break;
                    }
                }
                found.push((start, Css::Byte(quote)));
            }
            b => {
                if b == b'('
                    && (url > 0 || i >= 3 && src.as_bytes()[i - 3..i].eq_ignore_ascii_case(b"url"))
                {
                    url += 1;
                } else if b == b')' && url > 0 {
                    url -= 1;
                }
                found.push((i, Css::Byte(b)));
            }
        }
        i += 1;
    }
    Some(found)
}

fn own_line(src: &str, at: usize) -> bool {
    let before = src[..at].trim_end_matches([' ', '\t']);
    before.ends_with(['\n', '\r'])
}

/// The CSS printer moves a comment at the end of a value behind the semicolon. Tools such as RTLCSS
/// then apply it to the next declaration. As a word, it stays in the value.
fn name_comments(src: &str, scss: bool) -> Option<(String, Vec<&str>)> {
    if !src.contains("/*") || src.contains(COMMENT) {
        return None;
    }
    let mut out = String::new();
    let mut names = vec![];
    let mut copied = 0;
    let mut before = b';';
    // Of the current statement: whether it can have a value, and where `!important` starts.
    let (mut value, mut flag) = (false, None);
    let mut depth = 0i32;
    let mut own = false;
    let mut comments: Option<std::ops::Range<usize>> = None;
    for (at, found) in scan_css(src, scss)? {
        match found {
            Css::Comment(end) => {
                own |= own_line(src, at);
                comments = Some(comments.map_or(at, |c| c.start)..end);
            }
            Css::Byte(b) if b.is_ascii_whitespace() => {}
            Css::Byte(b) => {
                if let Some(range) = comments.take()
                    && value
                    // Without a semicolon, a comment on its own line is not part of the value.
                    && (b == b';' || b == b'!' && depth == 0 || b == b'}' && !own)
                    && !matches!(before, b';' | b'{' | b'}' | b':')
                {
                    let text = &src[range.clone()];
                    let at = flag.unwrap_or(range.start);
                    out.push_str(src[copied..at].trim_end_matches([' ', '\t']));
                    out.push(' ');
                    // As long as the comment, so that lines break at the same place.
                    out.extend(text.chars().map(|_| COMMENT));
                    out.push(' ');
                    out.push_str(&src[at..range.start]);
                    copied = range.end;
                    names.push(text);
                }
                if matches!(before, b';' | b'{' | b'}') {
                    (value, flag) = (b != b'@', None);
                }
                depth = match b {
                    b'(' => depth + 1,
                    b')' => depth - 1,
                    _ => depth,
                };
                if b == b'!' && depth == 0 {
                    flag = Some(at);
                }
                before = b;
                own = false;
            }
        }
    }
    out.push_str(&src[copied..]);
    (!names.is_empty()).then_some((out, names))
}

fn restore_comments(src: &str, comments: &[&str]) -> Option<String> {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    for comment in comments {
        let (before, after) = rest.split_at(rest.find(COMMENT)?);
        out.push_str(before);
        out.push_str(comment);
        rest = after.trim_start_matches(COMMENT);
    }
    out.push_str(rest);
    (!rest.contains(COMMENT)).then_some(out)
}

/// Whether the text can stand for any other.
fn substitutes(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["var(", "env(", "attr(", "#{"]
        .iter()
        .any(|s| value.contains(s))
}

/// The CSS printer drops parentheses in `calc()` that the order of operations does not need.
/// `calc(1px - (var(--x)))` does need them if `--x` is `1px + 2px`. With a name they stay.
fn name_parens(src: &str, scss: bool) -> Option<String> {
    if src.contains(NAMED) {
        return None;
    }
    // Of each open parenthesis: where it is, whether it is inside math, whether it has no name.
    let mut open: Vec<(usize, bool, bool)> = vec![];
    let mut edits = vec![];
    let mut named = false;
    for (i, found) in scan_css(src, scss)? {
        match found {
            Css::Byte(b'(') => {
                let before = &src[..i];
                let name = before.trim_end_matches(|c: char| {
                    c.is_alphanumeric() || matches!(c, '-' | '_' | '}')
                });
                let name = &before[name.len()..];
                let math = open.last().is_some_and(|&(_, math, _)| math);
                let bare = name.is_empty() || name == "-";
                open.push((i, !bare || math, bare && math));
            }
            Css::Byte(b')') => {
                if let Some((start, _, true)) = open.pop()
                    && substitutes(&src[start..i])
                {
                    named = true;
                    edits.push((start, NAMED));
                }
            }
            // The printer only adds these spaces in functions that it knows.
            Css::Byte(b'/') if open.last().is_some_and(|o| o.2) => edits.push((i, " / ")),
            Css::Byte(b'*') if open.last().is_some_and(|o| o.2) => edits.push((i, " * ")),
            _ => {}
        }
    }
    let mut out = src.to_owned();
    edits.sort_unstable();
    for &(at, text) in edits.iter().rev() {
        out.replace_range(at..=at, text);
    }
    named.then_some(out)
}

pub fn document(src: &str, opts: &Options, ext: &str) -> Result<String, String> {
    print(src, opts, ext, false)
}

/// For the value of an HTML attribute, where double quotes would end the value.
pub fn attribute(src: &str, opts: &Options, ext: &str) -> Result<String, String> {
    print(src, opts, ext, true)
}

fn print(src: &str, opts: &Options, ext: &str, attribute: bool) -> Result<String, String> {
    let tabs = opts.indent == "\t";
    let size = opts.indent_width();
    let path = format!("file.{ext}");
    let path = Path::new(&path);
    match ext {
        "css" | "scss" => {
            let mut cfg = malva::config::FormatOptions::default();
            cfg.layout.indent_width = size;
            cfg.layout.use_tabs = tabs;
            cfg.layout.print_width = opts.width;
            if attribute || opts.single_quotes {
                cfg.language.quotes = malva::config::Quotes::PreferSingle;
            }
            if attribute {
                cfg.language.hex_case = malva::config::HexCase::Ignore;
            }
            let syntax = if ext == "css" {
                malva::Syntax::Css
            } else {
                malva::Syntax::Scss
            };
            let scss = ext == "scss";
            let format = |s: &str| {
                // The parser never returns if `calc(` has no end.
                let unclosed = scan_css(s, scss).is_none_or(|found| {
                    let count = |b| {
                        found
                            .iter()
                            .filter(|f| matches!(f.1, Css::Byte(x) if x == b))
                            .count()
                    };
                    count(b'(') > count(b')')
                });
                if unclosed {
                    return Err("expected `)` or the end of a comment".into());
                }
                let out = malva::format_text(s, syntax, &cfg).map_err(|e| e.to_string())?;
                let parens = |s: &str| s.matches('(').count();
                if parens(&out) < parens(s)
                    && let Some(named) = name_parens(s, scss)
                {
                    let out =
                        malva::format_text(&named, syntax, &cfg).map_err(|e| e.to_string())?;
                    return Ok(out.replace(NAMED, "("));
                }
                Ok(out)
            };
            let print = |s: &str| {
                // Not every place for a comment has room for a word.
                if let Some((named, comments)) = name_comments(s, scss)
                    && let Ok(out) = format(&named)
                    && let Some(out) = restore_comments(&out, &comments)
                {
                    return Ok(out);
                }
                format(s)
            };
            // Razor escapes CSS at-rules. Old IE media queries use an escaped zero.
            match print(src) {
                Err(e)
                    if src.contains("@@media")
                        && !src.replace("@@media", "").contains("@media") =>
                {
                    let formatted = print(&src.replace("@@media", "@media"))?;
                    if formatted.matches("@media").count() != src.matches("@@media").count() {
                        return Err(e);
                    }
                    Ok(formatted.replace("@media", "@@media"))
                }
                Err(e) if src.contains(r"0 \0") && !src.contains("987654321px") => {
                    let formatted = print(&src.replace(r"0 \0", "987654321px"))?;
                    if formatted.matches("987654321px").count() != src.matches(r"0 \0").count() {
                        return Err(e);
                    }
                    Ok(formatted.replace("987654321px", r"0 \0"))
                }
                result => result,
            }
        }
        "html" | "htm" => {
            let mut cfg = markup_fmt::config::FormatOptions::default();
            cfg.language.script_indent = true;
            cfg.language.style_indent = true;
            cfg.layout.indent_width = size;
            cfg.layout.use_tabs = tabs;
            cfg.layout.print_width = opts.width;
            markup_fmt::format_text(src, markup_fmt::Language::Html, &cfg, |text, hint| {
                if hint.attr || !matches!(hint.ext, "js" | "ts" | "css" | "scss" | "json") {
                    return Ok(text.into());
                }
                let embedded = Options {
                    width: hint.print_width.max(20),
                    ..opts.clone()
                };
                document(text, &embedded, hint.ext)
                    .map(Into::into)
                    .map_err(anyhow::Error::msg)
            })
            .map_err(|e| e.to_string())
        }
        "json" | "jsonc" => {
            if ext == "json" {
                serde_json::from_str::<serde::de::IgnoredAny>(src).map_err(|e| e.to_string())?;
            } else {
                // dprint also accepts JSON5. Only extend JSON with comments and trailing commas.
                let opts = jsonc_parser::ParseOptions {
                    allow_comments: true,
                    allow_trailing_commas: true,
                    allow_loose_object_property_names: false,
                    allow_missing_commas: false,
                    allow_single_quoted_strings: false,
                    allow_hexadecimal_numbers: false,
                    allow_unary_plus_numbers: false,
                    allow_bare_decimal_point_numbers: false,
                    allow_non_finite_numbers: false,
                    allow_extended_string_escapes: false,
                };
                jsonc_parser::parse_to_ast(src, &Default::default(), &opts)
                    .map_err(|e| e.to_string())?
                    .value
                    .ok_or("expected JSON value")?;
            }
            let cfg = json::configuration::ConfigurationBuilder::new()
                .line_width(opts.width as u32)
                .use_tabs(tabs)
                .indent_width(size as u8)
                .build();
            JSON_MEMORY
                .with(|mem| json::format_text(path, src, &cfg, mem))
                .map(|s| s.unwrap_or_else(|| src.to_owned()))
                .map_err(|e| e.to_string())
        }
        _ => {
            use ts::configuration::*;
            let names = if opts.sort_named_imports_exports {
                SortOrder::CaseInsensitive
            } else {
                SortOrder::Maintain
            };
            let cfg = ConfigurationBuilder::new()
                .line_width(opts.width as u32)
                .use_tabs(tabs)
                .indent_width(size as u8)
                .semicolons(Semicolons::Always)
                .use_braces(UseBraces::Maintain)
                .quote_style(if attribute || opts.single_quotes {
                    QuoteStyle::PreferSingle
                } else {
                    QuoteStyle::PreferDouble
                })
                .arrow_function_use_parentheses(UseParentheses::Force)
                .trailing_commas(TrailingCommas::OnlyMultiLine)
                .module_sort_import_declarations(SortOrder::Maintain)
                .module_sort_export_declarations(SortOrder::Maintain)
                .import_declaration_sort_named_imports(names)
                .export_declaration_sort_named_exports(names)
                .build();
            TS_MEMORY.with(|memory| {
                // A wrapped child can force a parent expression to break on the next pass.
                let mut current = std::borrow::Cow::Borrowed(src);
                for _ in 0..5 {
                    let next = ts::format_text(ts::FormatTextOptions {
                        path,
                        extension: None,
                        text: &current,
                        config: &cfg,
                        external_formatter: None,
                        memory,
                    })
                    .map_err(|e| e.to_string())?;
                    let Some(next) = next else {
                        return Ok(current.into_owned());
                    };
                    current = std::borrow::Cow::Owned(next);
                }
                Err("JavaScript/TypeScript formatting did not stabilize".into())
            })
        }
    }
}
