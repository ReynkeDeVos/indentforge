//! Sorts JavaScript and TypeScript imports the way Oxfmt does with `sortImports: true`.
//!
//! This follows the default settings of `sort_imports` in `oxc_formatter`, which is not on
//! crates.io (MIT, Copyright (c) 2024-present VoidZero Inc. & Contributors). The order of modules
//! that run code on import can matter, so this is off by default.
use oxc_allocator::Allocator;
use oxc_ast::ast::{ImportDeclaration, Statement};
use oxc_parser::Parser;
use oxc_span::{GetSpan, SourceType};
use std::{cmp::Ordering, mem::take, path::Path};

/// Lines of formatted code: comments, or an import with the comments on its line.
struct Item<'a> {
    text: &'a str,
    import: Option<Import>,
    /// Behind an empty line.
    spaced: bool,
    end: usize,
}

#[derive(Clone)]
struct Import {
    group: usize,
    source: String,
    side_effect: bool,
}

impl Import {
    fn new(declaration: &ImportDeclaration) -> Self {
        let source = declaration.source.value.as_str().unwrap_or_default();
        let source = source.split('?').next().unwrap_or(source);
        Self {
            group: group(source),
            source: source.to_lowercase(),
            side_effect: declaration.specifiers.is_none(),
        }
    }
}

/// Built-in modules, packages, the project's own aliases, relative paths, then style sheets.
fn group(source: &str) -> usize {
    let style = Path::new(source).extension().is_some_and(|ext| {
        ["css", "scss", "sass", "less", "styl", "pcss", "sss"]
            .iter()
            .any(|style| ext == *style)
    });
    if style {
        4
    } else if ["node:", "bun:"]
        .iter()
        .any(|name| source.starts_with(name))
        || nodejs_built_in_modules::is_nodejs_builtin_module(source)
    {
        0
    } else if source.starts_with('.') {
        3
    } else if ["~/", "@/", "#"]
        .iter()
        .any(|name| source.starts_with(name))
    {
        2
    } else {
        1
    }
}

/// Sorts formatted code. None if there is nothing to do.
pub fn sort(src: &str, kind: SourceType) -> Option<String> {
    if !src.contains("import") || src.contains("dprint-ignore-file") {
        return None;
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, src, kind).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let program = &parsed.program;
    let comments: Vec<_> = program
        .comments
        .iter()
        .map(|c| (c.span.start as usize, c.span.end as usize))
        .collect();
    let mut out = String::new();
    let mut copied = 0;
    let mut run: Vec<&ImportDeclaration> = Vec::new();
    let mut after = program
        .directives
        .last()
        .map(|directive| directive.span.end)
        .or(program.hashbang.as_ref().map(|hashbang| hashbang.span.end))
        .unwrap_or(0) as usize;
    let mut flush = |run: &mut Vec<&ImportDeclaration>, after: usize| {
        if let Some((range, text)) = (run.len() > 1)
            .then(|| items(src, after, run, &comments))
            .flatten()
        {
            out.push_str(&src[copied..range.start]);
            out.push_str(&text);
            copied = range.end;
        }
        run.clear();
    };
    let mut end = after;
    for statement in &program.body {
        let span = statement.span();
        // Such an import keeps its place, and the others stay on their side of it.
        let kept = comments.iter().any(|(start, stop)| {
            *start >= end
                && *stop <= span.start as usize
                && src[*start..*stop].contains("dprint-ignore")
        });
        match statement {
            Statement::ImportDeclaration(declaration) if !kept => run.push(declaration),
            _ => {
                flush(&mut run, after);
                after = span.end as usize;
            }
        }
        end = span.end as usize;
    }
    flush(&mut run, after);
    if copied == 0 {
        return None;
    }
    out.push_str(&src[copied..]);
    (out != src).then_some(out)
}

