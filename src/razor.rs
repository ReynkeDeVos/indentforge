use crate::embedded::{self, Language};
use crate::inline_ignore::{Directive, InlineIgnore, directive};
use crate::{Options, code_markup, csharp, usings};
use std::{cell::Cell, ops::Range};
use tree_sitter::{Node, Parser};

pub fn format(src: &str, opts: &Options) -> Result<String, String> {
    if !src.contains(['<', '@']) {
        return Ok(src.to_owned());
    }
    format_at(src, opts, Place::default())
}

/// Where a file or a piece of markup inside C# starts.
#[derive(Clone, Copy, Default)]
pub(crate) struct Place {
    pub depth: usize,
    /// Characters between the indentation and the first tag, such as `Row = item => @`.
    pub before: usize,
    /// Levels of markup inside C# inside markup.
    pub nesting: usize,
    /// Leave scripts and styles as written, so that nothing but whitespace changes.
    pub keep: bool,
    /// Formats a result again to check it.
    pub second: bool,
}

pub(crate) fn has_embedded(src: &str) -> bool {
    src.contains("<script") || src.contains("<style")
}

pub(crate) fn format_at(src: &str, opts: &Options, place: Place) -> Result<String, String> {
    code_markup::format(src, opts, place).map_or_else(|| format_plain(src, opts, place), Ok)
}

pub(crate) fn format_plain(src: &str, opts: &Options, place: Place) -> Result<String, String> {
    render(src, opts, place, Mask::None).or_else(|original| {
        let format = || {
            if let Ok(output) = recover(src, opts, place, Mask::Some) {
                return Ok(output);
            }
            let output = recover(src, opts, place, Mask::All)?;
            // These masks are guesses. A wrong one often shows up in a second pass.
            let second = Place {
                second: true,
                ..place
            };
            if !place.second && format_at(&output, opts, second)? != output {
                return Err(UNSTABLE.into());
            }
            Ok(output)
        };
        format().map_err(|_: String| original)
    })
}

const UNSTABLE: &str = "a second pass would change the result";

/// For whole pages that `format` refuses because of a comment before `else` or a byte order mark in
/// the middle.
pub fn format_rare(src: &str, opts: &Options) -> Result<String, String> {
    if src.starts_with('\u{feff}') || !src.contains('\u{feff}') && before_else(src).is_empty() {
        return Err("nothing to hide".into());
    }
    let format_rare = |src: &str| recover(src, opts, Place::default(), Mask::More);
    let output = format_rare(src)?;
    if format(&output, opts).or_else(|_| format_rare(&output))? != output {
        return Err(UNSTABLE.into());
    }
    Ok(output)
}

fn recover(src: &str, opts: &Options, place: Place, mask: Mask) -> Result<String, String> {
    let keep = Place {
        keep: true,
        ..place
    };
    let output = render(src, opts, keep, mask)?;
    if !crate::same_text(src, &output) {
        // Commas and modifiers can differ. The C# is checked on its own.
        let plain = opts.whitespace_only();
        let plain = plain
            .map(|plain| render(src, &plain, keep, mask))
            .transpose()?;
        if !plain.is_some_and(|plain| crate::same_text(src, &plain)) {
            return Err("formatting would change the text".into());
        }
    }
    if place.keep || !has_embedded(src) {
        return Ok(output);
    }
    // The scripts are checked on their own.
    render(src, opts, place, mask)
}

/// How much of a page is hidden from the grammar.
#[derive(Clone, Copy, PartialEq)]
enum Mask {
    None,
    /// Syntax that the grammar does not know.
    Some,
    /// Also text that can have another meaning elsewhere. Only for pages that fail without it.
    All,
    /// Also comments before `else` and byte order marks. Only in `format_rare`.
    More,
}

// For syntax the mixed grammar cannot represent, parse a byte-aligned view.
// All printing still slices the original source, including protected comments.
fn view(src: &str, mask: Mask) -> Vec<u8> {
    let all = matches!(mask, Mask::All | Mask::More);
    let mut bytes = src.as_bytes().to_vec();
    if mask == Mask::More {
        for (at, mark) in src.match_indices('\u{feff}') {
            // After a letter an `@` is text.
            let end = at + mark.len();
            let fill = if src[end..].starts_with('@') {
                b' '
            } else {
                b'x'
            };
            bytes[at..end].fill(fill);
        }
        for comments in before_else(src) {
            bytes[comments].fill(b' ');
        }
    }
    // The first text of a file starts with a letter in the grammar.
    if all
        && let Some(first) = bytes.iter().position(|b| !b.is_ascii_whitespace())
        && matches!(bytes[first], b'{' | b'"' | b'[' | b'(' | b'.' | b'#' | b'*')
    {
        bytes[first] = b'x';
    }
    let mut start = 0;
    for line in src.split_inclusive('\n') {
        let end = start + line.len();
        let text = line.trim();
        let name = text.split_whitespace().next().unwrap_or("");
        if (text.starts_with('[') && text.ends_with(']') && text.contains(": "))
            || matches!(
                name,
                "@using"
                    | "@inherits"
                    | "@inject"
                    | "@model"
                    | "@page"
                    | "@addTagHelper"
                    | "@removeTagHelper"
                    | "@tagHelperPrefix"
                    | "@typeparam"
            ) && !text.starts_with("@using (")
                && text.len() > name.len()
        {
            protect(
                &mut bytes
                    [start + line.len() - line.trim_start().len()..start + line.trim_end().len()],
            );
        }
        start = end;
    }
    // Damaged files can make every search run to the end of the file.
    let budget = Cell::new(64 * src.len() + 100_000);
    let spend = |from: usize, end: Option<usize>| {
        let cost = end.unwrap_or(src.len()).saturating_sub(from);
        budget.set(budget.get().saturating_sub(cost));
        end
    };
    let balanced = |bytes: &[u8], start: usize, close: u8| {
        if budget.get() == 0 {
            return None;
        }
        let end = balanced(bytes, start, close);
        budget.set(
            budget
                .get()
                .saturating_sub(end.unwrap_or(bytes.len()) - start),
        );
        end
    };
    let mut tag = 0..0;
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if rest.starts_with(b"<tbody>")
            && !src.contains("</tbody>")
            && rest.windows(8).any(|s| s == b"</table>")
        {
            protect(&mut bytes[i..i + 7]);
            i += 7;
            continue;
        }
        if rest.starts_with(b"\"//") {
            bytes[i + 1..i + 3].fill(b'x');
            i += 3;
            continue;
        }
        if (rest.starts_with(b"<script") || rest.starts_with(b"<style"))
            && let Some(len) = rest.windows(2).position(|w| w == b"</")
        {
            let tag = if rest.starts_with(b"<script") {
                b"</script>".as_slice()
            } else {
                b"</style>".as_slice()
            };
            if rest[len..].starts_with(tag) {
                i += len + tag.len();
                protect(&mut bytes[i - len - tag.len()..i]);
                continue;
            }
        }
        if all
            && (rest.starts_with(b"<!script") || rest.starts_with(b"<!style"))
            && budget.get() > 0
        {
            let end = if rest.starts_with(b"<!script") {
                b"</!script>".as_slice()
            } else {
                b"</!style>".as_slice()
            };
            let end = find(rest, end).map(|len| i + len + end.len());
            if let Some(end) = spend(i, end) {
                protect(&mut bytes[i..end]);
                i = end;
                continue;
            }
        }
        if (rest.starts_with(b"<!DOCTYPE ") || rest.starts_with(b"<!doctype "))
            && let Some(len) = rest.iter().position(|&b| b == b'>')
        {
            protect(&mut bytes[i..=i + len]);
            i += len + 1;
            continue;
        }
        if rest.starts_with(b"<") {
            if all && i >= tag.end && rest.starts_with(b"<!--") && budget.get() > 0 {
                let end = find(rest, b"-->").map(|len| i + len + 3);
                if let Some(end) = spend(i, end) {
                    i = end;
                    continue;
                }
            }
            let name = i + 1 + usize::from(rest.starts_with(b"<!"));
            let from =
                name + usize::from(rest.starts_with(b"</")) + usize::from(rest.starts_with(b"</!"));
            let count = bytes[from..]
                .iter()
                .take_while(|&&b| b.is_ascii_alphanumeric() || b == b'_' || b >= 128)
                .count();
            for c in &mut bytes[from..from + count] {
                if *c == b'_' || *c >= 128 {
                    *c = b'x';
                }
            }
            // Statements between or inside the attributes stay as they are. `i<count` is no tag.
            let mut at = name
                + bytes[name..]
                    .iter()
                    .take_while(|&&b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b) || b >= 128)
                    .count();
            if all
                && (bytes[name..].first())
                    .is_some_and(|&b| b.is_ascii_alphabetic() || b == b'_' || b >= 128)
                && i >= tag.end
                && !(i > 0
                    && (bytes[i - 1].is_ascii_alphanumeric() || b"_)]!".contains(&bytes[i - 1])))
                && budget.get() > 0
                && let Some(end) = spend(at, code_markup::attributes(src, at))
            {
                tag = i..end;
                while let Some(next) = bytes[at..end].iter().position(|&b| b == b'@') {
                    at += next;
                    let block = (budget.get() > 0)
                        .then(|| code_markup::statement(src, at))
                        .flatten()
                        .filter(|&block| block < end);
                    spend(at, block.or(Some(end)));
                    if let Some(block) = block {
                        bytes[at..block].fill(b'x');
                    }
                    at = block.unwrap_or(at + 1);
                }
            }
        }
        let rest = &bytes[i..];
        if rest.starts_with(b"@*")
            && let Some(n) = rest[2..].windows(2).position(|w| w == b"*@")
        {
            i += n + 4;
            continue;
        }
        if rest.starts_with(b"@section ")
            && let Some(n) = rest.iter().position(|&b| b == b'{')
            && let Some(end) = balanced(&bytes, i + n, b'}')
            && !bytes[i + n..end].contains(&b'<')
        {
            protect(&mut bytes[i..end]);
            i = end;
            continue;
        }
        if rest.starts_with(b"@code<") {
            bytes[i] = b'x';
            continue;
        }
        if (rest.starts_with(b"@code") && !rest.get(5).is_some_and(u8::is_ascii_alphabetic))
            || (rest.starts_with(b"@functions")
                && !rest.get(10).is_some_and(u8::is_ascii_alphabetic))
            || rest.starts_with(b"@{")
        {
            let n = 1 + rest[1..]
                .iter()
                .take_while(|c| c.is_ascii_alphabetic())
                .count();
            let open = i
                + n
                + rest[n..]
                    .iter()
                    .take_while(|c| c.is_ascii_whitespace())
                    .count();
            if bytes.get(open) == Some(&b'{')
                && let Some(end) = balanced(&bytes, open, b'}')
            {
                let body = &src[open + 1..end - 1];
                if body.contains('#')
                    || body.contains("@<")
                    || body.contains("</")
                    || body.contains("/>")
                    || body.contains(" union ")
                    || body.contains("@await ")
                    || csharp::block(body, &Options::default(), 1, n > 1).is_ok()
                {
                    protect(&mut bytes[i..end]);
                    i = end;
                    continue;
                }
            }
        }
        // `<!p>` turns tag helpers off for one element.
        if all
            && (rest.starts_with(b"<!") || rest.starts_with(b"</!"))
            && let name = rest.iter().position(|&b| b == b'!').unwrap_or(0)
            && rest.get(name + 1).is_some_and(u8::is_ascii_lowercase)
        {
            bytes[i + name] = b'x';
            i += name;
            continue;
        }
        // `switch` is C# here, but the grammar takes markup only in the cases of an `@switch`.
        if all
            && rest.starts_with(b"switch")
            && i > 0
            && bytes[i - 1].is_ascii_whitespace()
            && let Some(open) = condition(rest)
            && let Some(end) = balanced(&bytes, i + open, b')')
            && let Some(brace) = bytes[end..].iter().position(|b| !b.is_ascii_whitespace())
            && bytes[end + brace] == b'{'
            && let Some(close) = balanced(&bytes, end + brace, b'}')
            && src[end + brace..close]
                .lines()
                .any(|l| l.trim_start().starts_with(['<', '@']))
        {
            bytes[i - 1] = b'@';
            i += 6;
            continue;
        }
        // C# in the header of a statement may repeat the `@`: `@if (@Model.Open)`. Text can
        // contain `for (` too.
        if all
            && (rest[0] == b'@' || i > 0 && bytes[i - 1].is_ascii_whitespace())
            && let Some(open) = condition(rest)
            && let Some(end) = balanced(&bytes, i + open, b')')
            && (rest[0] == b'@' || bytes[end..].trim_ascii_start().starts_with(b"{"))
        {
            for at in i + open..end - 1 {
                if bytes[at] == b'@' && bytes[at + 1].is_ascii_alphabetic() {
                    bytes[at] = b'_';
                }
            }
            i += open;
            continue;
        }
        if all
            && !src
                .get(..i)
                .is_some_and(|before| before.ends_with(char::is_alphanumeric))
            && let Some(len) = implicit(rest, balanced)
        {
            let unquoted = i > 1
                && bytes[i - 1] == b'='
                && !bytes[i - 2].is_ascii_whitespace()
                && tag.contains(&i)
                && bytes
                    .get(i + len)
                    .is_some_and(|c| c.is_ascii_whitespace() || b"/>".contains(c))
                && spend(tag.start, Some(i)).is_some_and(|_| !quoted(&bytes[tag.start..i]));
            if unquoted {
                bytes[i..i + len].fill(b'x');
                bytes[i] = b'"';
                bytes[i + len - 1] = b'"';
            } else if verbatim(&bytes, i) || hole(&bytes, i) {
                bytes[i..i + len].fill(b'x');
            } else {
                bytes[i + 1..i + len].fill(b'x');
            }
            i += len;
            continue;
        }
        if rest.starts_with(b"@") {
            let name_len = 1 + rest[1..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(c))
                .count();
            if name_len > 1
                && rest[name_len..].starts_with(b"=")
                && i > 0
                && bytes[i - 1].is_ascii_whitespace()
            {
                bytes[i] = b'x';
                i += name_len;
                continue;
            }
            if name_len > 1
                && rest[name_len..].starts_with(b"[\"")
                && let Some(end) = balanced(&bytes, i + name_len, b']')
            {
                bytes[i + name_len + 1..end - 1].fill(b'x');
                i = end;
                continue;
            }
            let n = 1 + rest[1..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || **c == b'_')
                .count();
            if n > 1 && rest[n..].starts_with(b"!(") {
                bytes[i + n] = b'x';
                i += n;
                continue;
            }
            if n > 1
                && rest[n..].starts_with(b"='")
                && let Some(len) = rest[n + 2..].iter().position(|&c| c == b'\'')
            {
                bytes[i] = b'x';
                i += n + len + 3;
                continue;
            }
        }
        if rest.starts_with(b"@(")
            && let Some(end) = balanced(&bytes, i + 1, b')')
        {
            bytes[i + 2..end - 1].fill(b'x');
            i = end;
            continue;
        }
        if rest.starts_with(b"=@(")
            && let Some(end) = balanced(&bytes, i + 2, b')')
        {
            bytes[i + 1..end].fill(b'x');
            bytes[i + 1] = b'"';
            bytes[end - 1] = b'"';
            i = end;
            continue;
        }
        if bytes[i] == b'=' && i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
            let end = i
                + 1
                + rest[1..]
                    .iter()
                    .take_while(|&&c| c.is_ascii_alphanumeric() || b"@_.".contains(&c))
                    .count();
            if end == i + 2
                && rest[1].is_ascii_digit()
                && bytes
                    .get(end)
                    .is_some_and(|c| c.is_ascii_whitespace() || b"/>".contains(c))
            {
                bytes[i..end].fill(b'x');
                i = end;
                continue;
            }
            if end >= i + 3
                && bytes
                    .get(end)
                    .is_some_and(|c| c.is_ascii_whitespace() || b"/>".contains(c))
            {
                bytes[i + 1..end].fill(b'x');
                bytes[i + 1] = b'"';
                bytes[end - 1] = b'"';
                i = end;
                continue;
            }
        }
        if rest.starts_with(b"@@") {
            bytes[i..i + 2].fill(b'x');
        } else if rest.starts_with(b"@") && (verbatim(&bytes, i) || all && hole(&bytes, i)) {
            bytes[i] = b'_';
        }
        i += 1;
    }
    bytes
}

