//! Markup inside C#, such as `item => @<b>@item.Name</b>` or a tag in an `@code` method.
//!
//! Neither grammar can parse the mix. Each piece of markup becomes a C# name, the file is formatted
//! as usual, and the pieces return formatted at the depth of the line where their name ended up.
use crate::Options;
use crate::razor::{self, Place};
use std::ops::Range;

const NAME: &str = "__t";
const BLOCKS: [&str; 5] = ["if", "for", "foreach", "while", "switch"];

struct Piece {
    range: Range<usize>,
    /// Stands for a whole statement rather than a value.
    statement: bool,
}

/// None if there is no such markup or it cannot be formatted safely.
pub fn format(src: &str, opts: &Options, place: Place) -> Option<String> {
    let keep = Place {
        keep: true,
        ..place
    };
    let out = attempt(src, opts, keep)?;
    if !crate::same_text(src, &out) {
        // Commas and modifiers can differ. The C# is checked on its own.
        let plain = attempt(src, &opts.whitespace_only()?, keep)?;
        if !crate::same_text(src, &plain) {
            return None;
        }
    }
    if place.keep || !razor::has_embedded(src) {
        return Some(out);
    }
    // The scripts are checked on their own.
    attempt(src, opts, place)
}

/// Whether the code already has a name such as `__t1`.
pub fn taken(src: &str, name: &str) -> bool {
    let mut parts = src.split(name).skip(1);
    parts.any(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

fn attempt(src: &str, opts: &Options, place: Place) -> Option<String> {
    // Each level is laid out twice, so the limit also bounds the time.
    if place.nesting >= 6 || taken(src, NAME) {
        return None;
    }
    let mut finder = Finder::new(src);
    finder.markup(0..src.len())?;
    let pieces = finder.pieces;
    if pieces.is_empty() {
        return None;
    }
    let layout = |piece: &Piece, depth, before| {
        let text = &src[piece.range.clone()];
        let (sign, text) = if piece.statement {
            ("", text)
        } else {
            text.split_at(1)
        };
        let place = Place {
            depth,
            before: before + sign.len(),
            nesting: place.nesting + 1,
            ..place
        };
        razor::format_at(text, opts, place).map(|s| format!("{sign}{s}"))
    };
    let mut masked = String::with_capacity(src.len());
    let mut names = Vec::with_capacity(pieces.len());
    let mut pos = 0;
    for (i, piece) in pieces.iter().enumerate() {
        // As wide as the first line of the markup, so that C# lines break in the right place.
        let first = layout(piece, 0, 0).ok()?;
        let width = first.lines().next()?.chars().count() - 2;
        let mut name = format!("{NAME}{i}");
        name.extend(std::iter::repeat_n('_', width.saturating_sub(name.len())));
        masked.push_str(&src[pos..piece.range.start]);
        masked.push_str(&name);
        // Formatted code loses the space. Ignored code and other text that stays as it is keeps it.
        masked.push_str(" ++");
        if piece.statement {
            masked.push(';');
        }
        names.push(name);
        pos = piece.range.end;
    }
    masked.push_str(&src[pos..]);

    let formatted = razor::format_plain(&masked, opts, place).ok()?;
    let mut out = String::with_capacity(formatted.len() + src.len());
    let mut rest = formatted.as_str();
    for (piece, name) in pieces.iter().zip(&names) {
        let (before, after) = rest.split_once(name.as_str())?;
        out.push_str(before);
        let line = out.rfind('\n').map_or(0, |i| i + 1);
        let blank = out[line..].len() - out[line..].trim_start_matches([' ', '\t']).len();
        let blank = &out[line..line + blank];
        let level = blank.len() / opts.indent.len().max(1);
        let kept = after.strip_prefix(" ++");
        let after = kept.or_else(|| after.strip_prefix("++"))?;
        let after = if piece.statement {
            after.strip_prefix(';')?
        } else {
            after
        };
        if kept.is_some() || line > 0 && blank != opts.indent.repeat(level) {
            // The code around it kept its own layout, so the markup does too.
            out.push_str(&src[piece.range.clone()]);
        } else {
            let level = if line == 0 { place.depth } else { level };
            let used = out[line..].trim_start().chars().count();
            out.push_str(&layout(piece, level, used).ok()?);
        }
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

/// The end of a block such as `@if (x) { … } else { … }`.
pub fn statement(src: &str, at: usize) -> Option<usize> {
    let finder = Finder {
        script: true,
        ..Finder::new(src)
    };
    finder.statement(at)
}

/// The end of an opening tag, from anywhere before its attributes.
pub fn opening(src: &str, at: usize) -> Option<usize> {
    Finder::new(src).opening(at).map(|(end, _)| end)
}

/// Like `opening`, but None if the text up to the `>` cannot be attributes, as in `a <b && c`.
pub fn attributes(src: &str, at: usize) -> Option<usize> {
    let finder = Finder {
        strict: true,
        ..Finder::new(src)
    };
    let next = finder.src.get(at)?;
    (next.is_ascii_whitespace() || b"/>".contains(next)).then_some(())?;
    finder.opening(at).map(|(end, _)| end)
}

struct Finder<'a> {
    src: &'a [u8],
    pieces: Vec<Piece>,
    level: usize,
    /// `'` starts a string as in JavaScript.
    script: bool,
    strict: bool,
}

impl<'a> Finder<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src: src.as_bytes(),
            pieces: vec![],
            level: 0,
            script: false,
            strict: false,
        }
    }

    fn at(&self, pos: usize, text: &str) -> bool {
        self.src[pos..].starts_with(text.as_bytes())
    }

    fn after(&self, pos: usize, text: &str) -> Option<usize> {
        let text = text.as_bytes();
        let found = self.src[pos..]
            .windows(text.len())
            .position(|w| w == text)?;
        Some(pos + found + text.len())
    }

    /// The start of the line.
    fn line(&self, pos: usize) -> usize {
        let found = self.src[..pos].iter().rposition(|&c| c == b'\n');
        found.map_or(0, |i| i + 1)
    }

    fn space(&self, mut pos: usize) -> usize {
        while self.src.get(pos).is_some_and(u8::is_ascii_whitespace) {
            pos += 1;
        }
        pos
    }

    fn word(&self, pos: usize) -> &str {
        let len = self.src[pos..]
            .iter()
            .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
            .count();
        std::str::from_utf8(&self.src[pos..pos + len]).unwrap_or_default()
    }

    fn tag(&self, pos: usize) -> bool {
        self.src.get(pos) == Some(&b'<')
            && self.src.get(pos + 1).is_some_and(u8::is_ascii_alphabetic)
    }

    /// Looks for C# in markup.
    fn markup(&mut self, range: Range<usize>) -> Option<()> {
        let mut pos = range.start;
        while pos < range.end {
            if self.at(pos, "@*") {
                pos = self.after(pos + 2, "*@")?;
            } else if self.at(pos, "<!--") {
                pos = self.after(pos + 4, "-->")?;
            } else if self.at(pos, "@@") {
                pos += 2;
            } else if self.src[pos] == b'@' {
                let mut end = pos + 1;
                let word = self.word(end);
                let members = matches!(word, "code" | "functions");
                end += word.len();
                while self.src.get(end) == Some(&b'.') && !self.word(end + 1).is_empty() {
                    end += 1 + self.word(end + 1).len();
                }
                let block = BLOCKS.contains(&word);
                if members || block {
                    end = self.space(end);
                }
                pos = match self.src.get(end) {
                    Some(b'{') if members || end == pos + 1 => self.code(end, b'}', members)?,
                    Some(b'(') => self.code(end, b')', false)?,
                    // Markup as a value in a place that is not covered here.
                    Some(b'<') if end == pos + 1 && self.tag(end) => return None,
                    _ => end,
                };
            } else {
                pos += 1;
            }
        }
        Some(())
    }

    /// Looks for markup in C#, from an opening bracket to the end of its partner.
    fn code(&mut self, open: usize, close: u8, members: bool) -> Option<usize> {
        self.level += 1;
        if self.level > 64 {
            return None;
        }
        let mut depth = 0;
        let mut last = b' ';
        let mut pos = open;
        loop {
            let c = *self.src.get(pos)?;
            if c.is_ascii_whitespace() {
                pos += 1;
                continue;
            }
            if self.at(pos, "//") {
                pos = self.after(pos, "\n")?;
                continue;
            }
            if self.at(pos, "/*") {
                pos = self.after(pos + 2, "*/")?;
                continue;
            }
            if c == b'#' && self.src[..pos].trim_ascii_end().len() < self.line(pos) {
                pos = self.after(pos, "\n")?; // `#region Don't`
                continue;
            }
            if self.at(pos, "@*") {
                pos = self.after(pos + 2, "*@")?;
                continue;
            }
            if c == b'"' || c == b'\'' {
                pos = self.literal(pos)?;
                last = c;
                continue;
            }
            if c == b'@' && self.tag(pos + 1) {
                let end = self.element(pos + 1)?;
                self.pieces.push(Piece {
                    range: pos..end,
                    statement: false,
                });
                last = b'>';
                pos = end;
                continue;
            }
            if b"{};:".contains(&last)
                && let Some(mut end) = self.statement(pos)
            {
                while let Some(next) = self.statement(self.space(end)) {
                    end = next;
                }
                if members {
                    self.pieces.push(Piece {
                        range: pos..end,
                        statement: true,
                    });
                } else {
                    // The Razor grammar reads these. Only the C# in them needs a look.
                    self.markup(pos..end)?;
                }
                last = b';';
                pos = end;
                continue;
            }
            if c == self.src[open] {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    self.level -= 1;
                    return Some(pos + 1);
                }
            }
            last = c;
            pos += 1;
        }
    }

    /// The end of a tag or a block such as `@if` that starts a statement here.
    fn statement(&self, pos: usize) -> Option<usize> {
        if self.tag(pos) {
            return self.element(pos);
        }
        if self.src.get(pos) != Some(&b'@') {
            return None;
        }
        let word = self.word(pos + 1);
        if !BLOCKS.contains(&word) {
            return None;
        }
        let block = |pos| {
            let head = self.space(pos);
            let head = self.pair(head, b'(', b')')?;
            self.pair(self.space(head), b'{', b'}')
        };
        let mut end = block(pos + 1 + word.len())?;
        if word != "if" {
            return Some(end);
        }
        loop {
            let next = self.space(end);
            if self.word(next) != "else" {
                break;
            }
            let next = self.space(next + 4);
            if self.word(next) == "if" {
                end = block(next + 2)?;
            } else {
                end = self.pair(next, b'{', b'}')?;
                break;
            }
        }
        Some(end)
    }

    fn pair(&self, start: usize, open: u8, close: u8) -> Option<usize> {
        if self.src.get(start) != Some(&open) {
            return None;
        }
        let mut depth = 0;
        let mut pos = start;
        loop {
            let c = *self.src.get(pos)?;
            pos = if c == b'"' || c == b'\'' {
                self.literal(pos)?
            } else if self.at(pos, "//") {
                self.after(pos, "\n")?
            } else if self.at(pos, "/*") {
                self.after(pos + 2, "*/")?
            } else if self.at(pos, "@*") {
                self.after(pos + 2, "*@")?
            } else {
                pos + 1
            };
            depth += usize::from(c == open);
            if c == close {
                depth -= 1;
                if depth == 0 {
                    return Some(pos);
                }
            }
        }
    }

    fn run(&self, pos: usize, byte: u8) -> usize {
        self.src[pos..].iter().take_while(|&&c| c == byte).count()
    }

    /// The end of a string or character. A lone `'` is an apostrophe in text.
    fn literal(&self, pos: usize) -> Option<usize> {
        if self.src[pos] == b'\'' {
            let escaped = self.src.get(pos + 1) == Some(&b'\\');
            let from = pos + 2 + usize::from(escaped);
            if self.script {
                let mut end = pos + 1;
                while let Some(&c) = self.src.get(end).filter(|&&c| c != b'\n') {
                    end += 1 + usize::from(c == b'\\');
                    if c == b'\'' {
                        return Some(end);
                    }
                }
            }
            let found = self.src.iter().skip(from).take(8).position(|&c| c == b'\'');
            return Some(found.map_or(pos + 1, |n| from + n + 1));
        }
        let prefix = self.src[..pos].iter().rev();
        let prefix = prefix.take_while(|c| b"$@".contains(c));
        let verbatim = prefix.clone().any(|&c| c == b'@');
        let holes = prefix.filter(|&&c| c == b'$').count();
        let quotes = self.run(pos, b'"');
        let raw = quotes >= 3 && !verbatim;
        let mut pos = pos + if raw { quotes } else { 1 };
        loop {
            let c = *self.src.get(pos)?;
            let count = match c {
                b'"' | b'{' => self.run(pos, c),
                _ => 1,
            };
            match c {
                b'"' if raw && count < quotes => pos += count,
                b'"' if raw => return Some(pos + count),
                b'"' if verbatim && count > 1 => pos += 2,
                b'"' => return Some(pos + 1),
                b'\\' if !raw && !verbatim => pos += 2,
                // `$"{{"` is a brace, and `$$"""{"""` too.
                b'{' if holes > 0 && (raw && count >= holes || !raw && count % 2 == 1) => {
                    pos = self.pair(pos + count - 1, b'{', b'}')?;
                }
                b'{' => pos += count,
                _ => pos += 1,
            }
        }
    }

    /// The end of the element that starts here, with its content and end tag.
    fn element(&self, start: usize) -> Option<usize> {
        let len = self.src[start + 1..]
            .iter()
            .take_while(|c| !c.is_ascii_whitespace() && !b"/>".contains(c))
            .count();
        let name = &self.src[start + 1..start + 1 + len];
        let (mut pos, closed) = self.opening(start + 1 + len)?;
        if closed || razor::void(std::str::from_utf8(name).ok()?) {
            return Some(pos);
        }
        let named = |pos: usize| {
            self.src[pos..].starts_with(name)
                && self
                    .src
                    .get(pos + len)
                    .is_some_and(|c| c.is_ascii_whitespace() || b"/>".contains(c))
        };
        let mut depth = 1;
        while pos < self.src.len() {
            if self.at(pos, "@*") {
                pos = self.after(pos + 2, "*@")?;
            } else if self.at(pos, "<!--") {
                pos = self.after(pos + 4, "-->")?;
            } else if self.at(pos, "</") && named(pos + 2) {
                pos = self.after(pos, ">")?;
                depth -= 1;
                if depth == 0 {
                    return Some(pos);
                }
            } else if self.src[pos] == b'<' && named(pos + 1) {
                let (end, closed) = self.opening(pos + 1 + len)?;
                depth += usize::from(!closed);
                pos = end;
            } else {
                pos += 1;
            }
        }
        None
    }

    /// From the attributes to the end of an opening tag, and whether it closes itself.
    fn opening(&self, mut pos: usize) -> Option<(usize, bool)> {
        let mut quote = None;
        loop {
            let c = *self.src.get(pos)?;
            if self.at(pos, "@(") {
                pos = self.pair(pos + 1, b'(', b')')?;
                continue;
            }
            // `<input @if (x) { <text>checked</text> } />`
            if self.at(pos, "@@") {
                pos += 2;
                continue;
            }
            if c == b'@'
                && !self.src[pos - 1].is_ascii_alphanumeric()
                && BLOCKS.contains(&self.word(pos + 1))
            {
                let head = self.space(pos + 1 + self.word(pos + 1).len());
                if self.src.get(head) == Some(&b'(') {
                    let end = self.pair(head, b'(', b')')?;
                    let block = self.src.get(self.space(end)) == Some(&b'{');
                    pos = if block { self.statement(pos)? } else { end };
                    continue;
                }
            }
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() {
                match c {
                    b'"' | b'\'' => quote = Some(c),
                    b'(' if self.strict => {
                        pos = self.pair(pos, b'(', b')')?;
                        continue;
                    }
                    b'<' | b'{' | b'}' | b')' | b';' if self.strict => return None,
                    b'>' => return Some((pos + 1, self.src[pos - 1] == b'/')),
                    _ => {}
                }
            }
            pos += 1;
        }
    }
}
