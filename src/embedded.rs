//! CSS, JavaScript and JSON inside Razor markup.
//!
//! Razor in the code becomes a name that is valid there. After formatting, the original text
//! returns. If its surroundings changed in a way that could matter, the code stays as it was.
use crate::{Options, code_markup, razor, web};
use oxc_allocator::Allocator;
use oxc_ast::ast::{StringLiteral, TemplateElement};
use oxc_ast_visit::Visit;
use oxc_parser::Parser;
use oxc_span::SourceType;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq)]
pub enum Language {
    Css,
    Js,
    Json,
}

const NAME: &str = "__e";
/// Starts a number that stands for Razor before a `%`.
const NUMBER: &str = "98765";

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Part of an expression, a declaration or a name.
    Value,
    /// Lines of their own, such as an `@if` block.
    Lines,
    /// `@* … *@`
    Comment,
    /// A whole string that contains Razor.
    Text,
}

struct Piece {
    name: String,
    text: String,
    kind: Kind,
    /// The indentation of the line it starts on.
    indent: String,
    /// Where the name starts in the masked code.
    at: usize,
}

/// The formatted lines at this depth, or None if the code has to stay as it is.
pub fn block(src: &str, language: Language, opts: &Options, depth: usize) -> Option<String> {
    let mut code = format_block(src, language, opts, depth)?;
    if !src.contains('@') {
        return Some(code);
    }
    // The original text can break a line where its name did not.
    for _ in 0..3 {
        let next = format_block(&code, language, opts, depth)?;
        if next == code {
            return Some(code);
        }
        code = next;
    }
    None
}

fn format_block(src: &str, language: Language, opts: &Options, depth: usize) -> Option<String> {
    if src.trim().is_empty() || taken(src) {
        return None;
    }
    let src = src.replace("\r\n", "\n");
    let (masked, pieces) = mask(&src, language, '"')?;
    let prefix = opts.indent.repeat(depth);
    let embedded = Options {
        width: opts
            .width
            .saturating_sub(depth * opts.indent_width())
            .max(20),
        // The names that stand for Razor say nothing about the order.
        sort_imports: opts.sort_imports && pieces.is_empty(),
        ..opts.clone()
    };
    // Remove the host indentation, but never from the inside of a multiline literal.
    let masked = masked.trim();
    let kept = literal_lines(masked, language)?;
    let body = lines(masked, &kept, |line| {
        line.strip_prefix(&prefix).unwrap_or(line).to_owned()
    });
    let formatted = web::document(&body, &embedded, language.extension()).ok()?;
    let formatted = formatted.trim_end();
    let kept = literal_lines(formatted, language)?;
    let out = lines(formatted, &kept, |line| {
        if line.is_empty() {
            String::new()
        } else {
            format!("{prefix}{line}")
        }
    });
    restore(&body, &out, &pieces, language)
}

/// `style="…"` and `onclick="…"`. Only changes whitespace. Returns the declarations or statements.
pub fn attribute(value: &str, language: Language, opts: &Options) -> Option<Vec<String>> {
    let parts = format_attribute(value, language, opts)?;
    let stable = !value.contains('@')
        || format_attribute(&parts.join(" "), language, opts).as_ref() == Some(&parts);
    stable.then_some(parts)
}