/// The comments between `}` and `else`, up to the `else`. The grammar ends an `@if` there, Razor does
/// not. This can also find text in a string, so the tree has to confirm it.
fn before_else(src: &str) -> Vec<Range<usize>> {
    let mut found = vec![];
    let mut pos = 0;
    while let Some(next) = src[pos..].find("@*") {
        let start = pos + next;
        let mut rest = &src[start..];
        while rest.starts_with("@*")
            && let Some(len) = rest[2..].find("*@")
        {
            rest = rest[len + 4..].trim_ascii_start();
        }
        let end = src.len() - rest.len();
        if end == start {
            break;
        }
        if src[..start].trim_ascii_end().ends_with('}')
            && rest
                .strip_prefix("else")
                .is_some_and(|rest| rest.starts_with(|c: char| c == '{' || c.is_ascii_whitespace()))
        {
            found.push(start..end);
        }
        pos = end;
    }
    found
}

/// Whether the braces and the `else` around these comments are what they look like.
fn confirmed(root: Node, src: &str) -> bool {
    let token = |at: usize, text: &str| {
        root.descendant_for_byte_range(at, at + text.len())
            .is_some_and(|n| n.kind() == text)
    };
    before_else(src).into_iter().all(|comments| {
        let brace = src[..comments.start].trim_ascii_end().len() - 1;
        token(brace, "}") && token(comments.end, "else")
    })
}

/// Whether the `@` here belongs to a C# name such as `@class`.
fn verbatim(bytes: &[u8], i: usize) -> bool {
    ["@class", "@readonly", "@operator", "@object"]
        .iter()
        .any(|name| bytes[i..].starts_with(name.as_bytes()))
        || bytes[..i]
            .trim_ascii_end()
            .last()
            .is_some_and(|c| b"(,?=!".contains(c))
}

/// Whether a quoted attribute is open at the end of this start of a tag.
fn quoted(tag: &[u8]) -> bool {
    let mut quote = None;
    for &c in tag {
        if quote == Some(c) {
            quote = None;
        } else if quote.is_none() && matches!(c, b'"' | b'\'') {
            quote = Some(c);
        }
    }
    quote.is_some()
}

/// The end of a block or an expression with brackets that starts at this `@` in a tag.
fn value(tag: &str, pos: usize) -> Option<(usize, bool)> {
    let bytes = tag.as_bytes();
    if tag[pos..].starts_with("@(") {
        return balanced(bytes, pos + 1, b')').map(|end| (end, false));
    }
    if tag[..pos].ends_with(char::is_alphanumeric) {
        return None;
    }
    let block = code_markup::statement(tag, pos).map(|end| (end, true));
    block.or_else(|| implicit(&bytes[pos..], balanced).map(|len| (pos + len, false)))
}

/// Whether the code in a tag is valid. If not, its end is a guess, and a wrong end could change the
/// spaces in the next value.
fn valid(tag: &str) -> bool {
    let opts = Options::default();
    let mut pos = 0;
    let mut attempts = 1000;
    while let Some(next) = tag[pos..].find('@') {
        pos += next;
        let rest = &tag[pos..];
        if rest.starts_with("@@") {
            pos += 2;
        } else if rest.starts_with("@*")
            && let Some(len) = rest.find("*@")
        {
            pos += len + 2;
        } else if let Some((end, block)) = value(tag, pos) {
            let ok = if block {
                render(&tag[pos..end], &opts, Place::default(), Mask::Some).is_ok()
            } else {
                csharp::expression(&tag[pos + 1..end], &opts).is_ok()
            };
            if !ok {
                return false;
            }
            pos = end;
        } else {
            attempts -= 1;
            if attempts == 0 {
                return false;
            }
            pos += 1;
        }
    }
    true
}

fn find(s: &[u8], part: &[u8]) -> Option<usize> {
    s.windows(part.len()).position(|w| w == part)
}

/// The position of the parenthesis after `@if`, `foreach` and the like.
fn condition(s: &[u8]) -> Option<usize> {
    let word = ["if", "foreach", "for", "while", "switch", "lock", "using"]
        .iter()
        .find(|word| s[usize::from(s[0] == b'@')..].starts_with(word.as_bytes()))?;
    let word = &s[..word.len() + usize::from(s[0] == b'@')];
    let open = word.len()
        + s[word.len()..]
            .iter()
            .take_while(|c| c.is_ascii_whitespace())
            .count();
    (s.get(open) == Some(&b'(')).then_some(open)
}

