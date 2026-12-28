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

struct Piece {
    name: String,
    text: String,
    /// The indentation of the line it starts on.
    indent: String,
    /// A whole line of its own, such as an `@if` block.
    line: bool,
}

/// The formatted lines at this depth, or None if the code has to stay as it is.
pub fn block(src: &str, language: Language, opts: &Options, depth: usize) -> Option<String> {
    if src.trim().is_empty() || code_markup::taken(src, NAME) {
        return None;
    }
    let src = src.replace("\r\n", "\n");
    let (masked, pieces) = mask(&src, language)?;
    let prefix = opts.indent.repeat(depth);
    let embedded = Options {
        width: opts
            .width
            .saturating_sub(depth * opts.indent_width())
            .max(20),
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
    // An entity such as `&quot;` contains a semicolon.
    if value.trim().is_empty() || value.contains('&') || code_markup::taken(value, NAME) {
        return None;
    }
    let (mut masked, pieces) = mask(value, language)?;
    for piece in pieces.iter().filter(|piece| piece.line) {
        masked = masked.replace(&piece.name, &format!("\n{}\n", piece.name));
    }
    let wide = Options {
        width: 1_000_000,
        ..opts.clone()
    };
    let (head, tail) = match language {
        Language::Css => ("a {\n", "\n}"),
        _ => ("function a() {\n", "\n}"),
    };
    let formatted = web::attribute(
        &format!("{head}{}{tail}", masked.trim()),
        &wide,
        language.extension(),
    )
    .ok()?;
    let mut rows: Vec<_> = formatted.trim_end().lines().collect();
    if rows.len() < 3 || rows.remove(0) != head.trim_end() || rows.pop() != Some("}") {
        return None;
    }
    let mut parts = Vec::new();
    for row in rows {
        let part = row.strip_prefix(&opts.indent)?;
        if part.starts_with([' ', '\t']) || !part.ends_with([';', '/']) {
            return None;
        }
        parts.push(part);
    }
    // The last semicolon is optional.
    let ends = masked.trim_end().ends_with(';');
    if !ends && let Some(last) = parts.last_mut() {
        *last = last.strip_suffix(';').unwrap_or(last);
    }
    let joined = restore(&masked, &parts.join("\n"), &pieces, language)?;
    crate::same_text(value, &joined).then(|| joined.lines().map(str::to_owned).collect())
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
fn mask(src: &str, language: Language) -> Option<(String, Vec<Piece>)> {
    let bytes = src.as_bytes();
    let mut pieces: Vec<Piece> = Vec::new();
    let mut out = String::with_capacity(src.len());
    let mut pos = 0;
    while let Some(at) = src[pos..].find('@').map(|n| pos + n) {
        out.push_str(&src[pos..at]);
        if language == Language::Css && bytes.get(at + 1) == Some(&b'@') {
            // Razor escapes at-rules such as `@@media`.
            out.push('@');
            pos = at + 2;
            continue;
        }
        let (mut end, kind) = razor(src, at)?;
        let before = out.trim_end();
        let starts =
            before.is_empty() || before.ends_with(['{', '}', ';']) || before.ends_with("*/");
        let rest = &src[end..];
        let after = rest.strip_prefix(';').unwrap_or(rest);
        let after = after.trim_start_matches([' ', '\t']);
        let alone = starts && (after.is_empty() || after.starts_with(['\n', '}']));
        let line =
            kind == Kind::Block || kind == Kind::Value && alone && language != Language::Json;
        if line && rest.starts_with(';') {
            end += 1;
        }
        let text = &src[at..end];
        let indent = indentation(src, at).to_owned();
        let id = format!("{NAME}{}_", pieces.len());
        // As wide as the original, so that lines break in the right place.
        let pad = |name: String| {
            let width = text.lines().next().unwrap_or_default().chars().count();
            let missing = width.saturating_sub(name.len());
            name + &"_".repeat(missing)
        };
        let name = if line || kind == Kind::Comment {
            format!("/*{id}*/")
        } else if language == Language::Json && !in_string(&out) {
            format!("\"{}\"", pad(id))
        } else if language == Language::Css && src[end..].starts_with('%') {
            format!("98765{:04}", pieces.len())
        } else {
            pad(id)
        };
        out.push_str(&name);
        pieces.push(Piece {
            name,
            text: text.into(),
            indent,
            line,
        });
        pos = end;
    }
    out.push_str(&src[pos..]);
    if pieces.is_empty() {
        return Some((out, pieces));
    }
    // Razor can print a quote into a string, so the string keeps the quotes it has.
    let mut last = 0;
    let mut masked = String::with_capacity(out.len());
    for span in strings(&out, language)?.0 {
        let text = &out[span.clone()];
        if !pieces.iter().any(|piece| text.contains(&piece.name)) {
            continue;
        }
        let mut original = text.to_owned();
        for piece in &pieces {
            original = original.replacen(&piece.name, &piece.text, 1);
        }
        let mut name = format!("\"{NAME}{}_", pieces.len());
        name.push_str(&"_".repeat(original.chars().count().saturating_sub(name.len() + 1)));
        name.push('"');
        masked.push_str(&out[last..span.start]);
        masked.push_str(&name);
        last = span.end;
        pieces.push(Piece {
            name,
            text: original,
            indent: String::new(),
            line: false,
        });
    }
    masked.push_str(&out[last..]);
    pieces.retain(|piece| masked.contains(&piece.name));
    pieces.sort_by_key(|piece| masked.find(&piece.name));
    Some((masked, pieces))
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Value,
    Block,
    Comment,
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
        b'{' => return Some((razor::balanced(bytes, at + 1, b'}')?, Kind::Block)),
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
            return Some((code_markup::statement(src, at)?, Kind::Block));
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

fn in_string(json: &str) -> bool {
    let mut inside = false;
    let mut chars = json.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => drop(chars.next()),
            '"' => inside = !inside,
            _ => {}
        }
    }
    inside
}

type Spans = Vec<Range<usize>>;

/// All strings, and the strings and templates that go over several lines.
fn strings(src: &str, language: Language) -> Option<(Spans, Spans)> {
    let mut found = Strings::default();
    if language == Language::Js {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, src, SourceType::mjs()).parse();
        let script;
        let program = if parsed.diagnostics.is_empty() {
            &parsed.program
        } else {
            script = Parser::new(&allocator, src, SourceType::cjs()).parse();
            if !script.diagnostics.is_empty() {
                return None;
            }
            &script.program
        };
        found.visit_program(program);
    } else {
        let bytes = src.as_bytes();
        let mut pos = 0;
        while pos < bytes.len() {
            let start = pos;
            if bytes[pos..].starts_with(b"/*") {
                pos += 2 + src[pos + 2..].find("*/")? + 2;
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
            found.all.push(start..pos);
        }
    }
    let mut long = found.templates;
    long.extend(found.all.iter().cloned());
    long.retain(|span| src[span.clone()].contains('\n'));
    found.all.sort_by_key(|span| span.start);
    Some((found.all, long))
}

#[derive(Default)]
struct Strings {
    all: Spans,
    templates: Spans,
}

impl<'a> Visit<'a> for Strings {
    fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
        self.all.push(it.span.start as usize..it.span.end as usize);
    }

    fn visit_template_element(&mut self, it: &TemplateElement<'a>) {
        self.templates
            .push(it.span.start as usize..it.span.end as usize);
    }
}

