//! Sorts the `using` lines of formatted C#. Only whole lines change places.
use crate::Options;
use crate::inline_ignore::{Directive, InlineIgnore, directive};
use std::ops::Range;
use tree_sitter::Node;

/// The order of `@using` lines, each with whether a blank line belongs before it. None if one of
/// them is more than a directive.
pub fn order(lines: &[&str], opts: &Options) -> Option<Vec<(usize, bool)>> {
    let mut parser = tree_sitter::Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .ok()?;
    let mut keys = Vec::with_capacity(lines.len());
    for (i, line) in lines.iter().enumerate() {
        let code = format!("{};", line.trim_start_matches('@').trim_end_matches(';'));
        let tree = parser.parse(&code, None)?;
        let node = tree.root_node().child(0)?;
        if tree.root_node().has_error()
            || tree.root_node().child_count() > 1
            || node.kind() != "using_directive"
        {
            return None;
        }
        keys.push((key(&code, node, opts), i));
    }
    keys.sort();
    let mut order = vec![];
    for (j, (key, i)) in keys.iter().enumerate() {
        let new = opts.separate_usings && j > 0 && !keys[j - 1].0.same_group(key);
        order.push((*i, new));
    }
    Some(order)
}

pub fn sort(src: &str, root: Node, opts: &Options) -> Result<String, String> {
    let mut edits = Vec::new();
    visit(src, root, opts, &mut edits)?;
    let mut out = String::with_capacity(src.len());
    let mut pos = 0;
    for (range, lines) in edits {
        out.push_str(&src[pos..range.start]);
        out.push_str(&lines);
        pos = range.end;
    }
    out.push_str(&src[pos..]);
    let lines = |text: &str| {
        let mut lines: Vec<_> = text
            .lines()
            .map(|line| line.trim_end().to_owned())
            .collect();
        lines.retain(|line| !line.is_empty());
        lines.sort_unstable();
        lines
    };
    if lines(src) != lines(&out) {
        return Err("sorting would have changed the using lines".into());
    }
    Ok(out)
}

fn visit(
    src: &str,
    node: Node,
    opts: &Options,
    edits: &mut Vec<(Range<usize>, String)>,
) -> Result<(), String> {
    let nodes: Vec<_> = node.children(&mut node.walk()).collect();
    let mut ignored = Vec::new();
    let mut ignore = InlineIgnore::default();
    let mut siblings = nodes.iter().copied();
    while let Some(n) = siblings.next() {
        let kind = n.kind();
        let eligible =
            || kind.ends_with("_statement") || kind.ends_with("_declaration") || kind == "block";
        if let Some(last) = ignore.end(n, &mut siblings, |n| marker(src, n), eligible)? {
            ignored.push(n.start_byte()..last.end_byte());
        }
    }
    let fixed = |n: Node| ignored.iter().any(|range| range.contains(&n.start_byte()));
    // Anything else, such as `#if`, keeps its place, and no line moves across it.
    // The parser can see a whole `#if` region as a comment.
    let sortable = |n: Node| match n.kind() {
        "using_directive" | "extern_alias_directive" => !fixed(n),
        "comment" => !fixed(n) && !src[n.start_byte()..].starts_with('#'),
        _ => false,
    };
    let mut end = 0;
    for run in nodes.chunk_by(|a, b| sortable(*a) && sortable(*b)) {
        end += run.len();
        if sortable(run[0]) {
            edits.extend(blocks(src, run, nodes.get(end), opts).unwrap_or_default());
        } else if matches!(
            run[0].kind(),
            "namespace_declaration" | "file_scoped_namespace_declaration" | "declaration_list"
        ) && !fixed(run[0])
        {
            visit(src, run[0], opts, edits)?;
        }
    }
    Ok(())
}

fn marker(src: &str, n: Node) -> Option<Directive> {
    if n.kind() != "comment" {
        return None;
    }
    directive(src[n.byte_range()].strip_prefix("//")?)
}

struct Line {
    /// With the comments directly above it and behind it.
    range: Range<usize>,
    /// A `using` without a comment behind it.
    bare: bool,
    key: Key,
}

#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Key {
    /// `extern alias`, `global using`, `using`. C# requires this order.
    scope: u8,
    /// Namespaces, `static`, aliases.
    kind: u8,
    /// Not in `System`.
    other: bool,
    /// Without regard to case first, then lower case before upper case. `_` comes before digits.
    parts: Vec<(String, Vec<bool>)>,
}