fn format_attribute(value: &str, language: Language, opts: &Options) -> Option<Vec<String>> {
    // `&quot;` contains a semicolon, and a space would end `&lt`.
    let entity = value
        .split('&')
        .skip(1)
        .any(|rest| rest.starts_with(|c: char| c.is_alphanumeric() || c == '#'));
    // The result can end up on one line.
    let long = value.contains('\n') && ["//", "`", "\\\n"].iter().any(|s| value.contains(s));
    if value.trim().is_empty() || entity || long || taken(value) {
        return None;
    }
    let (mut masked, pieces) = mask(value, language, '\'')?;
    if pieces.iter().any(|piece| piece.text.contains('\n')) {
        return None;
    }
    for piece in pieces.iter().filter(|piece| piece.kind == Kind::Lines) {
        masked = masked.replace(&piece.name, &format!("\n{}\n", piece.name));
    }
    // Line breaks mean nothing here, but an expression on its own line reads like a statement.
    if language == Language::Css && value.contains('\n') && value.contains("@(") {
        return format_attribute(
            &value.replace("\r\n", " ").replace('\n', " "),
            language,
            opts,
        );
    }
    let wide = Options {
        width: 1_000_000,
        ..opts.clone()
    };
    let head = match language {
        Language::Css => "a {",
        _ => "function a() {",
    };
    let code = format!("{head}\n{}\n}}", masked.trim());
    let formatted = web::attribute(&code, &wide, language.extension()).ok()?;
    let restored = restore(&code, formatted.trim_end(), &pieces, language)?;
    let rows = restored.strip_prefix(head)?.strip_suffix("\n}")?;
    let mut parts = Vec::new();
    for row in rows.lines().skip(1) {
        let part = row.strip_prefix(&opts.indent)?;
        if part.starts_with([' ', '\t']) {
            return None;
        }
        parts.push(part.to_owned());
    }
    // Without a semicolon, only the line break separates a statement from Razor.
    if language == Language::Js
        && !pieces.is_empty()
        && parts.iter().rev().skip(1).any(|part| !part.ends_with(';'))
    {
        return None;
    }
    // The last semicolon is optional.
    if !value.trim_end().ends_with(';')
        && let Some(last) = parts.last_mut()
        && last.ends_with(';')
    {
        last.pop();
    }
    crate::same_text(value, &parts.join(" ")).then_some(parts)
}

fn taken(src: &str) -> bool {
    code_markup::taken(src, NAME) || code_markup::taken(src, NUMBER)
}

impl Language {
    fn extension(self) -> &'static str {
        match self {
            Self::Css => "css",
            Self::Js => "js",
            Self::Json => "json",
        }
    }
}

fn lines(src: &str, kept: &[usize], change: impl Fn(&str) -> String) -> String {
    let changed: Vec<_> = src
        .split('\n')
        .enumerate()
        .map(|(i, line)| {
            if kept.binary_search(&i).is_ok() {
                line.to_owned()
            } else {
                change(line)
            }
        })
        .collect();
    changed.join("\n")
}

/// Replaces Razor with names.
fn mask(src: &str, language: Language, quote: char) -> Option<(String, Vec<Piece>)> {
    let bytes = src.as_bytes();
    let css = language == Language::Css;
    let mut pieces: Vec<Piece> = Vec::new();
    let mut out = String::with_capacity(src.len());
    let mut in_string = false;
    let mut pos = 0;
    while let Some(at) = src[pos..].find('@').map(|n| pos + n) {
        let code = &src[pos..at];
        let mut chars = code.chars();
        while let Some(c) = chars.next() {
            match c {
                '\\' if in_string => drop(chars.next()),
                '"' => in_string = !in_string,
                _ => {}
            }
        }
        out.push_str(code);
        if css && bytes.get(at + 1) == Some(&b'@') {
            // Razor escapes at-rules such as `@@media`.
            out.push('@');
            pos = at + 2;
            continue;
        }
        let (mut end, mut kind) = razor(src, at)?;
        if css && kind == Kind::Value {
            // `@Extra;` between declarations.
            let before = out.trim_end();
            let starts =
                before.is_empty() || before.ends_with(['{', '}', ';']) || before.ends_with("*/");
            let rest = &src[end..];
            let after = rest.trim_start_matches([' ', '\t']);
            if starts
                && (after.is_empty() || rest.starts_with([';', '}']) || after.starts_with('\n'))
            {
                kind = Kind::Lines;
            }
        }
        if kind == Kind::Lines && src[end..].starts_with(';') {
            end += 1;
        }
        let text = &src[at..end];
        let id = format!("{NAME}{}_", pieces.len());
        let width = text.lines().next().unwrap_or_default().chars().count();
        let name = if kind != Kind::Value {
            format!("/*{id}*/")
        } else if language == Language::Json && !in_string {
            format!("\"{}\"", wide(id, width))
        } else if css && src[end..].starts_with('%') {
            format!("{NUMBER}{:04}", pieces.len())
        } else {
            wide(id, width)
        };
        pieces.push(Piece {
            at: out.len(),
            text: text.into(),
            kind,
            indent: indentation(src, at).to_owned(),
            name,
        });
        out.push_str(&pieces[pieces.len() - 1].name);
        pos = end;
    }
    out.push_str(&src[pos..]);
    if pieces.is_empty() {
        return Some((out, pieces));
    }
    // Razor can print a quote into a string, so the string keeps the quotes it has.
    let count = pieces.len();
    let mut masked = String::with_capacity(out.len());
    let mut result: Vec<Piece> = Vec::with_capacity(count);
    let mut rest = pieces.into_iter().peekable();
    let mut last = 0;
    for span in scan(&out, language)?.strings {
        while let Some(mut piece) = rest.next_if(|piece| piece.at < span.start) {
            piece.at = masked.len() + piece.at - last;
            result.push(piece);
        }
        if rest.peek().is_none_or(|piece| piece.at >= span.end)
            || rest.peek().is_some_and(|piece| piece.at == span.start)
        {
            continue;
        }
        let mut text = String::new();
        let mut pos = span.start;
        let add = |code: &str, text: &mut String| {
            if css {
                text.push_str(&code.replace('@', "@@"));
            } else {
                text.push_str(code);
            }
        };
        while let Some(piece) = rest.next_if(|piece| piece.at < span.end) {
            add(out.get(pos..piece.at)?, &mut text);
            text.push_str(&piece.text);
            pos = piece.at + piece.name.len();
        }
        // Invalid JSON can end a string inside a name.
        add(out.get(pos..span.end)?, &mut text);
        masked.push_str(&out[last..span.start]);
        last = span.end;
        let name = wide(
            format!("{NAME}{}_", count + result.len()),
            text.chars().count() - 2,
        );
        result.push(Piece {
            at: masked.len(),
            name: format!("{quote}{name}{quote}"),
            text,
            kind: Kind::Text,
            indent: String::new(),
        });
        masked.push_str(&result[result.len() - 1].name);
    }
    for mut piece in rest {
        piece.at = masked.len() + piece.at - last;
        result.push(piece);
    }
    masked.push_str(&out[last..]);
    Some((masked, result))
}

