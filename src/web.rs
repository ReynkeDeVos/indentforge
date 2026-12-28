use crate::Options;
use dprint_plugin_json as json;
use dprint_plugin_typescript as ts;
use raffia::token::{Comment, CommentKind};
use raffia::{Span, Spanned, ast};
use std::path::Path;

thread_local! {
    static TS_MEMORY: ts::FormatMemory = ts::FormatMemory::new();
    static JSON_MEMORY: json::FormatMemory = json::FormatMemory::new();
}

/// The functions whose arguments the CSS parser reads as math.
const MATH: &[&str] = &[
    "calc",
    "-webkit-calc",
    "-moz-calc",
    "min",
    "max",
    "clamp",
    "sin",
    "cos",
    "tan",
    "asin",
    "acos",
    "atan",
    "sqrt",
    "exp",
    "abs",
    "sign",
    "hypot",
    "round",
    "mod",
    "rem",
    "atan2",
    "pow",
    "log",
];

/// Where the names of math functions start and end. Also finds them in strings and comments.
fn math_functions(src: &str) -> impl Iterator<Item = (usize, usize)> {
    src.match_indices('(').filter_map(|(open, _)| {
        let before = &src[..open];
        let start = before
            .trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_'))
            .len();
        MATH.iter()
            .any(|m| m.eq_ignore_ascii_case(&src[start..open]))
            .then_some((start, open))
    })
}