/// Whether this follows the `{` of an interpolated string, such as `$"{@Model.Id}"`.
fn hole(bytes: &[u8], i: usize) -> bool {
    let line = &bytes[i.saturating_sub(1000)..i];
    let line = &line[line.iter().rposition(|&c| c == b'\n').unwrap_or(0)..];
    line.ends_with(b"{")
        && line.windows(2).enumerate().any(|(at, w)| {
            let quotes = || line[at + 2..].iter().filter(|&&c| c == b'"').count();
            matches!(w, b"$\"" | b"@\"") && quotes() % 2 == 0
        })
}

/// The length of an expression such as `@item.Get(a, b)[0]`, when it has arguments.
fn implicit(s: &[u8], balanced: impl Fn(&[u8], usize, u8) -> Option<usize>) -> Option<usize> {
    let word = |at: usize| {
        let len = s[at..]
            .iter()
            .take_while(|&&c| c.is_ascii_alphanumeric() || c == b'_' || c >= 128)
            .count();
        (len > 0 && !s[at].is_ascii_digit()).then_some(at + len)
    };
    if !s.starts_with(b"@") {
        return None;
    }
    let mut end = word(1)?;
    if &s[1..end] == b"await" && s.get(end) == Some(&b' ') {
        end = word(end + 1)?;
    }
    let mut arguments = false;
    loop {
        let skip = usize::from(matches!(s.get(end), Some(b'?' | b'!')));
        end = match s.get(end + skip) {
            Some(b'.') if let Some(next) = s.get(end + skip + 1).and(word(end + skip + 1)) => next,
            Some(b'(') if s.get(end) != Some(&b'?') => balanced(s, end + skip, b')')?,
            Some(b'[') => balanced(s, end + skip, b']')?,
            _ => break,
        };
        arguments |= matches!(s[end - 1], b')' | b']');
    }
    (arguments && s.get(end) != Some(&b'=')).then_some(end)
}

fn protect(s: &mut [u8]) {
    if s.len() >= 4 {
        let n = s.len();
        s.fill(b'x');
        s[..2].copy_from_slice(b"@*");
        s[n - 2..].copy_from_slice(b"*@");
    }
}

/// The events of HTML elements that pages use as attributes.
fn event(name: &str) -> bool {
    const EVENTS: &str = " abort animationend animationiteration animationstart auxclick \
        beforeinput beforeprint beforetoggle beforeunload blur cancel canplay canplaythrough \
        change click close contextmenu copy cuechange cut dblclick drag dragend dragenter \
        dragleave dragover dragstart drop durationchange emptied ended error focus focusin \
        focusout formdata hashchange input invalid keydown keypress keyup languagechange load \
        loadeddata loadedmetadata loadstart message mousedown mouseenter mouseleave mousemove \
        mouseout mouseover mouseup offline online pagehide pageshow paste pause play playing \
        pointercancel pointerdown pointerenter pointerleave pointermove pointerout pointerover \
        pointerup popstate progress ratechange reset resize scroll scrollend search seeked \
        seeking select selectionchange selectstart stalled storage submit suspend timeupdate \
        toggle touchcancel touchend touchmove touchstart transitionend unload volumechange \
        waiting wheel ";
    name.strip_prefix("on")
        .is_some_and(|name| !name.contains(' ') && EVENTS.contains(&format!(" {name} ")))
}

/// What a script or style contains. None if that is not known or not supported.
fn language(tag: &[String]) -> Option<Language> {
    let css = match tag[0].as_str() {
        "<style" => true,
        "<script" => false,
        _ => return None,
    };
    let mut language = if css { Language::Css } else { Language::Js };
    for attribute in &tag[1..] {
        let attribute = attribute.to_ascii_lowercase();
        let (key, value) = attribute.split_once('=').unwrap_or((&attribute, ""));
        let value = value.trim_matches(['\'', '"']);
        match key {
            "type" if css => (value == "text/css").then_some(())?,
            "type" => {
                language = match value {
                    "" | "module" | "text/javascript" | "application/javascript" => Language::Js,
                    "application/json" | "importmap" | "speculationrules" => Language::Json,
                    _ if value.ends_with("+json") => Language::Json,
                    _ => return None,
                }
            }
            "language" if value == "javascript" => {}
            "src" | "language" => return None,
            // Could add any attribute, also a type.
            _ if key.starts_with('@') => return None,
            _ => {}
        }
    }
    Some(language)
}

pub(crate) fn balanced(bytes: &[u8], start: usize, close: u8) -> Option<usize> {
    let mut depth = 1;
    let mut pos = start + 1;
    while pos < bytes.len() {
        let ch = bytes[pos];
        pos += 1;
        if ch == bytes[start] {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(pos);
            }
        } else if ch == b'"' || (ch == b'\'' && !bytes[pos - 2].is_ascii_alphanumeric()) {
            while pos < bytes.len() {
                let next = bytes[pos];
                pos += 1;
                if next == b'\\' {
                    pos += 1;
                }
                if next == ch {
                    break;
                }
            }
        } else if ch == b'/' && bytes.get(pos) == Some(&b'/') {
            pos += bytes[pos..].iter().position(|c| *c == b'\n')?;
        } else if ch == b'/' && bytes.get(pos) == Some(&b'*') {
            pos += bytes[pos + 1..].windows(2).position(|w| w == b"*/")? + 3;
        }
    }
    None
}

fn render(src: &str, opts: &Options, place: Place, mask: Mask) -> Result<String, String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_razor_modern::LANGUAGE.into())
        .map_err(|e| e.to_string())?;
    let recover = mask != Mask::None;
    let all = matches!(mask, Mask::All | Mask::More);
    let more = mask == Mask::More;
    let mask = |src: &str| recover.then(|| view(src, mask));
    let masked = mask(src);
    let tree = parser
        .parse(masked.as_deref().unwrap_or(src.as_bytes()), None)
        .ok_or("Razor parsing failed")?;
    let root = tree.root_node();
    let unclear = Cell::new(false);
    let f = Formatter {
        src,
        opts,
        level: 0,
        before: place.before,
        keep: place.keep,
        recover,
        all,
        unclear: &unclear,
    };
    let nodes = children(root);
    if nodes
        .iter()
        .any(|&n| n.kind() == "razor_preservewhitespace_directive" && f.raw(n).ends_with("true"))
    {
        return Ok(src.to_owned());
    }
    if root.has_error() {
        check_errors(root, src)?;
    }
    if more && !confirmed(root, src) {
        return Err("Unsupported comment before `else`".into());
    }
    let output = f.content(0..src.len(), &nodes, place.depth, true, "")?;
    if unclear.get() {
        return Err("Unsupported expression in an attribute".into());
    }
    // Nothing else notices a hidden comment that was not printed.
    if masked.is_some() && src.matches("@*").count() != output.matches("@*").count() {
        return Err("formatting would lose a comment".into());
    }
    if output != src {
        let masked = mask(&output);
        let formatted = parser
            .parse(masked.as_deref().unwrap_or(output.as_bytes()), None)
            .ok_or("Razor reparse failed")?;
        if formatted.root_node().has_error() {
            check_errors(formatted.root_node(), &output)
                .map_err(|e| format!("Formatter produced {e}"))?;
        }
    }
    Ok(output)
}

/// Sorts the `@using` lines of a formatted page that follow each other, and drops the blank lines
/// between them.
pub fn sort_usings(src: String, opts: &Options) -> String {
    let using = |line: &str| line.starts_with("@using ");
    if !opts.sort_usings || !src.contains("@using ") {
        return src;
    }
    // Most pages are sorted, which the lines alone can show.
    let lines: Vec<_> = src.lines().collect();
    let sorted = lines
        .chunk_by(|a, b| (using(a) || a.is_empty()) && (using(b) || b.is_empty()))
        .all(|run| {
            let first = run.iter().position(|line| using(line)).unwrap_or(0);
            let last = run.iter().rposition(|line| using(line)).unwrap_or(0);
            let run = &run[first..=last];
            run.len() < 2
                || !run.contains(&"")
                    && !opts.separate_usings
                    && usings::order(run, opts)
                        .is_some_and(|order| order.is_sorted_by_key(|(i, _)| *i))
        });
    if sorted {
        return src;
    }
    sorted_usings(&src, opts).unwrap_or(src)
}

fn sorted_usings(src: &str, opts: &Options) -> Option<String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_razor_modern::LANGUAGE.into())
        .ok()?;
    let tree = parser.parse(src, None)?;
    let nodes = children(tree.root_node());
    let marker = |n: Node| {
        let text = src[n.byte_range()].strip_prefix("@*")?.strip_suffix("*@")?;
        match text.trim() {
            "@formatter:off" => Some(Directive::Start),
            "@formatter:on" => Some(Directive::End),
            text => directive(text),
        }
    };
    let mut ignore = InlineIgnore::default();
    let mut runs: Vec<Vec<Range<usize>>> = vec![vec![]];
    let mut siblings = nodes.iter().copied();
    while let Some(n) = siblings.next() {
        let ignored = ignore.end(n, &mut siblings, marker, || true).ok()?;
        let start = n.start_byte();
        let end = src[start..].find('\n').map_or(src.len(), |i| start + i);
        // The grammar does not know the semicolon.
        if src[n.byte_range()].trim() == ";" {
            continue;
        }
        if ignored.is_some()
            || n.kind() != "razor_using_directive"
            || start > 0 && !src[..start].ends_with('\n')
            || !src[start..end].starts_with("@using ")
        {
            runs.push(vec![]);
            continue;
        }
        let run = runs.last_mut()?;
        let gap = run.last().map_or("", |last| &src[last.end..start]);
        if !gap.trim().is_empty() {
            return None;
        }
        run.push(start..end);
    }
    let mut out = src.to_owned();
    for run in runs.iter().rev().filter(|run| run.len() > 1) {
        let lines: Vec<_> = run.iter().map(|line| src[line.clone()].trim()).collect();
        let Some(order) = usings::order(&lines, opts) else {
            continue;
        };
        let mut sorted = String::new();
        for (i, group) in order {
            if !sorted.is_empty() {
                sorted.push_str(if group { "\n\n" } else { "\n" });
            }
            sorted.push_str(lines[i]);
        }
        out.replace_range(run[0].start..run[run.len() - 1].end, &sorted);
    }
    Some(out)
}