/// Makes the name as wide as the original, so that lines break in the right place.
fn wide(name: String, width: usize) -> String {
    let missing = width.saturating_sub(name.len());
    name + &"_".repeat(missing)
}

/// The end of the Razor code that starts with this `@`.
fn razor(src: &str, at: usize) -> Option<(usize, Kind)> {
    let bytes = src.as_bytes();
    let letter = |pos: usize| {
        bytes
            .get(pos)
            .is_some_and(|c| c.is_ascii_alphabetic() || *c == b'_')
    };
    let word = |mut pos: usize| {
        while letter(pos) || bytes.get(pos).is_some_and(u8::is_ascii_digit) {
            pos += 1;
        }
        pos
    };
    match bytes.get(at + 1)? {
        b'@' => return Some((at + 2, Kind::Value)),
        b'*' => return Some((at + 2 + src[at + 2..].find("*@")? + 2, Kind::Comment)),
        b'{' => return Some((razor::balanced(bytes, at + 1, b'}')?, Kind::Lines)),
        b'(' => return Some((razor::balanced(bytes, at + 1, b')')?, Kind::Value)),
        _ if !letter(at + 1) => return None,
        // An address such as `me@example.com` is text.
        _ if at > 0 && bytes[at - 1].is_ascii_alphanumeric() => {
            return Some((at + 1, Kind::Value));
        }
        _ => {}
    }
    let mut end = word(at + 1);
    match &src[at + 1..end] {
        "if" | "for" | "foreach" | "while" | "switch" => {
            return Some((code_markup::statement(src, at)?, Kind::Lines));
        }
        "await" => {
            let start = end + 1;
            if bytes.get(end) != Some(&b' ') || !letter(start) {
                return None;
            }
            end = word(start);
        }
        "using" | "lock" | "try" | "do" | "section" | "code" | "functions" | "media" | "import"
        | "keyframes" | "supports" | "charset" | "layer" | "container" | "page" => return None,
        _ => {}
    }
    loop {
        let next = match bytes.get(end..) {
            Some([b'(', ..]) => razor::balanced(bytes, end, b')')?,
            Some([b'[', ..]) => razor::balanced(bytes, end, b']')?,
            Some([b'.', ..]) if letter(end + 1) => word(end + 1),
            Some([b'?', b'.', ..]) if letter(end + 2) => word(end + 2),
            _ => return Some((end, Kind::Value)),
        };
        end = next;
    }
}