/// Lines that start inside a literal. Their indentation is part of its value.
fn literal_lines(src: &str, language: Language) -> Option<Vec<usize>> {
    if language == Language::Json || !src.contains('`') && !src.contains("\\\n") {
        return Some(vec![]);
    }
    let mut kept = Vec::new();
    for span in strings(src, language)?.1 {
        let first = src[..span.start].matches('\n').count();
        kept.extend((1..=src[span].matches('\n').count()).map(|n| first + n));
    }
    kept.sort_unstable();
    Some(kept)
}

/// The spaces and tabs before the first character of this line, up to `at`.
fn indentation(src: &str, at: usize) -> &str {
    let line = &src[src[..at].rfind('\n').map_or(0, |i| i + 1)..at];
    &line[..line.len() - line.trim_start().len()]
}

fn restore(before: &str, after: &str, pieces: &[Piece], language: Language) -> Option<String> {
    let escaped = language == Language::Css && before.contains('@');
    if escaped && before.matches('@').count() != after.matches('@').count() {
        return None;
    }
    let text = |s: &str| {
        if escaped {
            s.replace('@', "@@")
        } else {
            s.to_owned()
        }
    };
    let mut out = String::with_capacity(after.len());
    let mut pos = 0;
    for piece in pieces {
        let old = before.find(&piece.name)?;
        let new = pos + after[pos..].find(&piece.name)?;
        let old_end = old + piece.name.len();
        let new_end = new + piece.name.len();
        out.push_str(&text(&after[pos..new]));
        pos = new_end;
        if piece.line {
            let start = after[..new].rfind('\n').map_or(0, |i| i + 1);
            let rest = after[new_end..].lines().next().unwrap_or_default();
            if !after[start..new].trim().is_empty() || !rest.trim().is_empty() {
                return None;
            }
        } else if !piece.name.starts_with("/*") {
            let next = |src: &str, at: usize| src[at..].trim_start().chars().next();
            let previous = |src: &str, at: usize| src[..at].trim_end().chars().next_back();
            let (a, b) = (next(before, old_end), next(after, new_end));
            let statement = matches!(previous(after, new), None | Some('{' | '}' | ';'));
            let added = matches!(b, Some(',')) || matches!(b, Some(';')) && !statement;
            // Without the space, Razor would read `@name (x)` as a call.
            let joins = |src: &str, at: usize| {
                src[at..].starts_with(|c: char| c.is_alphanumeric() || "_.([?!".contains(c))
            };
            if previous(before, old) != previous(after, new)
                || a != b && !added
                || joins(after, new_end) && !joins(before, old_end)
            {
                return None;
            }
        }
        // Lines after the first move with it.
        let to = indentation(after, new);
        let movable = !["`", "\"\"\"", "@\""]
            .iter()
            .any(|s| piece.text.contains(s));
        for (i, line) in piece.text.split('\n').enumerate() {
            if i > 0 {
                out.push('\n');
            }
            match line.strip_prefix(piece.indent.as_str()) {
                Some(rest) if i > 0 && movable && !line.trim().is_empty() => {
                    out.push_str(to);
                    out.push_str(rest);
                }
                _ => out.push_str(line),
            }
        }
    }
    out.push_str(&text(&after[pos..]));
    Some(out)
}