fn check_errors(root: Node, src: &str) -> Result<(), String> {
    let mut stack = vec![root];
    while let Some(n) = stack.pop() {
        // The grammar requires a statement even in a legal empty Razor body.
        if n.is_missing()
            && n.kind() == ";"
            && n.parent().is_some_and(|p| p.kind() == "empty_statement")
        {
            continue;
        }
        // Qualified Blazor component names tokenize as a prefix and a simple name.
        if n.is_error()
            && n.prev_sibling().is_some_and(|prev| prev.kind() == "</")
            && src[n.byte_range()].ends_with('.')
            && src[n.byte_range()]
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '.' | '_'))
        {
            continue;
        }
        if n.is_error() || n.is_missing() {
            let at = n.start_position();
            return Err(format!(
                "Unsupported or invalid Razor at {}:{}",
                at.row + 1,
                at.column + 1
            ));
        }
        stack.extend(n.children(&mut n.walk()).filter(Node::has_error));
    }
    Ok(())
}

fn children(n: Node) -> Vec<Node> {
    n.children(&mut n.walk()).collect()
}

/// Without the `!` of `<!p>`.
fn tag_name(tag: &str) -> &str {
    tag.trim_start_matches(['<', '!'])
        .split([' ', '\n', '\t', '/', '>'])
        .next()
        .unwrap_or_default()
}

pub(crate) fn void(name: &str) -> bool {
    matches!(
        name,
        "area"
            | "base"
            | "br"
            | "col"
            | "embed"
            | "hr"
            | "img"
            | "input"
            | "link"
            | "meta"
            | "source"
            | "track"
            | "wbr"
    )
}

fn inline(name: &str) -> bool {
    matches!(
        name,
        "a" | "abbr"
            | "b"
            | "bdi"
            | "bdo"
            | "br"
            | "button"
            | "cite"
            | "code"
            | "data"
            | "del"
            | "dfn"
            | "em"
            | "i"
            | "img"
            | "input"
            | "ins"
            | "kbd"
            | "label"
            | "mark"
            | "output"
            | "q"
            | "s"
            | "samp"
            | "select"
            | "small"
            | "span"
            | "strong"
            | "sub"
            | "sup"
            | "svg"
            | "textarea"
            | "time"
            | "u"
            | "var"
            | "wbr"
    )
}

struct Formatter<'a> {
    src: &'a str,
    opts: &'a Options,
    level: usize,
    before: usize,
    keep: bool,
    recover: bool,
    /// The page needs `Mask::All`.
    all: bool,
    /// An attribute has an expression that is not valid, so its end is a guess.
    unclear: &'a Cell<bool>,
}