type Spans = Vec<Range<usize>>;

#[derive(Default)]
struct Scan {
    strings: Spans,
    templates: Spans,
    comments: Spans,
}

fn scan(src: &str, language: Language) -> Option<Scan> {
    let mut found = Scan::default();
    if language == Language::Js {
        let allocator = Allocator::default();
        let kinds = [SourceType::mjs(), SourceType::cjs()];
        let parsed = kinds
            .into_iter()
            .map(|kind| Parser::new(&allocator, src, kind).parse())
            .find(|parsed| parsed.diagnostics.is_empty())?;
        found.visit_program(&parsed.program);
        let comments = parsed.program.comments.iter();
        found.comments = comments
            .map(|c| c.span.start as usize..c.span.end as usize)
            .collect();
        found.strings.sort_by_key(|span| span.start);
        return Some(found);
    }
    let bytes = src.as_bytes();
    let mut pos = 0;
    while pos < bytes.len() {
        let start = pos;
        if bytes[pos..].starts_with(b"/*") {
            pos += 2 + src[pos + 2..].find("*/")? + 2;
            found.comments.push(start..pos);
            continue;
        }
        pos += 1;
        if !matches!(bytes[start], b'"' | b'\'') {
            continue;
        }
        while *bytes.get(pos)? != bytes[start] {
            pos += 1 + usize::from(bytes[pos] == b'\\');
        }
        pos += 1;
        found.strings.push(start..pos);
    }
    Some(found)
}

impl<'a> Visit<'a> for Scan {
    fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
        self.strings
            .push(it.span.start as usize..it.span.end as usize);
    }

    fn visit_template_element(&mut self, it: &TemplateElement<'a>) {
        self.templates
            .push(it.span.start as usize..it.span.end as usize);
    }
}

impl Scan {
    /// The last character of the code before this position.
    fn before(&self, src: &str, mut at: usize) -> Option<usize> {
        loop {
            at = src[..at].trim_end().len();
            // A `//` comment can end with spaces.
            let next = self.comments.partition_point(|span| span.end < at);
            match self.comments.get(next) {
                Some(span) if span.start < at => at = span.start,
                _ => return Some(at - src[..at].chars().next_back()?.len_utf8()),
            }
        }
    }

    /// The first character of the code from this position.
    fn after(&self, src: &str, mut at: usize) -> Option<usize> {
        loop {
            at = src.len() - src[at..].trim_start().len();
            match self.comments.binary_search_by_key(&at, |span| span.start) {
                Ok(i) => at = self.comments[i].end,
                Err(_) => return (at < src.len()).then_some(at),
            }
        }
    }

    fn in_comment(&self, at: usize) -> bool {
        let next = self.comments.partition_point(|span| span.end <= at);
        self.comments.get(next).is_some_and(|span| span.start < at)
    }
}

/// Lines that start inside a literal. Their indentation is part of its value.
fn literal_lines(src: &str, language: Language) -> Option<Vec<usize>> {
    if language == Language::Json || !src.contains('`') && !src.contains("\\\n") {
        return Some(vec![]);
    }
    let found = scan(src, language)?;
    let mut kept = Vec::new();
    for span in found.strings.into_iter().chain(found.templates) {
        if src[span.clone()].contains('\n') {
            let first = src[..span.start].matches('\n').count();
            kept.extend((1..=src[span].matches('\n').count()).map(|n| first + n));
        }
    }
    kept.sort_unstable();
    Some(kept)
}

