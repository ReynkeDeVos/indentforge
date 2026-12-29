//! Sorts the `using` lines of formatted C#. Only whole lines change places.
use crate::Options;
use crate::inline_ignore::directive;
use std::ops::Range;
use tree_sitter::Node;

pub fn sort(src: &str, root: Node, opts: &Options) -> String {
    let mut edits = Vec::new();
    visit(src, root, opts, &mut edits);
    let mut out = String::with_capacity(src.len());
    let mut pos = 0;
    for (range, lines) in edits {
        out.push_str(&src[pos..range.start]);
        out.push_str(&lines);
        pos = range.end;
    }
    out + &src[pos..]
}

fn visit(src: &str, node: Node, opts: &Options, edits: &mut Vec<(Range<usize>, String)>) {
    let nodes: Vec<_> = node.children(&mut node.walk()).collect();
    for run in nodes.chunk_by(|a, b| sortable(*a) && sortable(*b)) {
        if sortable(run[0]) {
            edits.extend(blocks(src, run, opts).unwrap_or_default());
        } else if matches!(
            run[0].kind(),
            "namespace_declaration" | "file_scoped_namespace_declaration" | "declaration_list"
        ) {
            visit(src, run[0], opts, edits);
        }
    }
}

/// Anything else, such as `#if`, keeps its place, and no line moves across it.
fn sortable(n: Node) -> bool {
    matches!(
        n.kind(),
        "using_directive" | "extern_alias_directive" | "comment"
    )
}

struct Line {
    /// With the comments directly above it and behind it.
    range: Range<usize>,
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
    /// Without regard to case first.
    parts: Vec<(String, String)>,
}

/// None if a line has an ignore comment or does not stand on its own.
fn blocks(src: &str, run: &[Node], opts: &Options) -> Option<Vec<(Range<usize>, String)>> {
    let mut blocks = vec![Vec::<Line>::new()];
    let mut comments = None;
    for (i, n) in run.iter().enumerate() {
        let start = src[..n.start_byte()].rfind('\n').map_or(0, |i| i + 1);
        let own_line = src[start..n.start_byte()].trim().is_empty();
        let text = &src[n.byte_range()];
        let lines = blocks.last_mut()?;
        if n.kind() != "comment" {
            if !own_line {
                return None;
            }
            lines.push(Line {
                range: comments.take().unwrap_or(start)..n.end_byte(),
                key: key(text, opts),
            });
            continue;
        }
        let inner = text
            .trim_start_matches(['/', '*'])
            .trim_end_matches(['*', '/']);
        if directive(inner).is_some() {
            return None;
        }
        if !own_line {
            lines.last_mut()?.range.end = n.end_byte();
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
        edits.push((range, out));
    }
    Some(edits)
}

fn key(text: &str, opts: &Options) -> Key {
    let mut text = text.trim_end_matches(';').trim();
    let mut word = |word: &str| {
        let rest = text.strip_prefix(word);
        let rest = rest.filter(|rest| rest.starts_with(char::is_whitespace));
        text = rest.map_or(text, str::trim_start);
        rest.is_some()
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
    let fixed = word("static");
    word("unsafe");
    let (name, kind) = match text.split_once('=') {
        Some((alias, _)) => (alias.trim(), 2),
        None => (text, u8::from(fixed)),
    };
    let name = name.strip_prefix("global::").unwrap_or(name);
    let parts: Vec<_> = name
        .split(['.', ':'])
        .map(|part| (part.to_lowercase(), part.to_owned()))
        .collect();
    Key {
        scope,
        kind,
        other: opts.system_usings_first && kind < 2 && parts[0].1 != "System",
        parts,
    }
}

impl Key {
    fn same_group(&self, next: &Self) -> bool {
        (self.scope, self.kind) == (next.scope, next.kind)
            && (self.kind > 0 || self.scope == 0 || self.parts[0].1 == next.parts[0].1)
    }
}