impl<'a> Formatter<'a> {
    fn raw(&self, n: Node) -> &'a str {
        &self.src[n.byte_range()]
    }

    fn line(&self, depth: usize) -> String {
        format!("\n{}", self.opts.indent.repeat(depth))
    }

    fn structural(&self, n: Node) -> bool {
        match n.kind() {
            "element" => !inline(tag_name(self.raw(n))),
            "razor_explicit_expression"
            | "razor_implicit_expression"
            | "razor_escape"
            | "razor_comment"
            | "html_comment" => false,
            _ => true,
        }
    }

    // Ordinary HTML text is absent from the syntax tree. Only replace gaps
    // consisting entirely of layout whitespace, never spaces in a text run.
    // `before` is the opening tag, if the content starts on the same line.
    fn content(
        &self,
        range: Range<usize>,
        nodes: &[Node],
        depth: usize,
        layout: bool,
        before: &str,
    ) -> Result<String, String> {
        let mut out = String::new();
        let mut pos = range.start;
        let marker = |i: usize| {
            let n = nodes[i];
            if n.kind() != "razor_comment" {
                return None;
            }
            let text = self.raw(n).strip_prefix("@*")?.strip_suffix("*@")?.trim();
            match text {
                "@formatter:off" => Some(Directive::Start),
                "@formatter:on" => Some(Directive::End),
                _ => directive(text),
            }
        };
        let mut ignore = InlineIgnore::default();
        let mut siblings = 0..nodes.len();
        while let Some(i) = siblings.next() {
            let n = nodes[i];
            // `view` gives a plain `switch` the space before it. In HTML it is only text.
            if n.kind() == "razor_switch"
                && self.raw(n).starts_with(char::is_whitespace)
                && !in_code(n)
            {
                return Err("Unsupported `switch` in text".into());
            }
            let gap = &self.src[pos..n.start_byte()];
            if layout && gap.trim_ascii().is_empty() {
                if i > 0
                    && (gap.contains('\n') || self.structural(nodes[i - 1]) || self.structural(n))
                {
                    if gap.matches('\n').count() > 1 {
                        out.push('\n');
                    }
                    out.push_str(&self.line(depth));
                } else if i > 0 {
                    out.push_str(gap);
                }
            } else {
                out.push_str(gap);
            }
            if let Some(j) = ignore.end(i, &mut siblings, marker, || {
                !matches!(n.kind(), "razor_comment" | "html_comment" | "comment")
            })? {
                // Razor checks matching tags and nesting during rendering.
                for &child in &nodes[i..=j] {
                    self.node(child, depth)?;
                }
                pos = nodes[j].end_byte();
                out.push_str(&self.src[n.start_byte()..pos]);
            } else {
                let place = self.position(before, &out, depth);
                let text = if matches!(
                    n.kind(),
                    "razor_explicit_expression" | "razor_implicit_expression"
                ) {
                    self.expression(n, place)
                } else {
                    self.node(n, place.map_or(depth, |(depth, _)| depth))?
                };
                out.push_str(&text);
                pos = n.end_byte();
            }
        }
        let tail = &self.src[pos..range.end];
        if !layout || !tail.trim_ascii().is_empty() {
            out.push_str(tail);
        }
        Ok(out)
    }

    /// The depth of the last line and the room for an expression there. Text keeps its own
    /// indentation, which says nothing about the depth if it is uneven.
    fn position(&self, before: &str, out: &str, depth: usize) -> Option<(usize, usize)> {
        let joined;
        let out = if out.contains('\n') {
            out
        } else {
            joined = format!("{before}{out}");
            &joined
        };
        let (depth, text) = match out.rsplit_once('\n') {
            None => (depth, out),
            Some((_, line)) => {
                let text = line.trim_start();
                let indent = &line[..line.len() - text.len()];
                let depth = indent.len() / self.opts.indent.len().max(1);
                if indent != self.opts.indent.repeat(depth) {
                    return None;
                }
                (depth, text)
            }
        };
        // Also counts the `@()` around it.
        let used = self.opts.indent_width() * depth + text.chars().count() + 3;
        Some((depth, self.opts.width.saturating_sub(used)))
    }

    fn node(&self, n: Node, depth: usize) -> Result<String, String> {
        if self.level >= 128 {
            return Err("Razor nesting exceeds 128 levels".into());
        }
        let child = Formatter {
            level: self.level + 1,
            ..*self
        };
        let raw = self.raw(n);
        match n.kind() {
            "razor_comment" if self.recover && raw.starts_with('<') => {
                Ok(self.protected(n, depth).unwrap_or_else(|| raw.into()))
            }
            "razor_comment" if self.recover && raw.ends_with('}') => {
                if let Some((head, body)) = raw[..raw.len() - 1].split_once('{')
                    && matches!(head.trim(), "@code" | "@functions" | "@")
                    && let Ok(code) = csharp::block(body, self.opts, depth + 1, head.trim() != "@")
                    && !code.is_empty()
                {
                    let sep = if head.trim() == "@" {
                        String::new()
                    } else if self.opts.brace_new_line.types {
                        self.line(depth)
                    } else {
                        " ".into()
                    };
                    return Ok(format!(
                        "{}{sep}{{\n{code}{}}}",
                        head.trim(),
                        self.line(depth)
                    ));
                }
                Ok(raw.into())
            }
            "element" => child.element(n, depth),
            "block" => child.control(n, depth),
            _ if statement_block(n) => child.control(n, depth),
            "razor_explicit_expression" | "razor_implicit_expression" => {
                Ok(self.expression(n, None))
            }
            "razor_if"
            | "razor_else_if"
            | "razor_else"
            | "razor_switch"
            | "razor_for"
            | "razor_foreach"
            | "razor_while"
            | "razor_do_while"
            | "razor_try"
            | "razor_catch"
            | "razor_finally"
            | "razor_section"
            | "razor_block"
            | "razor_compound_using"
            | "razor_lock" => child.control(n, depth),
            kind if kind.ends_with("_directive") => {
                let head = n
                    .child(1)
                    .map_or(raw.len(), |c| c.end_byte() - n.start_byte());
                let (prefix, args) = raw.split_at(head);
                Ok(if args.is_empty() {
                    raw.to_owned()
                } else {
                    let args = args.trim();
                    let code = self.directive(kind, args);
                    format!("{prefix} {}", code.as_deref().unwrap_or(args))
                })
            }
            _ => Ok(raw.into()),
        }
    }

    /// The C# of a directive such as `@inject`, formatted as part of a member that it fits into.
    fn directive(&self, kind: &str, args: &str) -> Option<String> {
        let name = args.split_whitespace().next()?;
        let (before, after) = match kind {
            "razor_inject_directive" => (String::new(), ";"),
            "razor_attribute_directive" => (String::new(), "\nint x;"),
            "razor_model_directive" | "razor_inherits_directive" | "razor_implements_directive" => {
                (String::new(), " x;")
            }
            "razor_typeparam_directive" if args.contains(" where ") => {
                (format!("class X<{name}>"), ";")
            }
            _ => return None,
        };
        let args = if before.is_empty() {
            args
        } else {
            args.strip_prefix(name)?
        };
        let opts = Options {
            width: 1_000_000,
            ..self.opts.whitespace_only().unwrap_or(self.opts.clone())
        };
        let code = csharp::block(&format!("{before}{args}{after}"), &opts, 0, true).ok()?;
        let code = code.strip_prefix(&before)?.strip_suffix(after)?;
        let name = if before.is_empty() { "" } else { name };
        (!code.contains('\n') && crate::same_text(args, code)).then(|| format!("{name}{code}"))
    }

    fn parens(&self, inner: &str) -> String {
        let space = if self.opts.space_in_expressions && !inner.is_empty() {
            " "
        } else {
            ""
        };
        format!("({space}{inner}{space})")
    }

    /// `wrap` is the depth of the line and the room on it. Without it, everything stays on one line.
    fn expression(&self, n: Node, wrap: Option<(usize, usize)>) -> String {
        let src = self.raw(n);
        let Some((before, expr)) = src.split_once('@') else {
            return src.into();
        };
        if !expr.contains(['(', '[']) || expr.contains("//") {
            return src.into();
        }
        let formatted =
            if let Some(inner) = expr.strip_prefix('(').and_then(|s| s.strip_suffix(')')) {
                let conditional = children(n)
                    .iter()
                    .any(|c| c.kind() == "conditional_expression");
                self.csharp(inner, wrap, conditional)
                    .map(|s| self.parens(s.trim()))
            } else {
                // A space would end the expression.
                let opts = Options {
                    space_before_call: false,
                    space_before_brackets: false,
                    space_before_dot: false,
                    space_after_dot: false,
                    ..self.opts.clone()
                };
                // One that was written over several lines breaks again, inside its brackets only.
                wrap.filter(|_| expr.contains('\n'))
                    .and_then(|wrap| {
                        let f = Formatter {
                            opts: &opts,
                            ..*self
                        };
                        f.csharp(expr, Some(wrap), false).ok()
                    })
                    .filter(|s| {
                        let whole = format!("@{s}");
                        implicit(whole.as_bytes(), balanced) == Some(whole.len())
                    })
                    .map_or_else(|| csharp::expression(expr, &opts), Ok)
            };
        match formatted {
            Ok(expr) => format!("{before}@{expr}"),
            Err(_) => src.into(),
        }
    }

    fn csharp(
        &self,
        src: &str,
        wrap: Option<(usize, usize)>,
        conditional: bool,
    ) -> Result<String, String> {
        let line = csharp::expression(src, self.opts)?;
        let Some((depth, room)) = wrap else {
            return Ok(line);
        };
        let length = line.chars().count();
        let whole = self
            .opts
            .width
            .saturating_sub(self.opts.indent_width() * depth);
        // Near the end of a line, breaking a short expression gives many tiny lines.
        let late = room * 2 < length || room < self.opts.width / 5;
        if line.contains('\n') || length <= room || (length <= whole && late) {
            return Ok(line);
        }
        let wrapped = csharp::wrapped_expression(src, self.opts, depth, whole - room.min(whole));
        Ok(match wrapped {
            // The condition itself does not fit here, so breaking it would not help.
            Ok(s)
                if conditional
                    && length <= whole
                    && !s
                        .lines()
                        .nth(1)
                        .is_some_and(|l| l.trim_start().starts_with('?')) =>
            {
                line
            }
            Ok(s) => s.trim_start().into(),
            Err(_) => line,
        })
    }

    fn attribute(&self, n: Node, wrap: Option<(usize, usize)>) -> String {
        let raw = self.raw(n);
        if n.kind() == "razor_comment" {
            return raw.into();
        }
        if n.kind() != "razor_html_attribute" {
            return self.expression(n, wrap);
        }
        let Some((name, value)) = raw.split_once('=') else {
            return raw.into();
        };
        let value = value.trim();
        let Some(inner) = value.strip_prefix('"').and_then(|s| s.strip_suffix('"')) else {
            return raw.into();
        };
        // These hold plain text, all other directive attributes hold C#.
        let name = name.trim();
        let used = name.len() + if inner.starts_with('@') { 5 } else { 2 };
        let wrap = wrap.map(|(depth, room)| (depth, room.saturating_sub(used)));
        let text = name == "@formname" || name.ends_with(":event") || name.ends_with(":format");
        let expr = if text || inner.starts_with('@') {
            n.child(2)
                .and_then(|c| c.named_child(0))
                .filter(|&n| {
                    let kinds = ["razor_explicit_expression", "razor_implicit_expression"];
                    self.raw(n) == inner && kinds.contains(&n.kind())
                })
                .map(|n| self.expression(n, wrap))
        } else {
            self.csharp(inner, wrap, false).ok()
        };
        format!("{name}=\"{}\"", expr.as_deref().unwrap_or(inner))
    }

    // Attribute names and text are hidden tokens. Use the grammar's expression
    // boundaries so quotes and spaces in C# never delimit HTML attributes.
    fn opening(
        &self,
        range: Range<usize>,
        nodes: &[Node],
        end: &str,
        depth: usize,
    ) -> (String, Option<Language>) {
        let as_is = || {
            let tag = &self.src[range.start..range.end + end.len()];
            (tag.to_owned(), None)
        };
        let Some(mut chunks) = self.attributes(range.clone(), nodes, None) else {
            return as_is();
        };
        let code: Vec<_> = chunks[1..]
            .iter()
            .map(|chunk| self.code(&chunks[0], chunk))
            .collect();
        for (chunk, code) in chunks[1..].iter_mut().zip(&code) {
            if let Some((name, parts)) = code {
                *chunk = format!("{name}=\"{}\"", parts.join(" "));
            }
        }
        let language = language(&chunks);
        let close = if end == "/>" { " />" } else { ">" };
        let width = self.opts.indent_width() * depth
            + if range.start == 0 { self.before } else { 0 }
            + chunks.iter().map(|s| s.chars().count()).sum::<usize>()
            + chunks.len()
            - 1
            + close.len();
        if !self.opts.wrap_attributes || width <= self.opts.width {
            return (chunks.join(" ") + close, language);
        }
        // Each attribute has its own line now. Break the C# in those that are still too long.
        let Some(mut wrapped) = self.attributes(range.clone(), nodes, Some(depth + 1)) else {
            return as_is();
        };
        let room = self
            .opts
            .width
            .saturating_sub(self.opts.indent_width() * (depth + 1));
        for (i, code) in code.into_iter().enumerate() {
            let Some((name, parts)) = code else {
                continue;
            };
            let line = &chunks[i + 1];
            let fits = line.chars().count() <= room;
            if fits || name != "style" || parts.len() < 2 {
                // The C# in a longer one has been wrapped.
                if fits || !line.contains('@') {
                    wrapped[i + 1] = line.clone();
                }
                continue;
            }
            let inner = self.line(depth + 2);
            wrapped[i + 1] = format!(
                "style=\"{inner}{}{}\"",
                parts.join(&inner),
                self.line(depth + 1)
            );
        }
        let chunks = wrapped;
        (chunks.join(&self.line(depth + 1)) + close, language)
    }

    /// The parts of `style="…"` or an event such as `onclick="…"`.
    fn code(&self, tag: &str, attribute: &str) -> Option<(String, Vec<String>)> {
        let (name, value) = attribute.split_once("=\"")?;
        let language = if name == "style" {
            Language::Css
        } else if tag[1..].starts_with(|c: char| c.is_ascii_lowercase()) && event(name) {
            Language::Js
        } else {
            return None;
        };
        let parts = embedded::attribute(value.strip_suffix('"')?, language, self.opts)?;
        Some((name.to_owned(), parts))
    }

    /// None if the tag has to stay as it is.
    fn attributes(
        &self,
        range: Range<usize>,
        nodes: &[Node],
        wrap: Option<usize>,
    ) -> Option<Vec<String>> {
        let mut chunks = Vec::new();
        let mut word = String::new();
        let mut quote = None;
        let mut pos = range.start;
        if self.all && !valid(&self.src[range.clone()]) {
            self.unclear.set(true);
            return None;
        }
        // Where the name of an attribute starts in `word`.
        let mut name = 0;
        let mut atoms = nodes
            .iter()
            .filter(|n| n.kind().starts_with("razor_"))
            .peekable();
        while pos < range.end {
            if let Some(&&n) = atoms.peek()
                && n.start_byte() == pos
            {
                let wrap = wrap.map(|depth| {
                    let used = self.opts.indent_width() * depth + word.chars().count();
                    // Expressions also need `@()` and the closing quote.
                    let used = used
                        + if n.kind() == "razor_html_attribute" {
                            1
                        } else {
                            4
                        };
                    (depth, self.opts.width.saturating_sub(used))
                });
                word.push_str(&self.attribute(n, wrap));
                if n.kind() == "razor_html_attribute" {
                    name = word.len();
                }
                pos = n.end_byte();
                atoms.next();
                continue;
            }
            // The recovery tree can hide a whole unquoted lambda behind a
            // placeholder. Keep its spaces and nested quotes inside one attribute.
            if self.recover
                && !self.all
                && self.src[pos..range.end].starts_with("@(")
                && let Some(end) = balanced(self.src.as_bytes(), pos + 1, b')')
                && end <= range.end
            {
                word.push_str(&self.src[pos..end]);
                pos = end;
                while atoms.peek().is_some_and(|atom| atom.start_byte() < end) {
                    atoms.next();
                }
                continue;
            }
            let rest = &self.src[..range.end];
            if self.all && rest[pos..].starts_with("@@") {
                word.push_str("@@");
                pos += 2;
                continue;
            }
            if self.all
                && rest[pos..].starts_with('@')
                && let Some((end, _)) = value(rest, pos)
            {
                word.push_str(&self.src[pos..end]);
                pos = end;
                while atoms.peek().is_some_and(|atom| atom.start_byte() < end) {
                    atoms.next();
                }
                continue;
            }
            let ch = self.src[pos..].chars().next().unwrap();
            pos += ch.len_utf8();
            if quote == Some(ch) {
                quote = None;
                name = word.len() + 1;
            } else if quote.is_none() {
                if ch == '"' || ch == '\'' {
                    // Only the first `=` after a name starts a value. In `a="b"//" c="d"` nobody
                    // knows where the next value starts.
                    let name = word.get(name..)?.strip_suffix('=')?;
                    if name.trim_start_matches('/').is_empty() || name.contains('=') {
                        return None;
                    }
                    quote = Some(ch);
                } else if ch.is_ascii_whitespace() {
                    let rest = self.src[pos..range.end].trim_ascii_start();
                    pos = range.end - rest.len();
                    if !word.is_empty() && !word.ends_with('=') && !rest.starts_with('=') {
                        chunks.push(std::mem::take(&mut word));
                        name = 0;
                    }
                    continue;
                }
            }
            word.push(ch);
        }
        if !word.is_empty() {
            chunks.push(word);
        }
        quote.is_none().then_some(chunks)
    }

    /// The body of a script or style with the line breaks around it.
    fn embedded(&self, body: &str, language: Option<Language>, depth: usize) -> String {
        let language = language.filter(|_| !self.keep);
        match language.and_then(|l| embedded::block(body, l, self.opts, depth + 1)) {
            Some(code) => format!("\n{code}{}", self.line(depth)),
            _ => body.into(),
        }
    }

    /// A script or style that the recovery tree hides behind a comment.
    fn protected(&self, n: Node, depth: usize) -> Option<String> {
        let raw = self.raw(n);
        let open = code_markup::opening(raw, raw.find(|c: char| !c.is_alphabetic() && c != '<')?)?;
        let close = raw.rfind("</")?;
        let tag = n.start_byte()..n.start_byte() + open - 1;
        let language = self
            .attributes(tag, &[], None)
            .and_then(|tag| language(&tag));
        let body = self.embedded(raw.get(open..close)?, language, depth);
        Some(format!("{}{body}{}", &raw[..open], &raw[close..]))
    }

    fn element(&self, n: Node, depth: usize) -> Result<String, String> {
        let raw = self.raw(n);
        let name = tag_name(raw);
        let nodes = children(n);
        let Some(i) = nodes.iter().position(|c| matches!(c.kind(), ">" | "/>")) else {
            return Ok(raw.into());
        };
        let open = nodes[i];
        let (mut out, language) = self.opening(
            n.start_byte()..open.start_byte(),
            &nodes[..i],
            open.kind(),
            depth,
        );
        let Some(j) = nodes.iter().rposition(|c| c.kind() == "</") else {
            out.push_str(&self.src[open.end_byte()..n.end_byte()]);
            return Ok(out);
        };
        let range = open.end_byte()..nodes[j].start_byte();
        let body = &self.src[range.clone()];
        let body_nodes = &nodes[i + 1..j];
        let closing = &self.src[range.end..n.end_byte()];
        let end_name = closing[2..closing.len() - 1].trim();
        if !name.eq_ignore_ascii_case(tag_name(end_name))
            || raw.starts_with("<!") != end_name.starts_with('!')
        {
            return Err(format!("Mismatched end tag {closing} for <{name}>"));
        }
        match name {
            "pre" | "textarea" | "code" | "svg" | "title" => out.push_str(body),
            // Often wraps loose text, where every space counts. On lines of its own it is a block.
            "text"
                if !(body.trim_start_matches([' ', '\t']).starts_with('\n')
                    && body.trim_end_matches([' ', '\t']).ends_with('\n')) =>
            {
                out.push_str(body)
            }
            "script" | "style" => {
                out.push_str(&self.embedded(body, language, depth));
            }
            _ => {
                let mut pos = range.start;
                let only_nodes = body_nodes.iter().all(|child| {
                    let gap = &self.src[pos..child.start_byte()];
                    pos = child.end_byte();
                    gap.trim_ascii().is_empty()
                }) && self.src[pos..range.end].trim_ascii().is_empty();
                let layout = only_nodes
                    && !body_nodes.is_empty()
                    && (body_nodes.iter().any(|&c| self.structural(c))
                        || (body.starts_with('\n')
                            && body.trim_end_matches([' ', '\t']).ends_with('\n')
                            && !inline(name))
                        || (!inline(name)
                            && !matches!(
                                name,
                                "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "td" | "th"
                            )
                            && body_nodes.iter().any(|n| n.kind() == "element")));
                if layout {
                    out.push_str(&self.line(depth + 1));
                }
                let content = self.content(
                    range,
                    body_nodes,
                    depth + usize::from(layout),
                    layout,
                    if layout { "" } else { &out },
                )?;
                out.push_str(&content);
                if layout {
                    out.push_str(&self.line(depth));
                }
            }
        }
        out.push_str(closing);
        Ok(out)
    }

    fn header(&self, raw: &str, depth: usize) -> String {
        let header = raw.trim();
        let (prefix, code) = if let Some(s) = header.strip_prefix('@') {
            ("@", s)
        } else if let Some(s) = header.strip_prefix("else") {
            ("else ", s.trim_start())
        } else {
            ("", header)
        };
        if !code.contains('(') {
            return header.into();
        }
        // Formatting a complete statement also covers for initializers, tuple
        // deconstruction and using declarations, which aren't expressions.
        // A catch clause is only valid after a try block.
        let catch = code.starts_with("catch");
        let statement = format!("{}{code} {{}}", if catch { "try {}" } else { "" });
        if let Ok(formatted) = csharp::block(&statement, self.opts, depth, false)
            && let Some((head, _)) = formatted.rsplit_once('{')
        {
            let start = if catch {
                head.find('}').map_or(0, |i| i + 1)
            } else {
                0
            };
            return format!("{prefix}{}", head[start..].trim());
        }
        header.into()
    }

    fn control(&self, n: Node, depth: usize) -> Result<String, String> {
        let mut nodes = children(n);
        if statement_block(n) {
            let Some(block) = nodes.iter().position(|n| n.kind() == "block") else {
                return Ok(self.raw(n).into());
            };
            let parts = children(nodes[block]);
            nodes.splice(block..=block, parts);
        }
        let Some(open) = nodes.iter().position(|c| c.kind() == "{") else {
            return Ok(self.raw(n).into());
        };
        let Some(close) = nodes.iter().rposition(|c| c.kind() == "}") else {
            return Ok(self.raw(n).into());
        };
        let mut out = self.header(&self.src[n.start_byte()..nodes[open].start_byte()], depth);
        let members = matches!(out.as_str(), "@code" | "@functions");
        if out != "@" {
            let braces = &self.opts.brace_new_line;
            let own_line = if members {
                braces.types
            } else {
                braces.control_blocks
            };
            if own_line || out.contains("//") {
                out.push_str(&self.line(depth));
            } else {
                out.push(' ');
            }
        }
        out.push('{');
        let inner = &nodes[open + 1..close];
        let labels = inner
            .iter()
            .any(|n| matches!(n.kind(), "razor_switch_case" | "razor_switch_default"));
        let indent = !labels || self.opts.indent_switch_labels;
        let body = self.body(inner, depth + usize::from(indent), members)?;
        if !body.is_empty() {
            out.push('\n');
            out.push_str(&body);
        }
        out.push_str(&self.line(depth));
        out.push('}');
        let sep = |newline: bool| {
            if newline {
                self.line(depth)
            } else {
                " ".into()
            }
        };
        if n.kind() == "razor_do_while" {
            out.push_str(&sep(self.opts.newline_before_else));
            let tail = &self.src[nodes[close].end_byte()..n.end_byte()];
            out.push_str(&self.header(tail.trim_end_matches(';'), depth));
            out.push(';');
        } else {
            for (i, &next) in nodes[close + 1..].iter().enumerate() {
                let text = self.node(next, depth)?;
                let mut between = self.src[nodes[close + i].end_byte()..next.start_byte()].trim();
                let commented = !between.is_empty();
                while !between.is_empty() {
                    let end = between.find("*@").map_or(between.len(), |i| i + 2);
                    out.push_str(&self.line(depth));
                    out.push_str(&between[..end]);
                    between = between[end..].trim_start();
                }
                if nodes[close + i].kind() == "comment" {
                    out.push_str(&self.line(depth));
                    out.push_str(text.trim_start());
                    continue;
                }
                match next.kind() {
                    "block" => {} // Starts with its own separator.
                    "if_statement" => out.push(' '),
                    _ if commented => out.push_str(&self.line(depth)),
                    "razor_catch" => out.push_str(&sep(self.opts.newline_before_catch)),
                    "razor_finally" => out.push_str(&sep(self.opts.newline_before_finally)),
                    _ => out.push_str(&sep(self.opts.newline_before_else)),
                }
                out.push_str(&text);
            }
        }
        Ok(out)
    }

    fn body(&self, mut nodes: &[Node], depth: usize, members: bool) -> Result<String, String> {
        let mut lines = Vec::new();
        let indent = self.opts.indent.repeat(depth);
        while let Some(&n) = nodes.first() {
            if matches!(n.kind(), "razor_switch_case" | "razor_switch_default") {
                let parts = children(n);
                let colon = parts
                    .iter()
                    .position(|c| c.kind() == ":")
                    .ok_or("Missing switch label")?;
                let label = self.src[n.start_byte()..parts[colon].start_byte()].trim_end();
                lines.push(format!("{indent}{label}:"));
                let contents = &parts[colon + 1..];
                let indent = match contents.iter().find(|n| n.kind() != "comment") {
                    Some(n) if n.kind() == "block" => self.opts.indent_case_block,
                    _ => self.opts.indent_case_contents,
                };
                let case = self.body(contents, depth + usize::from(indent), false)?;
                if !case.is_empty() {
                    lines.push(case);
                }
            } else {
                let is_markup = markup(n);
                let end = nodes
                    .iter()
                    .take_while(|&&item| {
                        markup(item) == is_markup
                            && !matches!(item.kind(), "razor_switch_case" | "razor_switch_default")
                    })
                    .count();
                let range = n.start_byte()..nodes[end - 1].end_byte();
                if is_markup {
                    let html = self.content(range, &nodes[..end], depth, true, "")?;
                    lines.push(format!("{indent}{html}"));
                } else if !range.is_empty() {
                    let code = &self.src[range];
                    match csharp::block(code, self.opts, depth, members) {
                        Ok(formatted) => lines.push(formatted),
                        Err(error) if !members && (code.contains('<') || code.contains('@')) => {
                            for &stmt in &nodes[..end] {
                                if statement_block(stmt) || stmt.kind() == "block" {
                                    // A block brings its own line break for the place after `)`.
                                    let block = self.node(stmt, depth)?;
                                    lines.push(format!("{indent}{}", block.trim_start()));
                                } else {
                                    lines.push(
                                        csharp::block(self.raw(stmt), self.opts, depth, false)
                                            .map_err(|_| error.clone())?,
                                    );
                                }
                            }
                        }
                        Err(e) => return Err(e),
                    }
                }
                nodes = &nodes[end..];
                continue;
            }
            nodes = &nodes[1..];
        }
        Ok(lines.join("\n"))
    }
}