/// The parentheses without a name in the math after `open`, or None if that has no end.
fn math_groups(src: &str, open: usize, scss: bool) -> Option<Vec<(usize, usize)>> {
    let bytes = src.as_bytes();
    let mut groups = vec![];
    // Of each open parenthesis: where it is, and whether its content is still this math.
    let mut parens = vec![(open, true)];
    let mut interpolations = 0;
    let mut i = open + 1;
    while i < src.len() {
        // Empty inside a character, which none of these start with.
        let rest = src.get(i..).unwrap_or_default();
        match bytes[i] {
            b'/' if rest.starts_with("/*") => i += rest[2..].find("*/")? + 3,
            b'/' if scss && rest.starts_with("//") => i += rest.find('\n')?,
            b'\\' => i += 1,
            quote @ (b'"' | b'\'') => loop {
                i += 1;
                match bytes.get(i)? {
                    b'\\' => i += 1,
                    b if *b == quote => break,
                    _ => {}
                }
            },
            b'#' if rest.starts_with("#{") => {
                interpolations += 1;
                i += 1;
            }
            b'}' if interpolations > 0 => interpolations -= 1,
            b'{' | b'}' | b';' => return None,
            b'(' => {
                let before = &src[..i];
                let name = before
                    .trim_end_matches(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '}'))
                    .len();
                let name = &before[name..];
                let bare = name.is_empty() || name == "-";
                parens.push((i, bare && parens.last()?.1));
                if name.eq_ignore_ascii_case("url")
                    && !rest[1..].trim_start().starts_with(['"', '\''])
                {
                    i += rest.find(')')? - 1;
                }
            }
            b')' => {
                let (start, math) = parens.pop()?;
                if parens.is_empty() {
                    return Some(groups);
                }
                if math {
                    groups.push((start, i));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Whether the text can stand for any other.
fn substitutes(value: &str) -> bool {
    let value = value.to_ascii_lowercase();
    ["var(", "env(", "attr(", "#{"]
        .iter()
        .any(|s| value.contains(s))
}

/// The CSS printer drops parentheses in `calc()` that the order of operations does not need.
/// `calc(1px - (var(--x)))` does need them if `--x` is `1px + 2px`. As a math function with an
/// unusual spelling, which this also returns, they stay.
fn name_parens(src: &str, scss: bool) -> Option<(String, &'static str)> {
    let mark = ["lOg(", "loG(", "LoG(", "lOG("]
        .into_iter()
        .find(|m| !src.contains(m))?;
    let mut groups: Vec<_> = math_functions(src)
        // Part of another name, such as `math.round(` or `#{$a}min(`.
        .filter(|&(start, _)| !src[..start].ends_with(['.', '$', '@', '#', '}', '\\']))
        .filter_map(|(_, open)| math_groups(src, open, scss))
        .flatten()
        .filter(|&(start, end)| substitutes(&src[start..end]))
        .map(|(start, _)| start)
        .collect();
    groups.sort_unstable();
    groups.dedup();
    let mut out = src.to_owned();
    for &start in groups.iter().rev() {
        out.replace_range(start..=start, mark);
    }
    (!groups.is_empty()).then_some((out, mark))
}

fn parse_css<'s>(
    src: &'s str,
    syntax: malva::Syntax,
) -> Result<(ast::Stylesheet<'s>, Vec<Comment<'s>>), String> {
    let mut comments = vec![];
    let result = raffia::ParserBuilder::new(src)
        .syntax(syntax)
        .comments(&mut comments)
        .options(raffia::ParserOptions {
            try_parsing_value_in_custom_property: true,
            tolerate_semicolon_in_sass: true,
        })
        .build()
        .parse::<ast::Stylesheet>();
    match result {
        Ok(stylesheet) => Ok((stylesheet, comments)),
        Err(e) => {
            let before = &src[..e.span.start];
            let line = before.matches('\n').count() + 1;
            let col = before.len() - before.rfind('\n').map_or(0, |n| n + 1) + 1;
            Err(malva::Error::Parser(e, line, col).to_string())
        }
    }
}

/// The parser never returns if a math function is still open at the end of the file.
fn check_math(src: &str, syntax: malva::Syntax) -> Result<(), String> {
    let mut renamed = src.to_owned();
    let names: Vec<_> = math_functions(src).collect();
    if names.is_empty() {
        return Ok(());
    }
    for &(start, _) in &names {
        renamed.replace_range(start..=start, "_");
    }
    // It has no trouble with other functions. If it reads those, only a value that it takes as
    // it is can be open: that of a custom property at the end.
    let (from, error) = match parse_css(&renamed, syntax) {
        Ok((stylesheet, _)) => match stylesheet.statements.last() {
            None | Some(ast::Statement::QualifiedRule(_)) => return Ok(()),
            Some(last) => (last.span().start, "expected `)`".into()),
        },
        Err(e) => (0, e),
    };
    let scss = syntax == malva::Syntax::Scss;
    if names
        .iter()
        .any(|&(start, open)| start >= from && math_groups(src, open, scss).is_none())
    {
        return Err(error);
    }
    Ok(())
}

/// The CSS printer moves a comment at the end of a value behind the semicolon. Tools such as RTLCSS
/// then apply it to the next declaration. As a word, it stays in the value.
struct ValueComments<'s> {
    src: &'s str,
    comments: Vec<Comment<'s>>,
}

impl<'s> ValueComments<'s> {
    /// Takes the comments between the end of a value and the end of its declaration.
    fn take(&mut self, value: usize, end: usize) -> Vec<ast::ComponentValue<'s>> {
        let src = self.src;
        let first = self.comments.partition_point(|c| c.span.start < value);
        let mut last = first;
        let mut own_line = None;
        let mut at = end;
        for comment in &self.comments[first..] {
            let gap = &src[at.min(comment.span.start)..comment.span.start];
            if comment.kind != CommentKind::Block || !gap.trim().is_empty() {
                break;
            }
            if gap.contains('\n') {
                own_line.get_or_insert(last);
            }
            at = at.max(comment.span.end);
            last += 1;
        }
        if !src[at..].trim_start().starts_with(';') {
            // Without a semicolon, a comment on its own line is not part of the value.
            last = own_line.unwrap_or(last);
        }
        self.comments
            .drain(first..last)
            .map(|comment| {
                let raw = &src[comment.span.start..comment.span.end];
                ast::ComponentValue::InterpolableIdent(ast::InterpolableIdent::Literal(
                    ast::Ident {
                        name: raw.into(),
                        raw,
                        // Not directly after the value, so that the printer adds a space.
                        span: Span {
                            start: comment.span.start + 1,
                            end: comment.span.end,
                        },
                    },
                ))
            })
            .collect()
    }

    fn keep(&mut self, statements: &mut [ast::Statement<'s>]) {
        use ast::{ComponentValue, Statement};
        for statement in statements {
            match statement {
                Statement::Declaration(d) => {
                    if let Some(ComponentValue::SassNestingDeclaration(nested)) = d.value.last_mut()
                    {
                        self.keep(&mut nested.block.statements);
                    } else if let Some(value) = d.value.last() {
                        let words = self.take(value.span().end, d.span.end);
                        if let Some(end) = words.last().map(|w| w.span().end) {
                            d.value.extend(words);
                            d.span.end = d.span.end.max(end);
                            if let Some(important) = &mut d.important
                                && important.span.start < end
                            {
                                important.span = Span { start: end, end };
                            }
                        }
                    }
                }
                Statement::SassVariableDeclaration(d) => {
                    let value = match &mut d.value {
                        ComponentValue::SassList(ast::SassList {
                            elements,
                            comma_spans: Some(commas),
                            ..
                        }) => {
                            if commas.len() >= elements.len() {
                                continue;
                            }
                            elements.last_mut().unwrap()
                        }
                        value => value,
                    };
                    let start = value.span().start;
                    let words = self.take(value.span().end, d.span.end);
                    let Some(end) = words.last().map(|w| w.span().end) else {
                        continue;
                    };
                    let mut elements = vec![value.clone()];
                    elements.extend(words);
                    *value = ComponentValue::SassList(ast::SassList {
                        elements,
                        comma_spans: None,
                        span: Span { start, end },
                    });
                    if let ComponentValue::SassList(list) = &mut d.value {
                        list.span.end = end;
                    }
                    for flag in d.flags.iter_mut().filter(|f| f.span.start < end) {
                        flag.span = Span { start: end, end };
                    }
                    d.span.end = d.span.end.max(end);
                }
                Statement::QualifiedRule(rule) => self.keep(&mut rule.block.statements),
                Statement::KeyframeBlock(frame) => self.keep(&mut frame.block.statements),
                Statement::AtRule(rule) => {
                    if let Some(block) = &mut rule.block {
                        self.keep(&mut block.statements);
                    }
                }
                Statement::UnknownSassAtRule(rule) => {
                    if let Some(block) = &mut rule.block {
                        self.keep(&mut block.statements);
                    }
                }
                Statement::SassIfAtRule(rule) => {
                    self.keep(&mut rule.if_clause.block.statements);
                    for clause in &mut rule.else_if_clauses {
                        self.keep(&mut clause.block.statements);
                    }
                    if let Some(block) = &mut rule.else_clause {
                        self.keep(&mut block.statements);
                    }
                }
                _ => {}
            }
        }
    }
}

fn print_css(
    src: &str,
    syntax: malva::Syntax,
    cfg: &malva::config::FormatOptions,
) -> Result<String, String> {
    let print = |src: &str| {
        let (mut stylesheet, comments) = parse_css(src, syntax)?;
        let directive = &cfg.language.ignore_file_comment_directive;
        if comments
            .first()
            .is_some_and(|c| c.span.start == 0 && c.content.trim().starts_with(directive))
        {
            return Ok(src.to_owned());
        }
        let mut comments = ValueComments { src, comments };
        comments.keep(&mut stylesheet.statements);
        Ok::<_, String>(malva::print_stylesheet(
            &stylesheet,
            &comments.comments,
            Some(src),
            malva::LineBounds::new(src),
            syntax,
            cfg,
        ))
    };
    check_math(src, syntax)?;
    let out = print(src)?;
    let parens = |s: &str| s.matches('(').count();
    if parens(&out) < parens(src)
        && let Some((named, mark)) = name_parens(src, syntax == malva::Syntax::Scss)
        && let Ok(out) = print(&named)
    {
        return Ok(out.replace(mark, "("));
    }
    Ok(out)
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
            let print = |s: &str| print_css(s, syntax, &cfg);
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