/// The lines of consecutive imports in their new order, and what they replace.
fn items(
    src: &str,
    after: usize,
    run: &[&ImportDeclaration],
    comments: &[(usize, usize)],
) -> Option<(std::ops::Range<usize>, String)> {
    let mut parts: Vec<(usize, usize, Option<Import>)> = Vec::new();
    for declaration in run {
        let span = declaration.span;
        parts.push((
            span.start as usize,
            span.end as usize,
            Some(Import::new(declaration)),
        ));
    }
    let last = parts.last()?.1;
    let line_end = |at: usize| src[at..].find('\n').map_or(src.len(), |i| at + i);
    let imports = parts.len();
    let mut limit = line_end(last);
    // The comments behind the previous statement belong to it.
    let mut first = after;
    for &(start, end) in comments {
        if start < after {
            continue;
        }
        if !src[first..start].contains('\n') && first > 0 {
            first = end;
        } else if start < limit
            && !parts[..imports]
                .iter()
                .any(|(from, to, _)| (*from..*to).contains(&start))
        {
            parts.push((start, end, None));
            limit = limit.max(end);
        }
    }
    parts.sort_unstable_by_key(|(start, ..)| *start);

    let mut items: Vec<Item> = Vec::new();
    let from = parts.first()?.0;
    let mut end = first;
    for (start, stop, import) in parts {
        let between = &src[end..start];
        if !between.trim().is_empty() {
            return None;
        }
        let breaks = between.matches('\n').count();
        end = stop;
        match items.last_mut() {
            Some(item) if breaks == 0 => {
                if import.is_some() && item.import.is_some() {
                    return None;
                }
                item.text = &src[item.end - item.text.len()..stop];
                item.end = stop;
                item.import = item.import.take().or(import);
            }
            _ => items.push(Item {
                text: &src[start..stop],
                import,
                spaced: breaks > 1 && !items.is_empty(),
                end: stop,
            }),
        }
    }
    Some((from..end, arrange(items)))
}

struct Unit<'a> {
    /// Comments directly above.
    above: Vec<&'a str>,
    text: &'a str,
    import: Import,
}

fn arrange(items: Vec<Item>) -> String {
    let mut units: Vec<Unit> = Vec::new();
    // Comments with an empty line below them stay at their position in the list.
    let mut loose: Vec<Vec<&str>> = vec![Vec::new()];
    let mut spaced = Vec::new();
    let mut top = String::new();
    let mut above = Vec::new();
    let mut gap = false;
    for item in items {
        if item.spaced {
            gap = true;
            if units.is_empty() {
                for comment in above.drain(..) {
                    top.push_str(comment);
                    top.push('\n');
                }
                top.push('\n');
            } else {
                loose.last_mut().unwrap().append(&mut above);
            }
        }
        match item.import {
            Some(import) => {
                spaced.push(take(&mut gap));
                loose.push(Vec::new());
                units.push(Unit {
                    above: take(&mut above),
                    text: item.text,
                    import,
                });
            }
            None => above.push(item.text),
        }
    }

    // Imports without names keep their position: their order is why they are there.
    let mut order: Vec<usize> = (0..units.len())
        .filter(|&i| !units[i].import.side_effect)
        .collect();
    order.sort_by(|&a, &b| {
        let (a, b) = (&units[a].import, &units[b].import);
        a.group
            .cmp(&b.group)
            .then_with(|| natord::compare(&a.source, &b.source))
    });
    let mut order = order.into_iter();
    let order: Vec<usize> = (0..units.len())
        .map(|i| {
            if units[i].import.side_effect {
                i
            } else {
                order.next().unwrap()
            }
        })
        .collect();

    let mut lines = Vec::new();
    let mut previous = None;
    let mut started = false;
    for (slot, unit) in order.into_iter().map(|i| &units[i]).enumerate() {
        let empty = match previous.map(|group: usize| group.cmp(&unit.import.group)) {
            Some(Ordering::Less) => started,
            Some(Ordering::Greater) => started && spaced[slot],
            _ => false,
        };
        if empty {
            lines.push("");
        }
        previous = Some(unit.import.group);
        started |= !unit.import.side_effect;
        lines.extend(&unit.above);
        lines.push(unit.text);
        lines.extend(&loose[slot + 1]);
    }
    top + &lines.join("\n")
}