fn statement_block(n: Node) -> bool {
    matches!(
        n.kind(),
        "if_statement"
            | "foreach_statement"
            | "for_statement"
            | "while_statement"
            | "using_statement"
            | "lock_statement"
    )
}

/// Whether this is a C# statement. The grammar also reads text in an `@section` as blocks.
fn in_code(n: Node) -> bool {
    let mut parents = std::iter::successors(n.parent(), Node::parent);
    let parent = parents.find(|p| p.kind() == "element" || p.kind().starts_with("razor_"));
    matches!(
        parent.map_or("", |p| p.kind()),
        "razor_block"
            | "razor_if"
            | "razor_else"
            | "razor_else_if"
            | "razor_for"
            | "razor_foreach"
            | "razor_while"
            | "razor_do_while"
            | "razor_switch_case"
            | "razor_switch_default"
            | "razor_lock"
            | "razor_compound_using"
            | "razor_try"
            | "razor_catch"
            | "razor_finally"
    )
}

fn markup(n: Node) -> bool {
    n.kind().starts_with("razor_")
        || matches!(
            n.kind(),
            "element" | "explicit_line_transition" | "html_comment" | "html_doctype"
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(input: &str, expected: &str, opts: Options) {
        let output = format(input, &opts).unwrap();
        assert_eq!(output, expected);
        assert_eq!(format(&output, &opts).unwrap(), output);
    }

    #[test]
    fn component_page() {
        check(
            r#"@page   "/"
<div><h1>Hello, <b>@User.Name</b>!</h1>@if(x>0){<p>@(x+2)</p>}else{<p>Empty</p>}</div>
@code{private int x=1;}"#,
            r#"@page "/"
<div>
    <h1>Hello, <b>@User.Name</b>!</h1>
    @if (x > 0)
    {
        <p>@(x + 2)</p>
    }
    else
    {
        <p>Empty</p>
    }
</div>
@code
{
    private int x = 1;
}"#,
            Options::default(),
        );
    }

    #[test]
    fn attributes_and_voids() {
        check(
            r#"<div><Widget   Label = "a  b" @onclick="()=>F(1,2)" disabled/><hr></div>"#,
            "<div>\n\t<Widget\n\t\tLabel=\"a  b\"\n\t\t@onclick=\"() => F(1, 2)\"\n\t\tdisabled />\n\t<hr>\n</div>",
            Options {
                width: 32,
                indent: "\t".into(),
                ..Default::default()
            },
        );
    }

    #[test]
    fn nested_loop() {
        check(
            "@{var x=2;}\n@foreach(var i in items){<li>@i</li>}",
            "@{\n  var x = 2;\n}\n@foreach (var i in items) {\n  <li>@i</li>\n}",
            Options {
                indent: "  ".into(),
                brace_new_line: crate::Braces::all(false),
                ..Default::default()
            },
        );
    }

    #[test]
    fn mixed_code_and_markup() {
        check(
            "@{if(x>0){<i>one</i><b>two</b>}else{<p>zero</p>}}",
            "@{\n    if (x > 0)\n    {\n        <i>one</i><b>two</b>\n    }\n    else\n    {\n        <p>zero</p>\n    }\n}",
            Options::default(),
        );
    }

    #[test]
    fn nested_quotes() {
        check(
            r#"<p class="@(x?"a  b":"c")" @onclick = "@(()=>Save(1,2))">hello</p>"#,
            r#"<p class="@(x ? "a  b" : "c")" @onclick="@(() => Save(1, 2))">hello</p>"#,
            Options::default(),
        );
    }

    #[test]
    fn embedded_web() {
        check(
            "<script>let n=1</script><style>.x{color:red}</style>",
            "<script>\n    let n = 1;\n</script>\n<style>\n    .x {\n        color: red;\n    }\n</style>",
            Options::default(),
        );
    }

    #[test]
    fn options_and_comments() {
        check(
            "@if(x>0){}else if(x<0){<p>@(x+2)</p>}else{<b>0</b>}",
            "@if(x>0) {\n} else if(x<0) {\n    <p>@(x+2)</p>\n} else {\n    <b>0</b>\n}",
            Options {
                brace_new_line: crate::Braces::all(false),
                newline_before_else: false,
                space_around_binary: false,
                space_after_keywords: false,
                ..Default::default()
            },
        );
        check(
            "@if(x){<p>yes</p>} // note\nelse{<p>no</p>}",
            "@if (x) {\n    <p>yes</p>\n} // note\nelse {\n    <p>no</p>\n}",
            Options {
                brace_new_line: crate::Braces::all(false),
                newline_before_else: false,
                ..Default::default()
            },
        );
    }

    #[test]
    fn cshtml_statements() {
        check(
            "@model Demo.Product\n@for(int i=0;i<3;i++){<p>@Model.Name</p>}\n@functions{int Count()=>3;}",
            "@model Demo.Product\n@for (int i = 0; i < 3; i++)\n{\n    <p>@Model.Name</p>\n}\n@functions\n{\n    int Count() => 3;\n}",
            Options::default(),
        );
        check(
            "@switch(x){case 1:<p>ok</p>break;default:break;}",
            "@switch (x)\n{\n    case 1:\n        <p>ok</p>\n        break;\n    default:\n        break;\n}",
            Options::default(),
        );
    }

    #[test]
    fn nested_headers() {
        let narrow = Options {
            width: 40,
            ..Default::default()
        };
        check(
            "<div>@if(firstCondition&&secondCondition){<p>x</p>}</div>",
            "<div>\n    @if (\n        firstCondition\n        && secondCondition\n    )\n    {\n        <p>x</p>\n    }\n</div>",
            narrow,
        );
        check(
            "@{ if(x)Foo();else{<p>x</p>} }",
            "@{\n    if (x)\n        Foo();\n    else\n    {\n        <p>x</p>\n    }\n}",
            Options::default(),
        );
        check(
            "@try{<p>x</p>}catch(Exception e)when(e.X==1){<p>y</p>}finally{<p>z</p>}",
            "@try\n{\n    <p>x</p>\n}\ncatch (Exception e) when (e.X == 1)\n{\n    <p>y</p>\n}\nfinally\n{\n    <p>z</p>\n}",
            Options::default(),
        );
        check(
            "@{ if(x){<p>x</p>}else // note\n{<p>y</p>} }",
            "@{\n    if (x) {\n        <p>x</p>\n    }\n    else\n    // note\n    {\n        <p>y</p>\n    }\n}",
            Options {
                brace_new_line: crate::Braces::all(false),
                ..Default::default()
            },
        );
    }

    /// Pages from real projects that the grammar alone refuses.
    #[test]
    fn valid_razor_outside_the_grammar() {
        for (input, expected) in [
            // An `@` inside the brackets of an expression.
            (
                "<p>@context[@column.Key]</p>",
                "<p>@context[@column.Key]</p>\n",
            ),
            (
                "<p @onclick=@(a=>F(a,  b)) style=@G(c,  d)>x</p><p @key=@F(a,  b)>y</p>",
                "<p @onclick=@(a=>F(a,  b)) style=@G(c,  d)>x</p>\n<p @key=@F(a,  b)>y</p>\n",
            ),
            (
                "@if(@T[\"C\"] != null && @T[\"C\"].A == @M.Id)\n{\n<p>x</p>\n}",
                "@if (@T[\"C\"] != null && @T[\"C\"].A == @M.Id)\n{\n    <p>x</p>\n}\n",
            ),
            (
                "@if (a)\n{\nvar s = $\"g_{@M.Id}\";\nif (P(@f.V(), out int v))\n{\n<p>x</p>\n}\n}",
                "@if (a)\n{\n    var s = $\"g_{@M.Id}\";\n    if (P(@f.V(), out int v))\n    {\n        <p>x</p>\n    }\n}\n",
            ),
            // Markup in the cases of a `switch` without an `@`.
            (
                "@if (a)\n{\nswitch (b)\n{\ncase C.D:\ncase C.E:\n<p>x</p>\nbreak;\ndefault:\nbreak;\n}\n}",
                "@if (a)\n{\n    switch (b)\n    {\n        case C.D:\n        case C.E:\n            <p>x</p>\n            break;\n        default:\n            break;\n    }\n}\n",
            ),
            // Statements between and inside attributes.
            (
                "<input  id=\"a\" @if (b) { <text> checked=\"c\"  </text> }  />",
                "<input id=\"a\" @if (b) { <text> checked=\"c\"  </text> } />\n",
            ),
            (
                "<p  class=\"@if (a) { <text>b  c</text> } else { <text>d</text> } e\">x</p>",
                "<p class=\"@if (a) { <text>b  c</text> } else { <text>d</text> } e\">x</p>\n",
            ),
            // No tag helper for this element.
            (
                "<!link  rel=\"a\"/>\n<!p  id=\"b\">x</!p>",
                "<!link rel=\"a\" />\n<!p id=\"b\">x</!p>\n",
            ),
            (
                "<!pre>  <b>a</b>  </!pre>\n<!script>\nvar s = \"<p><b>a</b></p>\";\n</!script>",
                "<!pre>  <b>a</b>  </!pre>\n<!script>\nvar s = \"<p><b>a</b></p>\";\n</!script>\n",
            ),
            (
                "<!script>\nvar s = \"</div>\";\n</!script>\n<!input  a=\"b\" @if (c) { <text>d</text> }/>",
                "<!script>\nvar s = \"</div>\";\n</!script>\n<!input a=\"b\" @if (c) { <text>d</text> } />\n",
            ),
            (
                "<my-input  a=\"b\" @if (c) { <text>d</text> }/>",
                "<my-input a=\"b\" @if (c) { <text>d</text> } />\n",
            ),
            // Not a comment.
            (
                "@if (x)\n{\n    var a = \"} @* \";\n    <p>x</p>\n    var b = \" *@ else { \";\n}",
                "@if (x)\n{\n    var a = \"} @* \";\n    <p>x</p>\n    var b = \" *@ else { \";\n}\n",
            ),
            // `else_x` is not an `else`.
            (
                "@{\n    {\n    }\n    @* c *@\n    else_x();\n}",
                "@{\n    {\n    }\n    @* c *@\n    else_x();\n}\n",
            ),
            // Text that only looks like a statement.
            (
                "@code{object R=@<a href=\"mailto:a@for.org\" title=\"use @if\">x</a>;}",
                "@code\n{\n    object R = @<a href=\"mailto:a@for.org\" title=\"use @if\">x</a>;\n}\n",
            ),
            // JSON as a page.
            (
                "{\n  \"a\": \"@F(\"b\").C\"\n}",
                "{\n  \"a\": \"@F(\"b\").C\"\n}\n",
            ),
        ] {
            check(input, expected.trim_end(), Options::default());
        }
        // Pages that need the masks for one line and must not lose another line to them.
        for (input, expected) in [
            ("<a href=\"?a=@F(1)\">x</a>", "<a href=\"?a=@F(1)\">x</a>"),
            (
                "@if (x)\n{\nvar y = @object.Equals(1, 2);\n<p>x</p>\n}",
                "@if (x)\n{\n    var y = @object.Equals(1, 2);\n    <p>x</p>\n}",
            ),
            (
                "@if (x)\n{\nvar s = \"<div\";\n@if (y)\n{\n<p>x</p>\n}\nvar t = \"</div>\";\n}",
                "@if (x)\n{\n    var s = \"<div\";\n    @if (y)\n    {\n        <p>x</p>\n    }\n    var t = \"</div>\";\n}",
            ),
            (
                "@if (a <b && c)\n{\n<p @if (d) { <text>e</text> }>x</p>\n}",
                "@if (a < b && c)\n{\n    <p @if (d) { <text>e</text> }>x</p>\n}",
            ),
            ("@if (a){@Model.Name}", "@if (a)\n{\n    @Model.Name\n}"),
            (
                "<div>\nClick for (see\n@if (a)\n{\n<p>x</p>\n}\n)\n</div>",
                "<div>\nClick for (see\n@if (a)\n{\n    <p>x</p>\n}\n)\n</div>",
            ),
        ] {
            let mask = "<p>@a[@b]</p>\n";
            check(
                &format!("{mask}{input}"),
                &format!("{mask}{expected}"),
                Options::default(),
            );
        }
        for (input, expected) in [
            (
                "<!-- don't -->\n@if (x)\n{\n<!p>a</!p>\n}\n<!-- it's -->",
                "<!-- don't -->\n@if (x)\n{\n    <!p>a</!p>\n}\n<!-- it's -->",
            ),
            (
                "@if (a) { var s = \"hi\\\"\"; } @* c *@ else { <p>y</p> }",
                "@if (a)\n{\n    var s = \"hi\\\"\";\n}\n@* c *@ else { <p>y</p> }",
            ),
            (
                "@if (a)\n{\n    var s = \"\\\" } @* \";\n    var x = 1; // *@ else {\n    <p>hi</p>\n}",
                "@if (a)\n{\n    var s = \"\\\" } @* \";\n    var x = 1; // *@ else {\n    <p>hi</p>\n}",
            ),
            (
                "<div title=\"<!--\" class=\"@a[@b]\">a</div>\n<!-- end -->",
                "<div title=\"<!--\" class=\"@a[@b]\">a</div>\n<!-- end -->",
            ),
            (
                "<!p>x</!p>\n<p title='\u{e9}@foo(' a='1' b=1) id='c  d'>x</p>",
                "<!p>x</!p>\n<p title='\u{e9}@foo(' a='1' b=1) id='c  d'>x</p>",
            ),
            ("<!my_p  a=\"b\">x</!my_p>", "<!my_p a=\"b\">x</!my_p>"),
        ] {
            check(input, expected, Options::default());
        }
        // Comments before the `else` of a plain `if`, and byte order marks in the middle.
        for (input, expected) in [
            (
                "@foreach (var a in b)\n{\nif (a)\n{\n<p>x</p>\n}\n\n@* c \u{feff}*@\n@* d } *@\nelse if (e)\n{\n<p>y</p>\n}\n@* f *@\nelse{<p>z</p>}\n}",
                "@foreach (var a in b)\n{\n    if (a)\n    {\n        <p>x</p>\n    }\n    @* c \u{feff}*@\n    @* d } *@\n    else if (e)\n    {\n        <p>y</p>\n    }\n    @* f *@\n    else\n    {\n        <p>z</p>\n    }\n}",
            ),
            (
                "\n\u{feff}<my-a  b=\"\u{feff}c  d\">x</my-a>\n<p>y  \u{feff}</p>",
                "\n\u{feff}<my-a b=\"\u{feff}c  d\">x</my-a>\n<p>y  \u{feff}</p>",
            ),
        ] {
            let options = Options::default();
            assert!(format(input, &options).is_err());
            assert_eq!(format_rare(input, &options).unwrap().trim_end(), expected);
            assert_eq!(
                format_rare(expected, &options).unwrap().trim_end(),
                expected
            );
        }
        // The page is fine without this attempt, so the markup in it stays as it is.
        let input =
            "@code {\nT R => @<p>@if (a) { if (b) { <i>x</i> } @* c *@ else { <b>y</b> } }</p>;\n}";
        check(input, input, Options::default());
        let input = "\n\u{feff}@if (a)\n{\n<p>x</p>\n<p>y</p>\n}";
        assert_eq!(
            format_rare(input, &Options::default()).unwrap(),
            "\n\u{feff}@if (a)\n{\n    <p>x</p>\n    <p>y</p>\n}"
        );
        check(
            "<p   @onclick=\"F(1,2)\"c=\"d  e\"   f>x</p>",
            "<p @onclick=\"F(1, 2)\"c=\"d  e\" f>x</p>",
            Options::default(),
        );
        // Here the comment is part of a string.
        let input = "@foreach (var a in b)\n{\nif (a)\n{\n<p>x</p>\n}\n@* c *@\nelse\n{\nvar s = @\"} @* \";\nvar t = \" *@ else { \";\n}\n}";
        assert!(format_rare(input, &Options::default()).is_err());
        // Each run removes a mark at the start.
        assert!(format_rare("\u{feff}\u{feff}<p>x</p>", &Options::default()).is_err());
        // A quote that does not start a value. Where the next one starts is a guess.
        for tag in [
            "<p   a=\"b\"//\"\n c=\"d  e\"\n f>x</p>",
            "<p   a=\"b\"//\"\n c=\"d\"\n f   >x</p>",
            "<p   a=\"b@c.org\"//\"\n c=\"d  e@f\"\n g>x</p>",
            "<p   a='b @@c'//'\n c='d  e'\n g/>",
            "<p   a='@class'//'\n c='d  @class'\n g>x</p>",
            "<p   a=\"b\"//=\"\n c=\"d  e==\"\n g>x</p>",
        ] {
            check(tag, tag, Options::default());
        }
        // This `switch` is text.
        for (start, end) in [
            ("<!p>x</!p>\n<div>", "</div>"),
            ("@section A\n{", "}"),
            ("@section A\n{\n<p>a</p>\n{", "}\n}"),
            ("@section A\n{\n<p>a</p>\nif (b)\n{", "}\n}"),
        ] {
            let input = format!(
                "{start}\n    Hello, switch(x+y) {{\n        case 1:\n            <p>x</p>\n    }}\n{end}"
            );
            assert!(format(&input, &Options::default()).is_err());
        }
        // The end of the expression is a guess, so the spaces in `id` could get lost.
        for tag in [
            "<p title='a_@foo(' a='1' b=1) id='c  d x=' y='a_@bar(' c='1' d=1)>x</p>",
            "<p a=\"@foo(@\"C:\\\")\" b=1) id=\"c  d x=\" y=\"@bar(@\"D:\\\")\" c=1)>x</p>",
            "<p a='@if (' b='1' c) {' id='c  d' e='} f=' g='@if (' h='1' i) { }'>x</p>",
        ] {
            let page = format!("<!p>x</!p>\n{tag}");
            assert!(format(&page, &Options::default()).is_err(), "{tag}");
        }
        // Pages that 0.4.0 formats.
        let mask = "<table>\n    <tbody>\n    <tr></tr>\n</table>\n";
        for line in [
            "<p title='\u{e9}@foo(' a='1' b=1) id='c  d'>x</p>",
            "<p title=\"x @@if (a) { b\" data-c=\"}\">y</p>",
        ] {
            let page = format!("{mask}{line}");
            check(&page, &page, Options::default());
        }
        // This one needs only the first masks. The others would read the string as a tag.
        let input = "<table><tbody><tr></tr></table>\n@if (x)\n{\nvar s = \"<div \";\n@if (y)\n{\n<p>x</p>\n}\nvar t = \">\";\n}";
        let output = format(input, &Options::default()).unwrap();
        assert!(output.contains("\n    @if (y)\n    {\n        <p>x</p>\n    }\n"));
        // The other way around, `i<n` does not start a tag.
        let tight = Options {
            space_around_binary: false,
            ..Options::default()
        };
        let input = "<p a=@F(b)>x</p>\n@for (var i=0;i<n;i++)\n{\n    @if (i>0)\n    {\n        <b>x</b>\n    }\n}";
        check(input, &input.replace("i=0;i<n;", "i = 0; i<n; "), tight);
        // Every search for an end stops at some point.
        let part = "@@if(x){ @if(x){ ".repeat(10_000);
        let input = format!("<table><tbody><tr></tr></table>\n<p title=\"{part}\"></p>");
        let start = std::time::Instant::now();
        let _ = format(&input, &Options::default());
        assert!(start.elapsed().as_secs() < 20);
        for part in [" switch(x){", "<a ", "@a(", "<a @if(", "<!script>"] {
            let input = format!("<p>@a[@b]</p>\n{}", part.repeat(20_000));
            let start = std::time::Instant::now();
            let _ = format(&input, &Options::default());
            assert!(start.elapsed().as_secs() < 20, "{part}");
        }
        for broken in ["<p>x</p></p>", "<P A=\"@b\" ` B=\"c\" />", "<p>x</p"] {
            assert!(format(broken, &Options::default()).is_err());
        }
    }

    #[test]
    fn long_calls_keep_their_line_breaks() {
        let input = "<p>\n@await H.P(\"Table\", new M\n{\nName = \"a long name for this table\", Other = new List<F> { new F(nameof(A.B)) }\n})\n</p>";
        let expected = "<p>\n    @await H.P(\n        \"Table\",\n        new M { Name = \"a long name for this table\", Other = new List<F> { new F(nameof(A.B)) } }\n    )\n</p>\n";
        check(input, expected.trim_end(), Options::default());
        // A line break outside the brackets would end the expression.
        let call = "Aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa(1)";
        let input = format!("<p>@H.{call}.{call}.B(1,\n2)</p>");
        let expected = format!("<p>@H.{call}.{call}.B(1, 2)</p>\n");
        check(&input, expected.trim_end(), Options::default());
    }

    #[test]
    fn checked_markup() {
        check(
            "<My.App.Widget  Id = '1'>Text</My.App.Widget>",
            "<My.App.Widget Id='1'>Text</My.App.Widget>",
            Options::default(),
        );
        assert!(format("<div></p>", &Options::default()).is_err());
        assert!(format("<div>", &Options::default()).is_err());
        let nested = "<span>".repeat(150) + &"</span>".repeat(150);
        assert!(format(&nested, &Options::default()).is_err());
    }

    #[test]
    fn text_attributes_are_not_expressions() {
        let text = r#"@formname="edit-form" @bind:event="my-event" @bind-Value:event="on-x""#;
        let code = r#"@bind="a-b" @onclick="F(a,b)""#;
        check(
            &format!("<Form {text} {code} />"),
            &format!("<Form {text} {} />", r#"@bind="a - b" @onclick="F(a, b)""#),
            Options {
                wrap_attributes: false,
                ..Default::default()
            },
        );
        check(
            r#"<form @formname="@F(a,b)"></form>"#,
            r#"<form @formname="@F(a, b)"></form>"#,
            Options::default(),
        );
    }

    #[test]
    fn literal_content() {
        for src in [
            "<p>  Hi <i>a</i><b>b</b> @name!  </p>",
            "<textarea>  a\n  b </textarea>",
            "<pre>  <b> a </b> \n   b</pre>",
            "<span title=\" @name  @other\">é 🚀</span>",
            "@preservewhitespace true\n<div><p> x </p></div>",
        ] {
            check(src, src, Options::default());
        }
    }
}