/// None if an ignore comment is among the lines or a line does not stand on its own.
fn blocks(
    src: &str,
    run: &[Node],
    next: Option<&Node>,
    opts: &Options,
) -> Option<Vec<(Range<usize>, String)>> {
    let last = run.iter().rposition(|n| n.kind() != "comment")?;
    let mut blocks = vec![Vec::<Line>::new()];
    let mut comments = None;
    // The previous comment is on a line without code.
    let mut standalone = false;
    for (i, n) in run.iter().enumerate() {
        let start = src[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        let own_line = src[start..n.start_byte()].trim().is_empty();
        let lines = blocks.last_mut()?;
        if n.kind() != "comment" {
            if !own_line {
                return None;
            }
            standalone = false;
            lines.push(Line {
                range: comments.take().unwrap_or(start)..n.end_byte(),
                bare: n.kind() == "using_directive",
                key: key(src, *n, opts),
            });
            continue;
        }
        standalone |= own_line;
        if marker(src, *n).is_some() && (i < last || !standalone) {
            return None;
        }
        if !standalone {
            // Without a line, it belongs to the code above, such as `namespace A; // comment`.
            if let Some(line) = lines.last_mut() {
                line.range.end = n.end_byte();
                line.bare = false;
            }
            continue;
        }
        let end = run.get(i + 1).map_or(src.len(), |n| n.start_byte());
        if src[n.end_byte()..end].matches('\n').count() > 1 {
            // A heading of its own. The lines below it stay below it.
            comments = None;
            blocks.push(vec![]);
        } else if !lines.is_empty() {
            comments.get_or_insert(start);
        }
    }
    let end = run[run.len() - 1].end_byte();
    if !src[end..].lines().next().unwrap_or("").trim().is_empty() {
        return None;
    }
    let mut edits = Vec::new();
    for mut lines in blocks.into_iter().filter(|lines| lines.len() > 1) {
        let range = lines[0].range.start..lines[lines.len() - 1].range.end;
        lines.sort_by(|a, b| a.key.cmp(&b.key));
        let mut out = String::new();
        for (i, line) in lines.iter().enumerate() {
            if i > 0 {
                let new = opts.separate_usings && !lines[i - 1].key.same_group(&line.key);
                out.push_str(if new { "\n\n" } else { "\n" });
            }
            out.push_str(&src[line.range.clone()]);
        }
        // The formatter puts a blank line between a bare `using` and the code below it.
        if range.end == end
            && lines[lines.len() - 1].bare
            && next.is_some_and(|n| !src[n.start_byte()..].starts_with(['/', '#']))
            && !src[end..].starts_with("\n\n")
        {
            out.push('\n');
        }
        edits.push((range, out));
    }
    Some(edits)
}

fn key(src: &str, node: Node, opts: &Options) -> Key {
    let mut words = Vec::new();
    tokens(src, node, &mut words);
    Key::new(&words, opts)
}

impl Key {
    fn new(words: &[&str], opts: &Options) -> Self {
        let mut words = words;
        let mut word = |word: &str| {
            let found = words.first() == Some(&word);
            words = &words[usize::from(found)..];
            found
        };
        let scope = if word("extern") {
            word("alias");
            0
        } else if word("global") {
            1
        } else {
            2
        };
        word("using");
        let is_static = word("static");
        word("unsafe");
        let (name, kind) = match words.iter().position(|word| *word == "=") {
            Some(i) => (&words[..i], 2),
            None => (words, u8::from(is_static)),
        };
        let name = name.strip_suffix(&[";"]).unwrap_or(name);
        let parts: Vec<_> = name
            .split(|word| matches!(*word, "." | "::"))
            .map(|part| {
                let names = part.iter().map(|word| word.trim_start_matches('@'));
                names.collect::<String>()
            })
            .collect();
        Key {
            scope,
            kind,
            other: opts.system_usings_first && scope > 0 && parts[0] != "System",
            parts: parts
                .iter()
                .map(|part| {
                    (
                        part.to_lowercase().replace('_', " "),
                        part.chars().map(char::is_uppercase).collect(),
                    )
                })
                .collect(),
        }
    }
}

/// Without comments.
fn tokens<'a>(src: &'a str, node: Node, out: &mut Vec<&'a str>) {
    if node.kind().ends_with("comment") {
        return;
    }
    if node.child_count() == 0 {
        out.push(&src[node.byte_range()]);
    }
    for child in node.children(&mut node.walk()) {
        tokens(src, child, out);
    }
}

impl Key {
    fn same_group(&self, next: &Self) -> bool {
        (self.scope == 0, self.kind) == (next.scope == 0, next.kind)
            && (self.kind > 0 || self.scope == 0 || self.parts[0] == next.parts[0])
    }
}