/// The spaces and tabs before the first character of this line, up to `at`.
fn indentation(src: &str, at: usize) -> &str {
    let line = &src[src[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

/// Puts the original text back. None if the code next to it changed in a way that could matter.
fn restore(before: &str, after: &str, pieces: &[Piece], language: Language) -> Option<String> {
    let css = language == Language::Css;
    if css && before.matches('@').count() != after.matches('@').count() {
        return None;
    }
    let mut spans = Vec::with_capacity(pieces.len());
    let (mut from, mut to) = (0, 0);
    for piece in pieces {
        let old = from + before[from..].find(&piece.name)?;
        let new = to + after[to..].find(&piece.name)?;
        (from, to) = (old + piece.name.len(), new + piece.name.len());
        spans.push((old..from, new..to));
    }
    let mut added = Vec::new();
    if !pieces.is_empty() {
        let (a, b) = (scan(before, language)?, scan(after, language)?);
        for (piece, (old, new)) in pieces.iter().zip(&spans) {
            let glued = |src: &str, span: &Range<usize>| {
                let word = |c: char| c.is_alphanumeric() || "-_.%#".contains(c);
                (
                    src[..span.start].ends_with(word),
                    src[span.end..].starts_with(word),
                )
            };
            match piece.kind {
                Kind::Text => continue,
                // Razor removes it, so `10@* note *@px` is one word.
                Kind::Comment if glued(before, old) != glued(after, new) => return None,
                Kind::Comment => continue,
                Kind::Value if a.in_comment(old.start) => continue,
                Kind::Value => {
                    // Without the space, Razor would read `@name (x)` as a call.
                    let joins = |src: &str, at: usize| {
                        src[at..].starts_with(|c: char| c.is_alphanumeric() || "_.([?!".contains(c))
                    };
                    // As a statement of its own, Razor does not continue on the next line.
                    let rest = a.after(before, old.end).filter(|&at| {
                        before[old.end..at].contains('\n')
                            && before[at..].starts_with(['(', '[', '`', '/'])
                    });
                    if language == Language::Js && rest.is_some() {
                        return None;
                    }
                    if joins(after, new.end) && !joins(before, old.end) {
                        return None;
                    }
                }
                Kind::Lines => {
                    let start = after[..new.start].rfind('\n').map_or(0, |i| i + 1);
                    let rest = after[new.end..].lines().next().unwrap_or_default();
                    if !after[start..new.start].trim().is_empty() || !rest.trim().is_empty() {
                        return None;
                    }
                }
            }
            let char_at = |src: &str, at: Option<usize>| {
                let c = at.and_then(|at| src[at..].chars().next());
                if c == Some('\'') { Some('"') } else { c }
            };
            // Razor can print anything, also the end of the code before it or the start of the
            // code after it. So a new semicolon or comma next to it goes away again.
            let previous = char_at(before, a.before(before, old.start));
            let at = b.before(after, new.start);
            if char_at(after, at) != previous {
                let at = at.filter(|&at| after[at..].starts_with([';', ',']))?;
                if char_at(after, b.before(after, at)) != previous {
                    return None;
                }
                added.push(at);
            }
            let next = char_at(before, a.after(before, old.end));
            let at = b.after(after, new.end);
            if char_at(after, at) != next {
                let at = at.filter(|&at| after[at..].starts_with([';', ',']))?;
                if char_at(after, b.after(after, at + 1)) != next {
                    return None;
                }
                // In CSS, a value can only end with its declaration.
                if !(css && piece.kind == Kind::Value && after[at..].starts_with(';')) {
                    added.push(at);
                }
            }
        }
        added.sort_unstable();
        added.dedup();
    }
    let mut added = added.into_iter().peekable();
    let mut out = String::with_capacity(after.len());
    let mut code = |out: &mut String, range: Range<usize>| {
        let mut pos = range.start;
        while let Some(at) = added.next_if(|&at| at < range.end) {
            out.push_str(&after[pos..at]);
            pos = at + 1;
        }
        let text = &after[pos..range.end];
        if css {
            out.push_str(&text.replace('@', "@@"));
        } else {
            out.push_str(text);
        }
    };
    let mut pos = 0;
    for (piece, (_, new)) in pieces.iter().zip(&spans) {
        code(&mut out, pos..new.start);
        pos = new.end;
        // Lines after the first move with it, unless they can be part of a string.
        let indent = indentation(after, new.start);
        let fixed = ["`", "\"\"\"", "@\"", "@$\"", "\\\n"];
        let movable = piece.kind != Kind::Text && !fixed.iter().any(|s| piece.text.contains(s));
        for (i, line) in piece.text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            match line.strip_prefix(piece.indent.as_str()) {
                Some(rest) if i > 0 && movable && !line.trim().is_empty() => {
                    out.push_str(indent);
                    out.push_str(rest);
                }
                _ => out.push_str(line),
            }
        }
    }
    code(&mut out, pos..after.len());
    Some(out)
}
