use crate::inline_ignore::{InlineIgnore, directive};
use crate::{LabelIndent, Options, usings};
use std::{borrow::Cow, ops::Range};
use tree_sitter::{Node, Parser, Tree};

pub fn format(src: &str, opts: &Options) -> Result<String, String> {
    let (out, tree) = rewrite_from(src, opts, 0, "", "", false, 0)?;
    if !opts.sort_usings {
        return Ok(out);
    }
    usings::sort(&out, tree.root_node(), opts)
}

pub fn block(src: &str, opts: &Options, depth: usize, members: bool) -> Result<String, String> {
    let (prefix, suffix) = if members {
        ("class Razor {\n", "\n}")
    } else {
        ("class Razor { void Render() {\n", "\n} }")
    };
    rewrite(src, opts, depth, prefix, suffix, false)
}

const EXPRESSION: (&str, &str) = ("class Razor { object Value => (\n", "\n); }");

/// On one line.
pub fn expression(src: &str, opts: &Options) -> Result<String, String> {
    rewrite(src, opts, 0, EXPRESSION.0, EXPRESSION.1, true)
}

/// Broken into lines where it is too wide. `used` is the space on the first line that other text needs.
pub fn wrapped_expression(
    src: &str,
    opts: &Options,
    depth: usize,
    used: usize,
) -> Result<String, String> {
    rewrite_from(src, opts, depth, EXPRESSION.0, EXPRESSION.1, false, used).map(|(out, _)| out)
}

// Work around grammar ambiguities only in the parser's copy. Keep byte offsets
// identical so layout and both syntax checks always use the original spelling.
fn parser_input(src: &str) -> String {
    let mut input = src.replace("'\0'", "'x'");
    for (i, _) in src.match_indices("async") {
        if !src[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_')
            && src[i + 5..].trim_start().starts_with([':', ')'])
        {
            input.replace_range(i..i + 5, "axync");
        }
    }
    let mut offset = 0;
    for line in src.split_inclusive('\n') {
        offset += line.len();
        let directive = line.trim_start();
        let start = offset - directive.len();
        if let Some(rest) = directive.strip_prefix("#pragma checksum \"")
            && let Some((path, _)) = rest.split_once('"')
        {
            let i = offset - rest.len();
            input.replace_range(i..i + path.len(), &path.replace('\\', "/"));
        } else if directive.starts_with("#elseif (") && directive.trim_end().ends_with(')') {
            // .NET templates spell #elif as #elseif.
            input.replace_range(start..start + 7, "#elif  ");
        } else if directive.starts_with("#if (")
            && let Some((_, value)) = directive.split_once("== \"")
            && let Some(name) = value.trim_end().strip_suffix("\")")
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            let i = offset - value.len() - 1;
            input.replace_range(i..i + name.len() + 2, &format!("_{name}_"));
        }
    }
    input
}

// Tree-sitter treats everything after #elif as opaque. Check the other
// template expansions too, including declarations sharing a single body.
fn check_template(parser: &mut Parser, src: &str, input: &str, root: Node) -> Result<(), String> {
    let mut alternate: Vec<_> = input.lines().collect();
    let mut fallback = alternate.clone();
    let mut stack = Vec::new();
    let mut offset = 0;
    for (i, line) in src.split_inclusive('\n').enumerate() {
        offset += line.len();
        let line = line.trim_start();
        let start = offset - line.len();
        if !line.starts_with('#')
            || !root
                .descendant_for_byte_range(start, start + 1)
                .is_some_and(|node| matches!(node.kind(), "#" | "preproc_else"))
        {
            continue;
        }
        let line = line.trim_end();
        if line.starts_with("#if ") {
            stack.push((i, false));
        } else if line == "#endif" {
            stack.pop();
        } else if let Some(condition) = line.strip_prefix("#elseif (") {
            let Some((start, seen)) = stack.last_mut() else {
                return Err(format!("orphan template branch at {}", i + 1));
            };
            let name = condition.strip_suffix(')').unwrap_or_default();
            if *seen || name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
                return Err(format!("unsupported template condition at {}", i + 1));
            }
            alternate[*start + 1..=i].fill("");
            *seen = true;
        } else if line == "#else"
            && let Some(&(start, true)) = stack.last()
        {
            fallback[start + 1..=i].fill("");
        }
    }
    if !stack.is_empty() {
        return Err("unclosed template conditional".into());
    }
    parse_checked(parser, &alternate.join("\n"))?;
    parse_checked(parser, &fallback.join("\n"))?;
    Ok(())
}

// With no project defines, a simple #if SYMBOL branch is inactive. Only
// shield complete, unnested branches whose directives the C# parser recognized.
// A block-comment surrogate keeps the span atomic when printing the original.
fn inactive_regions(src: &str, tree: &Tree) -> Option<String> {
    if !src.contains("#if ") || src.contains("#define") {
        return None;
    }
    let mut masked = None;
    let mut begin = None;
    let mut pos = 0;
    for line in src.split_inclusive('\n') {
        pos += line.len();
        let text = line.trim_start();
        let start = pos - text.len();
        if !text.starts_with('#') {
            continue;
        }
        let hash = tree
            .root_node()
            .descendant_for_byte_range(start, start + 1)?;
        if hash.kind() != "#" {
            continue;
        }
        let previous = begin.take();
        if let Some(name) = text.trim_end().strip_prefix("#if ") {
            if name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                && !matches!(name, "true" | "false")
                && hash.next_sibling()?.kind() == "preproc_if"
            {
                begin = Some(start);
            }
        } else if text.trim_end() == "#endif"
            && hash.next_sibling()?.kind() == "preproc_endif"
            && let Some(from) = previous
        {
            let end = start + "#endif".len();
            let input = masked.get_or_insert_with(|| src.to_owned());
            input.replace_range(from..end, &format!("/*{}*/", " ".repeat(end - from - 4)));
        }
    }
    masked
}

fn parse(parser: &mut Parser, src: &str) -> Result<Tree, String> {
    let template = src.contains("#elseif (");
    if !template && !src.contains('\0') {
        let result = parse_checked(parser, src);
        if result.is_ok() {
            return result;
        }
    }
    let input = parser_input(src);
    let tree = match parse_checked(parser, &input) {
        Err(err) if !template && input.contains("#if ") => {
            let masked = parser
                .parse(&input, None)
                .and_then(|tree| inactive_regions(&input, &tree))
                .ok_or_else(|| err.clone())?;
            parse_checked(parser, &masked).map_err(|_| err)?
        }
        other => other?,
    };
    if template {
        check_template(parser, src, &input, tree.root_node())?;
    }
    Ok(tree)
}

fn parse_checked(parser: &mut Parser, src: &str) -> Result<Tree, String> {
    let tree = parser.parse(src, None).ok_or("C# parsing failed")?;
    let mut n = tree.root_node();
    if n.has_error() {
        while let Some(child) = n.children(&mut n.walk()).find(Node::has_error) {
            n = child;
        }
        let p = n.start_position();
        return Err(format!("invalid C# at {}:{}", p.row + 1, p.column + 1));
    }
    Ok(tree)
}

const TOO_DEEP: &str = "C# nesting limit exceeded";

fn rewrite(
    src: &str,
    opts: &Options,
    depth: usize,
    prefix: &str,
    suffix: &str,
    inline: bool,
) -> Result<String, String> {
    rewrite_from(src, opts, depth, prefix, suffix, inline, 0).map(|(out, _)| out)
}

/// Also returns the syntax tree of the result.
fn rewrite_from(
    src: &str,
    opts: &Options,
    depth: usize,
    prefix: &str,
    suffix: &str,
    inline: bool,
    used: usize,
) -> Result<(String, Tree), String> {
    let run = |limit| rewrite_within(limit, src, opts, depth, prefix, suffix, inline, used);
    match run(256) {
        // Each operator in a long chain adds a level. Such files are rare, so only they pay for a
        // stack that is large enough.
        Err(e) if e == TOO_DEEP => std::thread::scope(|scope| {
            std::thread::Builder::new()
                .stack_size(128 << 20)
                .spawn_scoped(scope, || run(10_000))
                .map_err(|e| e.to_string())?
                .join()
                .map_err(|_| "C# formatting failed")?
        }),
        result => result,
    }
}

#[allow(clippy::too_many_arguments)]
fn rewrite_within(
    limit: usize,
    src: &str,
    opts: &Options,
    depth: usize,
    prefix: &str,
    suffix: &str,
    inline: bool,
    used: usize,
) -> Result<(String, Tree), String> {
    let mut parser = Parser::new();
    parser
        .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
        .map_err(|e| e.to_string())?;
    let input = if prefix.is_empty() {
        Cow::Borrowed(src)
    } else {
        Cow::Owned(format!("{prefix}{src}{suffix}"))
    };
    let tree = parse(&mut parser, &input)?;
    let mut layout = Layout {
        src: &input,
        range: prefix.len()..prefix.len() + src.len(),
        tokens: vec![],
        groups: vec![],
        opts,
        base: depth,
        limit,
        moved: vec![],
    };
    layout.collect(tree.root_node(), "", "", depth, 0, None)?;
    if !layout.moved.is_empty() {
        let mut sorted = src.to_owned();
        // From the end, so that the other positions stay valid.
        layout.moved.sort_by_key(|(range, _)| range.start);
        for (range, words) in layout.moved.iter().rev() {
            sorted.replace_range(range.start - prefix.len()..range.end - prefix.len(), words);
        }
        return rewrite_within(limit, &sorted, opts, depth, prefix, suffix, inline, used);
    }
    let output = layout.render(inline, used);
    if output != src.trim_end_matches('\n') {
        let formatted = if prefix.is_empty() {
            Cow::Borrowed(output.as_str())
        } else {
            Cow::Owned(format!("{prefix}{output}{suffix}"))
        };
        let check =
            parse(&mut parser, &formatted).map_err(|e| format!("formatter produced {e}"))?;
        // The grammar omits optional punctuation from its visible children.
        let trees = (tree.root_node(), check.root_node());
        if !unchanged(trees.0, trees.1, &input, &formatted, opts.trailing_commas) {
            return Err("formatting would change C# syntax or tokens".into());
        }
        return Ok((output, check));
    }
    Ok((output, tree))
}

// Keep the contents of literals and inactive conditional branches byte-for-byte.
fn atomic(node: Node) -> bool {
    node.child_count() == 0
        || matches!(
            node.kind(),
            "interpolated_string_expression"
                | "string_literal"
                | "verbatim_string_literal"
                | "raw_string_literal"
                | "character_literal"
                | "documentation_comment"
                | "ignored_directive"
        )
        || node.kind().starts_with("preproc_")
}

/// `commas` allows a comma after the last item of a list to come or go.
fn unchanged(a: Node, b: Node, left: &str, right: &str, commas: bool) -> bool {
    let mut pairs = vec![(a, b, "")];
    let mut ignored = (vec![], vec![]);
    while let Some((a, b, parent)) = pairs.pop() {
        if a.kind_id() != b.kind_id() {
            return false;
        }
        if commas && trailing_comma(a.kind(), parent) && !atomic(a) && !atomic(b) {
            let items = |n: Node<'_>, ignored: &mut Vec<usize>| {
                let comma = last_comma(n);
                ignored.extend(comma.map(|i| n.child(i as u32).unwrap().start_byte()));
                comma
            };
            let (x, y) = (items(a, &mut ignored.0), items(b, &mut ignored.1));
            let count =
                |n: Node, comma: Option<usize>| n.child_count() - u32::from(comma.is_some());
            if count(a, x) != count(b, y) {
                return false;
            }
            let (mut p, mut q) = (a.walk(), b.walk());
            let left = a.children(&mut p).enumerate();
            let right = b.children(&mut q).enumerate();
            let left = left.filter(|(i, _)| Some(*i) != x).map(|(_, n)| n);
            let right = right.filter(|(i, _)| Some(*i) != y).map(|(_, n)| n);
            pairs.extend(left.zip(right).map(|(x, y)| (x, y, a.kind())));
            continue;
        }
        if a.child_count() != b.child_count() {
            return false;
        }
        let (x, y) = (&left[a.byte_range()], &right[b.byte_range()]);
        let same = if a.kind() == "documentation_comment" {
            let lines = x.lines().map(str::trim_start);
            lines.eq(y.lines().map(str::trim_start))
        } else if atomic(a) {
            x.trim_end_matches('\n') == y.trim_end_matches('\n')
        } else {
            let (mut p, mut q) = (a.walk(), b.walk());
            let children = a.children(&mut p).zip(b.children(&mut q));
            pairs.extend(children.map(|(x, y)| (x, y, a.kind())));
            true
        };
        if !same {
            return false;
        }
    }
    let text = |text: &str, mut ignored: Vec<usize>| {
        ignored.sort_unstable();
        let mut bytes = text.as_bytes().to_vec();
        for i in ignored {
            bytes[i] = b' ';
        }
        bytes.retain(|b| !b.is_ascii_whitespace());
        bytes
    };
    if ignored.0.is_empty() && ignored.1.is_empty() {
        crate::same_text(left, right)
    } else {
        text(left, ignored.0) == text(right, ignored.1)
    }
}

/// Lists in braces or brackets that get a comma after the last item when they are broken. Patterns
/// may have one too, but nobody writes it. In `new() { { key, value } }` the inner list may not.
fn trailing_comma(kind: &str, parent: &str) -> bool {
    (kind, parent) != ("initializer_expression", "initializer_expression")
        && matches!(
            kind,
            "initializer_expression"
                | "anonymous_object_creation_expression"
                | "with_expression"
                | "collection_expression"
                | "switch_expression"
                | "enum_member_declaration_list"
        )
}

/// The position of a comma after the last item.
fn last_comma(list: Node) -> Option<usize> {
    let mut cursor = list.walk();
    let children: Vec<_> = list.children(&mut cursor).map(|n| n.kind()).collect();
    let mut last = children.iter().enumerate().rev().skip(1);
    let mut last = last.by_ref().filter(|(_, kind)| !kind.ends_with("comment"));
    let (i, kind) = last.next()?;
    let item = last
        .next()
        .is_some_and(|(_, kind)| !matches!(*kind, "{" | "["));
    (*kind == "," && item).then_some(i)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Gap {
    Tight,
    Space,
    Line,
    Blank,
}

struct Token<'a> {
    text: &'a str,
    parent: &'a str,
    kind: &'a str,
    depth: usize,
    gap: Gap,
    end: usize,
    wrap: Option<usize>,
    /// A comma after the last item. It is only printed where the list is broken.
    trailing: Option<List>,
}

#[derive(Clone, Copy)]
enum List {
    /// Always broken, such as an `enum`.
    Expanded,
    Group(usize),
}

impl Token<'_> {
    fn directive(&self) -> bool {
        self.kind.starts_with("preproc_")
            || matches!(self.kind, "#" | "ignored_directive" | "shebang_directive")
    }
    fn comment(&self) -> bool {
        matches!(self.kind, "comment" | "documentation_comment")
    }
    fn generic(&self) -> bool {
        matches!(
            self.parent,
            "type_argument_list" | "type_parameter_list" | "function_pointer_type"
        )
    }
    fn operator(&self) -> bool {
        matches!(
            self.parent,
            "binary_expression" | "assignment_expression" | "conditional_expression"
        ) && self.kind == self.text
            && !matches!(self.text, "this" | "base" | "#")
    }
    /// Everything that `csharp_space_around_binary_operators` covers.
    fn binary(&self) -> bool {
        self.operator() && self.parent != "conditional_expression"
            || self.parent == "relational_pattern" && self.kind == self.text
            || self.parent == "with_initializer" && self.text == "="
    }
    fn control(&self) -> bool {
        matches!(
            self.parent,
            "if_statement"
                | "for_statement"
                | "foreach_statement"
                | "while_statement"
                | "do_statement"
                | "using_statement"
                | "switch_statement"
                | "lock_statement"
                | "fixed_statement"
                | "catch_declaration"
                | "catch_filter_clause"
        )
    }
}

#[derive(Default)]
struct Group {
    end: usize,
    split: Option<bool>,
    list: bool,
    brace: Option<usize>,
    dots: usize,
    /// Dots before the first call.
    path: Vec<usize>,
    /// The group those dots move to. If it splits, the calls after it do too.
    prefix: Option<usize>,
    call: Option<usize>,
    /// The token inside the last lambda argument that everything before can share a line with.
    hug: Option<usize>,
    /// The group of that lambda's body if it is an expression. Splits instead of this one.
    body: Option<usize>,
    /// It is such a body.
    lambda: bool,
    /// Its lines start below the first operand, without another level.
    aligned: bool,
    /// First token and group of the condition in `a ? b : c`.
    condition: Option<(usize, Option<usize>)>,
}

fn chain(k: &str) -> bool {
    matches!(
        k,
        "invocation_expression"
            | "member_access_expression"
            | "conditional_access_expression"
            | "element_access_expression"
            | "postfix_unary_expression"
    )
}

/// Where the call `F(a, x => ...)` can break so that everything before stays on its line.
enum Hug<'a> {
    /// Before or after this brace or paren, which lays out the rest.
    Open(Node<'a>),
    /// After this arrow. The body and the closing paren get their own lines.
    Arrow(Node<'a>),
}

/// The break inside a lambda that is the last argument and the only function in its list.
fn hug<'a>(list: Node<'a>, argument: Node<'a>) -> Option<Hug<'a>> {
    let value = |argument: Node<'a>| argument.named_child(argument.named_child_count() as u32 - 1);
    let function = |node: Node| {
        matches!(
            node.kind(),
            "lambda_expression" | "anonymous_method_expression"
        )
    };
    let lambda = value(argument)?;
    if list.kind() != "argument_list"
        || lambda.kind() != "lambda_expression"
        || argument.next_named_sibling().is_some()
    {
        return None;
    }
    let mut before = list.named_children(&mut list.walk()).collect::<Vec<_>>();
    before.pop();
    if before
        .iter()
        .any(|other| other.kind() != "argument" || value(*other).is_some_and(function))
    {
        return None;
    }
    let child = |node: Node<'a>, kind| node.children(&mut node.walk()).find(|n| n.kind() == kind);
    let body = lambda.child_by_field_name("body")?;
    let filled = |node: &Node| node.named_child_count() > 0;
    match body.kind() {
        "block" => child(body, "{").map(Hug::Open),
        "anonymous_object_creation_expression" if filled(&body) => child(body, "{").map(Hug::Open),
        "object_creation_expression" | "implicit_object_creation_expression" => {
            // Empty lists never split.
            if let Some(braces) = child(body, "initializer_expression").filter(filled) {
                child(braces, "{").map(Hug::Open)
            } else {
                let arguments = child(body, "argument_list").filter(filled)?;
                child(arguments, "(").map(Hug::Open)
            }
        }
        "raw_string_literal" => None,
        _ => child(lambda, "=>").map(Hug::Arrow),
    }
}

struct Layout<'a> {
    groups: Vec<Group>,
    src: &'a str,
    range: Range<usize>,
    opts: &'a Options,
    /// The depth of the outermost statements.
    base: usize,
    limit: usize,
    tokens: Vec<Token<'a>>,
    /// Modifiers in the wrong order, with what belongs in their place.
    moved: Vec<(Range<usize>, &'a str)>,
}

impl<'a> Layout<'a> {
    fn token(
        &self,
        text: &'a str,
        kind: &'a str,
        parent: &'a str,
        depth: usize,
        start: usize,
    ) -> Token<'a> {
        let mut t = Token {
            text,
            parent,
            kind,
            depth,
            wrap: None,
            trailing: None,
            gap: Gap::Tight,
            end: start + text.len(),
        };
        if let Some(prev) = self.tokens.iter().rfind(|t| t.trailing.is_none()) {
            // The line breaks around a comma that may go away do not count twice.
            let end = self.tokens.last().map_or(prev.end, |last| last.end);
            t.gap = gap(prev, &t, &self.src[end..start], self.opts);
        }
        t
    }

    /// Before the closing brace: marks the comma after the last item or adds one.
    fn end_list(&mut self, start: usize, kind: &'a str, list: List) {
        let last = self.tokens[start..].iter().rposition(|t| {
            // A longer comment is an ignored range or an inactive `#if`.
            !t.comment() || t.text.starts_with('#') || t.text.contains('\n')
        });
        let Some(i) = last.map(|i| start + i) else {
            return;
        };
        let t = &self.tokens[i];
        if t.comment() || t.directive() || t.kind == "ignored" {
            return;
        }
        // The list is empty.
        if matches!(t.text, "{" | "[") {
            return;
        }
        if t.parent == kind && t.kind == "," {
            self.tokens[i].trailing = Some(list);
            return;
        }
        let mut comma = Token {
            text: ",",
            kind: ",",
            parent: kind,
            depth: t.depth,
            gap: Gap::Tight,
            end: t.end,
            wrap: None,
            trailing: Some(list),
        };
        comma.gap = gap(t, &comma, "", self.opts);
        self.tokens.insert(i + 1, comma);
    }

    /// Notes modifiers that are not in the preferred order. `partial`, `const` and `fixed` have
    /// to stay last, and a modifier that is not in the preferred order keeps all in place.
    fn sort_modifiers(&mut self, n: Node<'a>) {
        let rank = |n: Node| {
            let word = &self.src[n.byte_range()];
            if matches!(word, "partial" | "const" | "fixed") {
                return Some(usize::MAX);
            }
            let mut order = self.opts.modifier_order.split(',');
            order.position(|w| w == word)
        };
        let nodes: Vec<_> = n.children(&mut n.walk()).collect();
        let mut moved = vec![];
        for run in nodes.chunk_by(|a, b| a.kind() == "modifier" && b.kind() == "modifier") {
            let ranks: Option<Vec<_>> = run.iter().map(|n| rank(*n)).collect();
            if let Some(ranks) = ranks.filter(|ranks| !ranks.is_sorted()) {
                let mut order: Vec<_> = (0..run.len()).collect();
                order.sort_by_key(|&i| ranks[i]);
                let words = order.iter().map(|&i| &self.src[run[i].byte_range()]);
                moved.extend(run.iter().map(Node::byte_range).zip(words));
            }
        }
        self.moved.extend(moved);
    }

    fn collect(
        &mut self,
        n: Node<'a>,
        parent: &'a str,
        outer: &'a str,
        depth: usize,
        level: usize,
        inherited: Option<usize>,
    ) -> Result<(), String> {
        if n.end_byte() <= self.range.start || n.start_byte() >= self.range.end {
            return Ok(());
        }
        if level >= self.limit {
            return Err(TOO_DEEP.into());
        }
        let kind = n.kind();
        if atomic(n) {
            let text = self.src[n.byte_range()].trim_end_matches('\n');
            if text.is_empty() {
                return Ok(());
            }
            let mut t = self.token(text, kind, parent, depth, n.start_byte());
            if t.text == "]"
                && parent == "attribute_list"
                && !matches!(
                    outer,
                    "parameter" | "receiver_parameter" | "type_parameter" | "lambda_expression"
                )
            {
                t.parent = "declaration_attribute";
            }
            self.tokens.push(t);
            return Ok(());
        }
        let start = self.tokens.len();
        let mut list = None;
        let mut group = inherited;
        if group.is_none()
            && (chain(kind)
                || matches!(
                    kind,
                    "binary_expression" | "conditional_expression" | "query_expression"
                ))
        {
            group = Some(self.groups.len());
            self.groups.push(Group {
                aligned: kind == "binary_expression" && self.aligned(n),
                ..Group::default()
            });
        }
        let own_line = || own_line(n, parent, self.opts);
        let case_indent = kind == "switch_section" && case_indent(n, self.opts);
        let mut inside = false;
        let mut after_label = false;
        let mut sorted = self.opts.modifier_order.is_empty();
        let mut previous = "";
        let mut previous_tall = false;
        let mut cursor = n.walk();
        let expanded = matches!(
            kind,
            "block"
                | "declaration_list"
                | "enum_member_declaration_list"
                | "switch_body"
                | "switch_expression"
                | "extension_body"
        ) || kind == "accessor_list"
            && n.children(&mut n.walk()).any(|child| {
                !self.src[child.byte_range()].trim_end().ends_with(';')
                    && child.kind() == "accessor_declaration"
            });
        let marker = |node: Node| {
            if node.kind() != "comment" {
                return None;
            }
            directive(self.src[node.byte_range()].strip_prefix("//")?)
        };
        let mut ignore = InlineIgnore::default();
        let mut children = n.children(&mut cursor);
        while let Some(child) = children.next() {
            let k = child.kind();
            // The grammar hides the opening paren of (x, out y) => ... .
            if kind == "lambda_expression" {
                let from = self
                    .tokens
                    .last()
                    .map_or(n.start_byte(), |t| t.end.max(n.start_byte()));
                let before = self.src[from..child.start_byte()].trim_start();
                if before.starts_with('(') {
                    let pos = child.start_byte() - before.len();
                    self.tokens.push(self.token("(", "(", kind, depth, pos));
                }
            }
            if k == "}" {
                inside = false
            }
            if self.opts.trailing_commas && matches!(k, "}" | "]") && trailing_comma(kind, parent) {
                let list = list.map_or(List::Expanded, List::Group);
                self.end_list(start, kind, list);
            }
            if k == "modifier" && previous == k && !sorted {
                sorted = true;
                self.sort_modifiers(n);
            }
            let unbraced = matches!(
                kind,
                "if_statement"
                    | "for_statement"
                    | "foreach_statement"
                    | "while_statement"
                    | "do_statement"
                    | "using_statement"
                    | "lock_statement"
                    | "fixed_statement"
            ) && k.ends_with("_statement")
                && !(previous == "else" && k == "if_statement");
            let index = self.tokens.len();
            let next = self.groups.len();
            let context = if kind == "labeled_statement"
                && !after_label
                && self.opts.label_indent == LabelIndent::FlushLeft
            {
                "flush_left"
            } else if expanded && k == "{" && !own_line() {
                "hugged"
            } else if expanded && matches!(k, "{" | "}") {
                "expanded"
            } else if k == "(" && kind == "parameter_list" && parent == "lambda_expression" {
                "lambda_expression"
            } else {
                kind
            };
            let share = chain(kind) && chain(k)
                || kind == "binary_expression"
                    && k == kind
                    && n.child_by_field_name("operator").map(|op| op.kind_id())
                        == child.child_by_field_name("operator").map(|op| op.kind_id());
            let child_depth = if kind == "labeled_statement" && !after_label {
                self.label_depth(depth)
            } else {
                depth + usize::from(inside || after_label && case_indent || unbraced)
            };
            if let Some(last) = ignore.end(child, &mut children, marker, || {
                k.ends_with("_statement") || k.ends_with("_declaration") || k == "block"
            })? {
                let start = child.start_byte();
                self.tokens.push(self.token(
                    &self.src[start..last.end_byte()],
                    if k == "comment" { "comment" } else { "ignored" },
                    context,
                    child_depth,
                    start,
                ));
            } else {
                self.collect(
                    child,
                    context,
                    parent,
                    child_depth,
                    level + 1,
                    if share { group } else { None },
                )?;
            }
            if kind == "conditional_expression"
                && let Some(id) = group
            {
                let nested = (self.groups.len() > next).then_some(next);
                if self.groups[id].condition.is_none() {
                    let operators = nested.filter(|_| k == "binary_expression");
                    self.groups[id].condition = Some((start, operators));
                } else if k == kind
                    && let Some(nested) = nested
                {
                    // Every step of `a ? b : c ? d : e` breaks if the first one does.
                    self.groups[nested].prefix = group;
                }
            }
            if self.tokens.len() == index {
                continue;
            }
            // `a, // why` explains `a`, so it stays there. The next item breaks as if it were absent.
            if k == "comment"
                && index > start
                && matches!(previous, "," | ":" | "(" | "[" | "{" | ";")
                && self.ends_line(child)
            {
                continue;
            }
            if k == "{" && expanded {
                inside = kind != "switch_body" || self.opts.indent_switch_labels
            }
            if k == "argument_list"
                && let Some(id) = group
            {
                let g = &mut self.groups[id];
                g.call = Some(index);
                // Properties before the first call stay with their object if they fit, as in
                // `db.Orders`.
                let mut path = std::mem::take(&mut g.path);
                if let Some(end) = path.pop()
                    && !path.is_empty()
                {
                    g.dots -= path.len();
                    let wrap = Some(self.groups.len());
                    self.groups[id].prefix = wrap;
                    self.groups.push(Group {
                        end,
                        ..Group::default()
                    });
                    for dot in path {
                        self.tokens[dot].wrap = wrap;
                    }
                }
            }
            let at_end = kind == "binary_expression" && self.opts.operator_at_line_end;
            let operator = self.tokens[start..index]
                .iter()
                .rfind(|t| !t.comment())
                .is_some_and(Token::operator);
            let commented = index > 0 && self.tokens[index - 1].text.starts_with("//");
            let after_comment = index > start && self.tokens[index - 1].comment();
            let t = &mut self.tokens[index];
            if (k == "("
                && !matches!(
                    kind,
                    "cast_expression" | "typeof_expression" | "sizeof_expression"
                ))
                || (k == "["
                    && !matches!(
                        kind,
                        "array_rank_specifier" | "implicit_array_creation_expression"
                    ))
                || (k == "{" && !expanded)
            {
                list = Some(self.groups.len());
                let brace = k == "{" && own_line();
                if brace {
                    t.wrap = list;
                }
                self.groups.push(Group {
                    brace: brace.then_some(index),
                    list: true,
                    ..Group::default()
                });
            } else if let Some(id) = list {
                if k == "argument"
                    && let Some(hug) = hug(n, child)
                {
                    let (Hug::Open(node) | Hug::Arrow(node)) = hug;
                    let at = self.tokens[index..]
                        .iter()
                        .position(|t| t.end == node.end_byte() && t.text == node.kind())
                        .map(|i| index + i);
                    if let Hug::Open(_) = hug {
                        self.groups[id].hug = at;
                    } else if let Some(body) = at.map(|i| i + 1)
                        && self.tokens[body].wrap.is_none()
                        && !self.tokens[body].comment()
                    {
                        self.tokens[body].wrap = Some(self.groups.len());
                        self.groups[id].hug = at;
                        self.groups[id].body = Some(self.groups.len());
                        self.groups.push(Group {
                            lambda: true,
                            ..Group::default()
                        });
                    }
                }
                let t = &mut self.tokens[index];
                if matches!(k, ")" | "]" | "}") {
                    if after_comment || !matches!(previous, "(" | "[" | "{") {
                        self.groups[id].end = index;
                        if let Some(body) = self.groups[id].body {
                            self.groups[body].end = index;
                        }
                        t.wrap = Some(id);
                    }
                    list = None;
                } else if matches!(previous, "(" | "[" | "{" | "," | ";")
                    || k == "accessor_declaration"
                {
                    t.wrap = Some(id);
                }
            } else if matches!(k, "." | "?") && chain(kind)
                || t.operator() && !child.is_named() && !at_end
                || at_end && operator && !t.comment() && !t.directive()
                || at_end && t.operator() && commented
                || kind == "query_expression" && k.ends_with("_clause") && index > start
            {
                t.wrap = group;
                if chain(kind)
                    && let Some(id) = group
                {
                    let g = &mut self.groups[id];
                    g.dots += 1;
                    if g.call.is_none() {
                        g.path.push(index);
                    }
                }
            }
            if k == ":" && matches!(kind, "switch_section" | "labeled_statement") {
                after_label = true
            }
            // Such as a property with a body.
            let tall = k.ends_with("_declaration")
                && kind != "enum_member_declaration_list"
                && self.tokens[index..]
                    .iter()
                    .any(|t| t.text == "{" && matches!(t.parent, "expanded" | "hugged"));
            if index > start {
                let last = &self.tokens[index - 1];
                let before = &self.src[last.end..child.start_byte()];

                let t = &mut self.tokens[index];
                let blank = (previous == "using_directive"
                    && k != "using_directive"
                    && !t.comment()
                    && !t.directive())
                    || (kind == "file_scoped_namespace_declaration" && previous == ";")
                    || (matches!(
                        kind,
                        "compilation_unit"
                            | "declaration_list"
                            | "extension_body"
                            | "file_scoped_namespace_declaration"
                    ) && previous.ends_with("_declaration")
                        && k.ends_with("_declaration")
                        && !(k == previous
                            && matches!(
                                k,
                                "field_declaration"
                                    | "property_declaration"
                                    | "event_field_declaration"
                            )));
                let separate = self.opts.separate_members
                    && if kind == "enum_member_declaration_list" {
                        previous == "," && k == "documentation_comment"
                    } else {
                        previous.ends_with("_declaration")
                            && (k == "documentation_comment"
                                || k.ends_with("_declaration")
                                    && (previous_tall
                                        || tall
                                        || child
                                            .child(0)
                                            .is_some_and(|n| n.kind() == "attribute_list")))
                    };
                let blank = blank || separate;
                let members = matches!(kind, "declaration_list" | "extension_body")
                    && previous.ends_with("_declaration")
                    && k.ends_with("_declaration");
                if blank || members && before.matches('\n').count() > 1 {
                    t.gap = Gap::Blank
                } else if members
                    || unbraced
                    || (previous == ":"
                        && after_label
                        && !(k == "block" && hugs_case(self.opts) && !t.comment()))
                    || (kind == "switch_body" && k == "switch_section")
                    || (kind == "accessor_list" && expanded && k == "accessor_declaration")
                {
                    t.gap = t.gap.max(Gap::Line)
                }
            }
            previous = k;
            previous_tall = tall;
        }
        // Tree-sitter hides the optional semicolon after a braced declaration.
        if kind.ends_with("_declaration")
            && n.end_byte() <= self.range.end
            && let Some(last) = self.tokens.last()
            && last.end < n.end_byte()
            && self.src[last.end..n.end_byte()].trim() == ";"
        {
            self.tokens.push(Token {
                text: ";",
                kind: ";",
                parent: kind,
                depth,
                gap: Gap::Tight,
                end: n.end_byte(),
                wrap: None,
                trailing: None,
            });
        }
        if let Some(id) = group {
            self.groups[id].end = self.tokens.len();
        }
        Ok(())
    }

    /// Whether the comment is behind other code and the last thing on its line.
    fn ends_line(&self, comment: Node) -> bool {
        let before = self.src[..comment.start_byte()].trim_end_matches([' ', '\t']);
        let after = self.src[comment.end_byte()..].trim_start_matches([' ', '\t', '\r']);
        !before.ends_with('\n') && (after.is_empty() || after.starts_with('\n'))
    }

    fn label_depth(&self, depth: usize) -> usize {
        match self.opts.label_indent {
            LabelIndent::FlushLeft => self.base,
            LabelIndent::OneLess => depth.saturating_sub(1).max(self.base),
            LabelIndent::Same => depth,
        }
    }

    /// Parentheses already indent `(a && b)`. Those of a Razor expression are outside the range.
    fn aligned(&self, n: Node) -> bool {
        n.parent().is_some_and(|parent| {
            parent.start_byte() >= self.range.start
                && matches!(
                    parent.kind(),
                    "parenthesized_expression"
                        | "if_statement"
                        | "while_statement"
                        | "do_statement"
                        | "switch_statement"
                        | "lock_statement"
                        | "using_statement"
                        | "catch_filter_clause"
                )
        })
    }

    fn render(&mut self, inline: bool, used: usize) -> String {
        let mut out = String::with_capacity(self.src.len());
        let opts = self.opts;
        let width = |s: &str| {
            s.chars()
                .map(|c| if c == '\t' { opts.tab_width } else { 1 })
                .sum::<usize>()
        };
        let indent_width = width(&opts.indent);
        // Prefix widths make each nested group's fit check constant time.
        let mut widths = Vec::with_capacity(self.tokens.len() + 1);
        let mut lines = Vec::with_capacity(self.tokens.len() + 1);
        lines.push(0usize);
        widths.push(0);
        // A break after a comment stays, so the whole group has to break with it.
        // After a block comment it still counts as the space that it was before.
        let mut commented = vec![false; self.groups.len()];
        let mut spaces = Vec::with_capacity(self.tokens.len());
        let mut comment = "";
        for t in &self.tokens {
            let mut space = t.gap == Gap::Space;
            if !comment.is_empty()
                && t.gap >= Gap::Line
                && let Some(id) = t.wrap
                // The line break before a brace says nothing about its contents.
                && (comment.starts_with("/*") || self.groups[id].brace != Some(spaces.len()))
            {
                commented[id] = true;
                space |= comment.starts_with("/*");
            }
            comment = if t.comment() { t.text } else { "" };
            // Not in a list on one line.
            let text = if t.trailing.is_some() {
                0
            } else {
                width(t.text)
            };
            space &= t.trailing.is_none();
            spaces.push(usize::from(space));
            lines.push(lines.last().unwrap() + usize::from(t.gap >= Gap::Line));
            widths.push(widths.last().unwrap() + text + usize::from(space));
        }
        let mut ends = vec![0usize; self.tokens.len() + 1];
        let mut extra = 0usize;
        let mut column = 0usize;
        let mut line_start = 0usize;
        for (i, t) in self.tokens.iter().enumerate() {
            extra -= ends[i];
            if t.trailing.is_some() && (inline || !self.breaks(t)) {
                continue;
            }
            let mut gap = t.gap;
            let mut opening_brace = false;
            if inline
                && i > 0
                && gap >= Gap::Line
                && !self.tokens[i - 1].text.starts_with("//")
                && !t.directive()
                && !self.tokens[i - 1].directive()
            {
                gap = Gap::Space;
            }
            if !inline && let Some(id) = t.wrap {
                let prefix = self.groups[id].prefix;
                let broken = |id: usize| self.groups[id].split == Some(true);
                let condition = self.groups[id].condition;
                // A condition on several lines never shares its last one with the results.
                let forced = commented[id]
                    || prefix.is_some_and(broken)
                    || condition.is_some_and(|(start, _)| line_start > start || gap >= Gap::Line);
                let steps = usize::from(!self.groups[id].aligned)
                    + usize::from(
                        condition.is_some_and(|(_, operators)| operators.is_some_and(broken)),
                    );
                let comma = |i: usize| self.tokens.get(i).is_some_and(|t| self.breaks(t));
                let (comma, after) = (comma(self.groups[id].end), comma(self.groups[id].end + 1));
                let g = &mut self.groups[id];
                // `column` is still the end of the previous line if this brace starts a new one.
                let column = if gap >= Gap::Line && g.brace == Some(i) {
                    (t.depth + extra) * indent_width
                } else {
                    column
                };
                if g.split.is_none() {
                    // The line break before a brace says nothing about its contents.
                    let inside = i + usize::from(g.brace == Some(i));
                    let mut end = g.end + usize::from(g.list);
                    if g.dots == 1
                        && let Some(call) = g.call
                        && call > i
                        && self.tokens.get(call + 1).is_some_and(|t| t.text != ")")
                    {
                        end = call + 1;
                    }
                    if self
                        .tokens
                        .get(end)
                        .is_some_and(|t| matches!(t.text, ";" | ","))
                    {
                        end += 1
                    }
                    let comma = usize::from(if g.list { after } else { comma });
                    let split = g.end > i
                        && (forced
                            || column + (widths[end] - widths[i]) + comma > opts.width
                            || g.list && lines[inside] != lines[end]);
                    let hug = split
                        && !(forced && g.body.is_some())
                        && g.hug.is_some_and(|at| {
                            let t = &self.tokens[at];
                            let own_line = t.gap >= Gap::Line || t.wrap.is_some();
                            let end = at + usize::from(!own_line);
                            lines[i] == lines[at]
                                && column + (widths[end] - widths[i]) <= opts.width
                        });
                    g.split = Some(split && !hug);
                    if split && !hug {
                        ends[g.end] += steps;
                        extra += steps;
                    }
                    if let Some(body) = g.body {
                        self.groups[body].split = Some(hug);
                    }
                } else if g.lambda && g.split == Some(true) {
                    ends[g.end] += 1;
                    extra += 1;
                }
                let g = &self.groups[id];
                let below = |body: usize| self.groups[body].split == Some(true);
                if i == g.end && g.body.is_some_and(below) {
                    gap = gap.max(Gap::Line)
                }
                if g.split == Some(true) {
                    opening_brace = g.brace == Some(i);
                    gap = gap.max(Gap::Line)
                }
            }
            if out.is_empty() || gap >= Gap::Line {
                if !out.is_empty() {
                    out.push('\n')
                }
                if gap == Gap::Blank {
                    out.push('\n')
                }
                let depth = if t.parent == "flush_left" {
                    self.base
                } else {
                    t.depth + extra - usize::from(opening_brace)
                };
                for _ in 0..depth {
                    out.push_str(&opts.indent)
                }
                column = depth * indent_width + if i == 0 { used } else { 0 };
                line_start = i;
            } else if gap == Gap::Space {
                out.push(' ');
                column += 1
            }
            if t.kind == "documentation_comment" {
                for (j, line) in t.text.lines().enumerate() {
                    if j > 0 {
                        out.push('\n');
                        for _ in 0..t.depth + extra {
                            out.push_str(&opts.indent)
                        }
                    }
                    out.push_str(line.trim_start());
                }
            } else {
                out.push_str(t.text);
            }
            column += widths[i + 1] - widths[i] - spaces[i];
            column += usize::from(t.trailing.is_some());
        }
        out
    }

    /// Whether this is a comma after the last item of a list that is broken.
    fn breaks(&self, t: &Token) -> bool {
        t.trailing.is_some_and(|list| match list {
            List::Expanded => true,
            List::Group(id) => self.groups[id].split == Some(true),
        })
    }
}

/// Whether the opening brace of `n` goes on its own line.
fn own_line(n: Node, parent: &str, o: &Options) -> bool {
    let braces = &o.brace_new_line;
    match n.kind() {
        "declaration_list" | "enum_member_declaration_list" | "extension_body" => braces.types,
        "accessor_list" => braces.properties,
        "switch_body" => braces.control_blocks,
        "anonymous_object_creation_expression" => braces.anonymous_types,
        "block" => match parent {
            "method_declaration"
            | "constructor_declaration"
            | "destructor_declaration"
            | "operator_declaration"
            | "conversion_operator_declaration"
            | "local_function_statement" => braces.methods,
            "accessor_declaration" => braces.accessors,
            "lambda_expression" => braces.lambdas,
            "anonymous_method_expression" => braces.anonymous_methods,
            "switch_section" => {
                !hugs_case(o) || n.prev_sibling().is_none_or(|before| before.kind() != ":")
            }
            // A block of its own never joins the statement before it.
            "block" | "global_statement" | "labeled_statement" => true,
            _ => braces.control_blocks,
        },
        _ => braces.initializers,
    }
}

/// `case 1: {` needs the closing brace below `case`.
fn hugs_case(o: &Options) -> bool {
    !o.brace_new_line.control_blocks && !o.indent_case_block
}

fn case_indent(section: Node, o: &Options) -> bool {
    let first = section
        .children(&mut section.walk())
        .skip_while(|n| n.kind() != ":")
        .find(|n| !matches!(n.kind(), ":" | "comment"));
    if first.is_some_and(|n| n.kind() == "block") {
        o.indent_case_block
    } else {
        o.indent_case_contents
    }
}

fn gap(a: &Token, b: &Token, between: &str, o: &Options) -> Gap {
    use Gap::*;
    let (x, y) = (a.text, b.text);
    let line = if between.matches('\n').count() > 1 {
        Blank
    } else {
        Line
    };
    if a.kind == "#" {
        return Tight;
    }
    if a.directive() || b.directive() || x.starts_with("//") {
        return line;
    }
    if x == "{" && matches!(a.parent, "expanded" | "hugged") {
        return Line;
    }
    if b.kind == "documentation_comment" {
        return line;
    }
    if b.comment() {
        return if between.contains('\n') { line } else { Space };
    }
    if a.kind == "ignored" && y != "," {
        return line;
    }
    if a.comment() && between.contains('\n') {
        return line;
    }
    if matches!(y, "else" | "catch" | "finally") || (y == "while" && b.parent == "do_statement") {
        let newline = match y {
            "catch" => o.newline_before_catch,
            "finally" => o.newline_before_finally,
            _ => o.newline_before_else,
        };
        return if newline || x != "}" { Line } else { Space };
    }
    if y == "{" && matches!(b.parent, "expanded" | "hugged") {
        return if b.parent == "expanded" { Line } else { Space };
    }
    if y == "}" && b.parent == "expanded" {
        return Line;
    }
    if x == "}" && a.parent == "expanded" && !matches!(y, ";" | "," | ")" | "]" | "." | "=") {
        return line;
    }
    if x == ";" && !matches!(a.parent, "for_statement" | "accessor_declaration") {
        return line;
    }
    if x == ","
        && matches!(
            a.parent,
            "switch_expression" | "enum_member_declaration_list"
        )
    {
        return Line;
    }
    if x == "]" && matches!(a.parent, "declaration_attribute" | "global_attribute") {
        return Line;
    }
    // Unbound types such as IDictionary<,>.
    if a.generic() && matches!(x, "<" | ",") && matches!(y, "," | ">") {
        return Tight;
    }
    let spaced = match (x, y) {
        (_, ";") => {
            b.parent == "for_statement"
                && if x == "(" {
                    o.space_in_control_flow
                } else {
                    o.space_before_for_semicolon
                }
        }
        (";", _) if a.parent == "for_statement" && !o.space_after_for_semicolon => false,
        (_, ".") => x != "?" && o.space_before_dot,
        (".", _) => a.parent != "member_binding_expression" && o.space_after_dot,
        ("[" | ",", ",") | (",", "]") if b.parent == "array_rank_specifier" => {
            o.space_in_empty_brackets
        }
        (_, ":") if b.parent == "base_list" => o.space_before_base_colon,
        (":", _) if a.parent == "base_list" => o.space_after_base_colon,
        ("[" | ",", ",") if b.parent == "implicit_array_creation_expression" => false,
        (_, ",") => o.space_before_comma,
        (_, "::" | "->") | ("::" | "->", _) => false,
        _ => return other_gap(a, b, o),
    };
    if spaced { Space } else { Tight }
}

fn other_gap(a: &Token, b: &Token, o: &Options) -> Gap {
    use Gap::*;
    let (x, y) = (a.text, b.text);
    if y == ":"
        && !matches!(
            b.parent,
            "conditional_expression"
                | "constructor_initializer"
                | "type_parameter_constraints_clause"
        )
    {
        return Tight;
    }
    if x == "," {
        return if o.space_after_comma && y != "]" {
            Space
        } else {
            Tight
        };
    }
    if x == "(" || y == ")" {
        let parent = if x == "(" { a.parent } else { b.parent };
        let empty = (x, y) == ("(", ")");
        let space = match parent {
            "argument_list" | "attribute_argument_list" | "positional_pattern_clause" if empty => {
                o.space_in_empty_call
            }
            "parameter_list" | "lambda_expression" if empty => o.space_in_empty_declaration,
            _ if empty => false,
            "argument_list"
            | "attribute_argument_list"
            | "typeof_expression"
            | "sizeof_expression"
            | "default_expression" => o.space_inside_call || o.space_in_other_parens,
            "parameter_list" | "lambda_expression" => {
                o.space_inside_declaration || o.space_in_other_parens
            }
            "parenthesized_expression" | "parenthesized_pattern" => o.space_in_expressions,
            "cast_expression" => o.space_in_casts,
            _ if (if x == "(" { a } else { b }).control() => o.space_in_control_flow,
            _ => o.space_in_other_parens,
        };
        return if space { Space } else { Tight };
    }
    if x == "[" || y == "]" {
        let parent = if x == "[" { a.parent } else { b.parent };
        let space = if (x, y) == ("[", "]") {
            o.space_in_empty_brackets
        } else {
            o.space_inside_brackets && parent != "attribute_list"
        };
        return if space { Space } else { Tight };
    }
    if y == "["
        && x != "{"
        && matches!(
            b.parent,
            "array_rank_specifier"
                | "bracketed_argument_list"
                | "element_binding_expression"
                | "bracketed_parameter_list"
                | "implicit_array_creation_expression"
                | "implicit_stackalloc_expression"
        )
    {
        return if o.space_before_brackets {
            Space
        } else {
            Tight
        };
    }
    if y == "("
        && ((matches!(
            b.parent,
            "argument_list"
                | "attribute_argument_list"
                | "typeof_expression"
                | "sizeof_expression"
                | "default_expression"
                | "positional_pattern_clause"
        ) && o.space_before_call)
            || (b.parent == "parameter_list" && o.space_before_declaration))
    {
        return Space;
    }
    if y == "(" && (b.control() || a.kind == "when") {
        return if o.space_after_keywords { Space } else { Tight };
    }
    if y == "("
        && matches!(
            b.parent,
            "argument_list"
                | "parameter_list"
                | "attribute_argument_list"
                | "typeof_expression"
                | "sizeof_expression"
                | "default_expression"
                | "checked_expression"
                | "unsafe_expression"
                | "constructor_constraint"
                | "extension_declaration"
                | "union_case_list"
                | "positional_pattern_clause"
        )
    {
        return Tight;
    }
    if matches!(y, "<" | ">") && b.generic() || x == "<" && a.generic() {
        return Tight;
    }
    if matches!(
        b.parent,
        "postfix_unary_expression"
            | "nullable_type"
            | "pointer_type"
            | "conditional_access_expression"
    ) && matches!(y, "!" | "++" | "--" | "?" | "*")
    {
        return Tight;
    }
    if x == ")" && a.parent == "cast_expression" {
        return if o.space_after_cast { Space } else { Tight };
    }
    if x == "~" && a.parent == "destructor_declaration" {
        return Tight;
    }
    if a.parent == "prefix_unary_expression"
        && matches!(x, "+" | "-" | "!" | "~" | "^" | "++" | "--" | "&" | "*")
    {
        return if matches!((x, y), ("-", "-") | ("+", "+") | ("&", "&")) {
            Space
        } else {
            Tight
        };
    }
    if (x == ".." && a.parent == "range_expression")
        || (y == ".." && b.parent == "range_expression")
    {
        return Tight;
    }
    // `x as int? ?? y`, `x! == y` and `x as List<int> == y` need their space.
    if matches!(x, "?" | "!" | ">") && y.starts_with(['?', '=', '>']) {
        return Space;
    }
    if !o.space_around_binary && (a.binary() || b.binary() && b.parent != "relational_pattern") {
        return if matches!(
            (x, y),
            ("-", "-" | "--") | ("+", "+" | "++") | ("&", "&") | ("/", "*")
        ) {
            Space
        } else {
            Tight
        };
    }
    Space
}

#[cfg(test)]
mod tests {
    use super::*;
    fn stable(src: &str, opts: &Options) -> String {
        let out = format(src, opts).unwrap();
        assert_eq!(format(&out, opts).unwrap(), out);
        out
    }

    #[test]
    fn contextual_async_and_implicit_lambda_modifiers() {
        let o = Options::default();
        let out = stable("void F(bool async){if(!async)F(async:true);}", &o);
        assert!(out.contains("if (!async)"));
        assert!(out.contains("F(async: true);"));
        assert_eq!(
            stable("var f=static (x,out y,z)=>x;", &o),
            "var f = static (x, out y, z) => x;"
        );
        assert!(format("F(async:);", &o).is_err());
    }

    #[test]
    fn original_literal_and_checksum_bytes_survive_parsing() {
        let o = Options::default();
        let pragma =
            r#"#pragma checksum "D:\k\a.cshtml" "{ff1816ec-aa5e-4d10-87f7-6f4963833460}" "abcd""#;
        assert_eq!(
            stable(&format!("{pragma}\nvar c='\0';"), &o),
            format!("{pragma}\nvar c = '\0';")
        );
        assert!(format("var c='\0';class Root;\n}", &o).is_err());
        assert!(format(&format!("{pragma}\nF(new[] {{1}};"), &o).is_err());
    }

    #[test]
    fn template_alternatives_share_a_body() {
        let o = Options::default();
        let src = "#if (hostIdentifier == \"vs\")\nclass A\n#elseif (Graph)\nclass B\n#else\nclass C\n#endif\n{\n}";
        assert_eq!(stable(src, &o), src);
        for branch in ["class A", "class B", "class C"] {
            assert!(format(&src.replace(branch, "class }"), &o).is_err());
        }
        let literal = "var text = \"\"\"\n#elseif (Graph)\n\"\"\";";
        assert_eq!(stable(literal, &o), literal);
        assert!(format(&src.replace("(Graph)", "()"), &o).is_err());
    }

    #[test]
    fn declarations() {
        let src = "using System;namespace A;[Test]class C<T>:Base<T>{public List<T?> X{get;set;}=new();void M(){if(x<1)y();else if(z){F();}}}";
        assert_eq!(
            stable(src, &Options::default()),
            "using System;\n\nnamespace A;\n\n[Test]\nclass C<T> : Base<T>\n{\n    public List<T?> X { get; set; } = new();\n\n    void M()\n    {\n        if (x < 1)\n            y();\n        else if (z)\n        {\n            F();\n        }\n    }\n}"
        );
    }

    #[test]
    fn razor() {
        let o = Options::default();
        assert_eq!(
            block("int x=1;return x;", &o, 2, false).unwrap(),
            "        int x = 1;\n        return x;"
        );
        assert_eq!(
            block("public int X{get;set;}", &o, 1, true).unwrap(),
            "    public int X { get; set; }"
        );
        assert_eq!(
            expression("items?.Get<T>(x, y)??fallback", &o).unwrap(),
            "items?.Get<T>(x, y) ?? fallback"
        );
        assert!(format("class C{", &o).is_err());
    }

    #[test]
    fn wraps_at_syntax_boundaries() {
        let o = Options {
            width: 49,
            ..Options::default()
        };
        let result = stable(
            "public class Demo { public void Process(int firstParameter, string secondParameter, bool thirdParameter){Console.WriteLine(firstParameter, secondParameter, thirdParameter);}}",
            &o,
        );
        assert!(result.contains("Process(\n        int firstParameter,\n        string secondParameter,\n        bool thirdParameter\n    )"));
        assert!(result.contains("Console.WriteLine(\n            firstParameter,"));
        assert!(result.lines().all(|l| l.len() <= o.width));
        assert_eq!(
            stable(
                "var r=data.Where(x=>x.Active).Select(x=>x.Value).ToList();",
                &o
            ),
            "var r = data\n    .Where(x => x.Active)\n    .Select(x => x.Value)\n    .ToList();"
        );
    }

    #[test]
    fn csharp_14_and_15() {
        let o = Options {
            width: 70,
            ..Options::default()
        };
        for (src, expected) in [
            (
                "static class E{extension<T>(List<T> source)where T:notnull{public bool Empty=>source.Count==0;}}",
                "static class E\n{\n    extension<T>(List<T> source) where T : notnull\n    {\n        public bool Empty => source.Count == 0;\n    }\n}",
            ),
            (
                "public union Pet(Cat,Dog);\npublic union Result<T>(T,Exception);",
                "public union Pet(Cat, Dog);\n\npublic union Result<T>(T, Exception);",
            ),
            (
                "class P{public string Name{get;set=>field=value;}}",
                "class P\n{\n    public string Name { get; set => field = value; }\n}",
            ),
            (
                "class P{public string Name{get;set=>field=value??throw new ArgumentNullException();}}",
                "class P\n{\n    public string Name\n    {\n        get;\n        set => field = value ?? throw new ArgumentNullException();\n    }\n}",
            ),
            (
                "class P{public string Name{[A]get;private set;}}",
                "class P\n{\n    public string Name\n    {\n        [A]\n        get;\n        private set;\n    }\n}",
            ),
            (
                "class P\n{\n    string A\n    {\n        get; // reads\n        set; // writes\n    }\n}",
                "class P\n{\n    string A\n    {\n        get; // reads\n        set; // writes\n    }\n}",
            ),
            (
                "class P{public string Name{get;/* why */private set=>field=Read(value,Mode.Trim);}}",
                "class P\n{\n    public string Name\n    {\n        get; /* why */\n        private set => field = Read(value, Mode.Trim);\n    }\n}",
            ),
            (
                "static class E{extension([NotNull]string s){public int A{get;}public int B{get;}public int C()=>1;public int D()=>unsafe(F());}}",
                "static class E\n{\n    extension([NotNull] string s)\n    {\n        public int A { get; }\n        public int B { get; }\n\n        public int C() => 1;\n\n        public int D() => unsafe(F());\n    }\n}",
            ),
        ] {
            assert_eq!(stable(src, &o), expected);
        }
    }

    #[test]
    fn chains_and_single_lambdas() {
        let o = Options {
            width: 40,
            ..Options::default()
        };
        for (src, expected) in [
            (
                "return _db.Things.Where(x=>x.Active).Select(x=>x.Id).ToList();",
                "return _db.Things\n    .Where(x => x.Active)\n    .Select(x => x.Id)\n    .ToList();",
            ),
            (
                "users?.Active?.Where(u=>u.IsAdmin)?.Select(u=>u.Id);",
                "users?.Active\n    ?.Where(u => u.IsAdmin)\n    ?.Select(u => u.Id);",
            ),
            (
                "request.Properties.Add(firstArgument, secondArgument);",
                "request.Properties.Add(\n    firstArgument,\n    secondArgument\n);",
            ),
            (
                "services.Configure(o=>{o.Enabled=true;});",
                "services.Configure(o =>\n{\n    o.Enabled = true;\n});",
            ),
            (
                "items.Select(x=>new Item{Id=x.Id,Name=x.Name});",
                "items.Select(x => new Item\n{\n    Id = x.Id,\n    Name = x.Name,\n});",
            ),
            (
                "items.Select(x=>new(){Id=x.Id,Name=x.LongName});",
                "items.Select(x => new()\n{\n    Id = x.Id,\n    Name = x.LongName,\n});",
            ),
            (
                "services.Configure(configure:o=>{F();});",
                "services.Configure(configure: o =>\n{\n    F();\n});",
            ),
            (
                "someLongName.Select(order=>new Item{});",
                "someLongName.Select(\n    order => new Item { }\n);",
            ),
            (
                "Run([A(new[]{1})]veryLongParameterName=>{F();});",
                "Run(\n    [A(new[] { 1 })] veryLongParameterName =>\n    {\n        F();\n    }\n);",
            ),
            (
                "Run((int a,/* c */int b,/* d */int c)=>{F(a,b,c);});",
                "Run(\n    (\n        int a,\n        /* c */ int b,\n        /* d */ int c\n    ) =>\n    {\n        F(a, b, c);\n    }\n);",
            ),
            (
                "Run((int a, // first\nint b)=>{F(a,b);});",
                "Run(\n    (\n        int a, // first\n        int b\n    ) =>\n    {\n        F(a, b);\n    }\n);",
            ),
            (
                "return first.Property.Second.Property.Third;",
                "return first\n    .Property\n    .Second\n    .Property\n    .Third;",
            ),
            (
                "source.Property.LongProperty.Child.Call().Next();",
                "source.Property.LongProperty.Child\n    .Call()\n    .Next();",
            ),
            (
                "source.Property.LongProperty.Child.Another.Call();",
                "source\n    .Property\n    .LongProperty\n    .Child\n    .Another\n    .Call();",
            ),
            (
                "this.Service.Handlers.LongNotifications?.OnChanged?.Invoke(sender, eventArguments);",
                "this\n    .Service\n    .Handlers\n    .LongNotifications\n    ?.OnChanged\n    ?.Invoke(sender, eventArguments);",
            ),
            (
                "source.Property.LongProperty.Child.Another.Call(x=>{F();});",
                "source\n    .Property\n    .LongProperty\n    .Child\n    .Another\n    .Call(x =>\n    {\n        F();\n    });",
            ),
            (
                "Configure(async (firstName, secondName) =>{F();});",
                "Configure(\n    async (firstName, secondName) =>\n    {\n        F();\n    }\n);",
            ),
            (
                "app.Map(\"/\",x=>{Run(x);});",
                "app.Map(\"/\", x =>\n{\n    Run(x);\n});",
            ),
            // An expression gets its own line, and so does the closing parenthesis.
            (
                "items.Where(item=>item.IsActive&&item.IsVisible);",
                "items.Where(item =>\n    item.IsActive && item.IsVisible\n);",
            ),
            (
                "Throws(name,()=>service.Run(one,two,three));",
                "Throws(name, () =>\n    service.Run(one, two, three)\n);",
            ),
            (
                "items.Select(x=>x.Kind switch{A=>1,_=>2});",
                "items.Select(x =>\n    x.Kind switch\n    {\n        A => 1,\n        _ => 2,\n    }\n);",
            ),
            (
                "items.Select(x=>new Item(x.Id,x.LongName));",
                "items.Select(x => new Item(\n    x.Id,\n    x.LongName\n));",
            ),
            // Several functions, a comment or a long start put every argument on its own line.
            (
                "Join(items,x=>x.Id,y=>y.Id,(x,y)=>x.Name);",
                "Join(\n    items,\n    x => x.Id,\n    y => y.Id,\n    (x, y) => x.Name\n);",
            ),
            (
                "Run(first, // why\nx=>x.LongName.Length);",
                "Run(\n    first, // why\n    x => x.LongName.Length\n);",
            ),
            (
                "Run(firstArgument,secondArgument,item=>item.Id);",
                "Run(\n    firstArgument,\n    secondArgument,\n    item => item.Id\n);",
            ),
        ] {
            assert_eq!(stable(src, &o), expected);
        }
        let o = Options {
            brace_new_line: crate::Braces::all(false),
            ..o
        };
        // The brace counts when it stays on the line: 40 columns fit, 41 do not.
        assert!(
            stable("services.Configure(parameterNames=>{F();});", &o)
                .starts_with("services.Configure(parameterNames => {\n")
        );
        assert!(
            stable("services.Configure(parameterNamesX2=>{F();});", &o)
                .starts_with("services.Configure(parameterNamesX2 => {\n")
        );
        assert!(
            stable("services.Configure(parameterNamesX23=>{F();});", &o)
                .starts_with("services.Configure(\n")
        );
    }

    #[test]
    fn conditional_expressions() {
        for (input, expected) in [
            // Fits: stays on one line, also in a chain.
            ("x = a ? b : c ? d : e;", "x = a ? b : c ? d : e;"),
            (
                "x = isEnabled ? CreateFirst() : CreateSecond();",
                "x = isEnabled\n    ? CreateFirst()\n    : CreateSecond();",
            ),
            // Every step breaks together.
            (
                "x = isLoading ? \"Loading\" : hasError ? \"Error\" : \"Idle\";",
                "x = isLoading\n    ? \"Loading\"\n    : hasError\n        ? \"Error\"\n        : \"Idle\";",
            ),
            (
                "x = isEnabled ? isNew ? first : second : theOtherThing;",
                "x = isEnabled\n    ? isNew\n        ? first\n        : second\n    : theOtherThing;",
            ),
            // A long condition does not share its last line with the results.
            (
                "x = firstCondition || secondCondition || third ? a : b;",
                "x = firstCondition\n    || secondCondition\n    || third\n        ? a\n        : b;",
            ),
            ("x = a // why\n? b : c;", "x = a // why\n    ? b\n    : c;"),
        ] {
            let opts = Options {
                width: 40,
                ..Options::default()
            };
            assert_eq!(stable(input, &opts), expected);
        }
    }

    #[test]
    fn operators_align_inside_parentheses() {
        let opts = Options {
            width: 40,
            ..Options::default()
        };
        for (input, expected) in [
            (
                "if (firstCondition && secondCondition && third) { }",
                "if (\n    firstCondition\n    && secondCondition\n    && third\n)\n{\n}",
            ),
            (
                "x = !(firstCondition || secondCondition || third);",
                "x = !(\n    firstCondition\n    || secondCondition\n    || third\n);",
            ),
            // One argument among others needs the extra level.
            (
                "Call(firstCondition && secondCondition && third);",
                "Call(\n    firstCondition\n        && secondCondition\n        && third\n);",
            ),
        ] {
            assert_eq!(stable(input, &opts), expected);
        }
    }

    #[test]
    fn blank_lines_between_members_stay() {
        assert_eq!(
            stable(
                "class C\n{\n    int A { get; set; }\n    int B { get; set; }\n\n\n    [X] int D { get; set; }\n}",
                &Options::default()
            ),
            "class C\n{\n    int A { get; set; }\n    int B { get; set; }\n\n    [X]\n    int D { get; set; }\n}"
        );
    }

    #[test]
    fn patterns_in_switch_arms_stay_on_one_line() {
        assert_eq!(
            stable(
                "x = o switch { { A: > 1, B: true } => 1, { C: 2 } when y => 2, _ => 0 };",
                &Options {
                    width: 30,
                    ..Options::default()
                }
            ),
            "x = o switch\n{\n    { A: > 1, B: true } => 1,\n    { C: 2 } when y => 2,\n    _ => 0,\n};"
        );
    }

    #[test]
    fn block_comments_before_a_break_are_stable() {
        for width in 20..90 {
            let opts = Options {
                width,
                ..Options::default()
            };
            for code in [
                "x = first /* note */ || second ? One() : Two();",
                "x = isOpen ? \"Open\" : first /* note */ ? One() : Two();",
                "x = new Person /* note */ { Name = first, Age = second };",
            ] {
                stable(code, &opts);
            }
        }
    }

    #[test]
    fn initializer_braces_follow_allman() {
        let o = Options {
            width: 35,
            ..Options::default()
        };
        assert_eq!(
            stable("var p=new Person{Name=firstName,Age=currentAge};", &o),
            "var p = new Person\n{\n    Name = firstName,\n    Age = currentAge,\n};"
        );
    }

    #[test]
    fn unbound_generics_and_wrapped_this() {
        let o = Options {
            width: 30,
            ..Options::default()
        };
        assert_eq!(
            stable(
                "F(typeof(IDictionary< , >),typeof(Func<,,>));",
                &Options::default()
            ),
            "F(typeof(IDictionary<,>), typeof(Func<,,>));"
        );
        for name in ["this", "base"] {
            assert_eq!(
                stable(&format!("var x=someCondition?{name}:someOther;"), &o),
                format!("var x = someCondition\n    ? {name}\n    : someOther;")
            );
        }
    }

    #[test]
    fn long_operator_chains() {
        let chain = |n| format!("var x = {};", vec!["1"; n].join(" + "));
        let o = Options {
            width: 100_000,
            ..Options::default()
        };
        let dense = chain(5_000).replace(" + ", "+");
        assert_eq!(stable(&dense, &o), chain(5_000));
        let ignored = format!("int y=1;\n// indentforge-ignore\n{dense}");
        assert_eq!(stable(&ignored, &o), ignored.replace("y=1", "y = 1"));
        assert!(format(&chain(20_000), &o).is_err());
    }

    #[test]
    fn labels_and_case_blocks() {
        let src = "switch (x) { case 1: F(); break; case 2: { G(); break; } } again: goto again;";
        assert_eq!(
            stable(&format!("void M() {{ {src} }}"), &Options::default()),
            "void M()\n{\n    switch (x)\n    {\n        case 1:\n            F();\n            break;\n        \
             case 2:\n            {\n                G();\n                break;\n            }\n    }\n\
             again:\n    goto again;\n}"
        );
        let o = Options {
            brace_new_line: crate::Braces {
                methods: true,
                ..crate::Braces::all(false)
            },
            indent_switch_labels: false,
            indent_case_block: false,
            label_indent: LabelIndent::Same,
            ..Options::default()
        };
        assert_eq!(
            stable(&format!("void M() {{ {src} }}"), &o),
            "void M()\n{\n    switch (x) {\n    case 1:\n        F();\n        break;\n    case 2: {\n        \
             G();\n        break;\n    }\n    }\n    again:\n    goto again;\n}"
        );
    }

    #[test]
    fn operators_at_the_line_end() {
        let o = Options {
            width: 30,
            operator_at_line_end: true,
            ..Options::default()
        };
        assert_eq!(
            stable(
                "var ok = firstCondition && second // why\n && third + 1 > 2;",
                &o
            ),
            "var ok = firstCondition &&\n    second // why\n    &&\n    third + 1 > 2;"
        );
        assert_eq!(
            stable("var ok = firstCondition /* why */ && second && third;", &o),
            "var ok = firstCondition /* why */ &&\n    second &&\n    third;"
        );
        assert_eq!(
            stable("return a &&\n#if X\nb;\n#else\nc;\n#endif", &o),
            "return a &&\n#if X\nb;\n#else\nc;\n#endif"
        );
    }

    #[test]
    fn comments_stay_behind_their_item() {
        let o = Options::default();
        for src in [
            "var a = new X\n{\n    A = 7200, // 2 hours\n    // own\n    B = 1, /* b */\n    C = 3, // c\n};",
            "switch (x)\n{\n    case 1: // one\n        break;\n    default: /* rest */\n        break;\n}",
            "F( // why\n    1, // first\n    2\n);",
            "var a = new X\n{ // none\n};",
            "F(1, /* name */ 2);",
            "enum E\n{\n    A, // a\n    B, // b\n}",
            "var y = z switch\n{\n    1 => 2, // one\n    _ => 3, // else\n};",
        ] {
            assert_eq!(stable(src, &o), src);
        }
    }

    #[test]
    fn trailing_commas() {
        let narrow = Options {
            width: 30,
            ..Options::default()
        };
        for (src, expected) in [
            (
                "var a = new[] { 1 // c\n, };",
                "var a = new[]\n{\n    1 // c\n    ,\n};",
            ),
            // Broken lists get one, before a comment.
            (
                "enum E { A, B /* b */ }",
                "enum E\n{\n    A,\n    B, /* b */\n}",
            ),
            (
                "var a = new X { First = 1, Second = 2 // two\n};",
                "var a = new X\n{\n    First = 1,\n    Second = 2, // two\n};",
            ),
            (
                "int[] a = [first, second, third];",
                "int[] a = [\n    first,\n    second,\n    third,\n];",
            ),
            (
                "var b = a with { X = first, Y = second };",
                "var b = a with\n{\n    X = first,\n    Y = second,\n};",
            ),
            (
                "var b = new { firstName, lastName };",
                "var b = new\n{\n    firstName,\n    lastName,\n};",
            ),
            // On one line there is none.
            (
                "var b = new[] { 1, /* c */ };",
                "var b = new[] { 1 /* c */ };",
            ),
            ("int[] b = [1, 2,];", "int[] b = [1, 2];"),
            ("int[] b = [];", "int[] b = [];"),
            ("enum E { }", "enum E\n{\n}"),
            ("enum E { /* none */ }", "enum E\n{\n    /* none */\n}"),
            // The comma counts: the call fits without it.
            (
                "var a = new X { Abc = Call(first, last123) };",
                "var a = new X\n{\n    Abc = Call(\n        first,\n        last123\n    ),\n};",
            ),
            (
                "var a = new Map { { firstKey, new[] { 1, 2 } } };",
                "var a = new Map\n{\n    {\n        firstKey,\n        new[] { 1, 2 }\n    },\n};",
            ),
            // Never where C# does not allow or nobody writes it.
            (
                "Call(firstArgument, second1234);",
                "Call(\n    firstArgument,\n    second1234\n);",
            ),
            (
                "enum E\n{\n    A,\n#if X\n    B\n#endif\n}",
                "enum E\n{\n    A,\n    #if X\n    B\n    #endif\n}",
            ),
            (
                "var a = new X\n{\n    A = 1,\n    // indentforge-ignore-start\n    B  = 2\n    // indentforge-ignore-end\n};",
                "var a = new X\n{\n    A = 1,\n    // indentforge-ignore-start\n    B  = 2\n    // indentforge-ignore-end\n};",
            ),
        ] {
            assert_eq!(stable(src, &narrow), expected);
        }
        let off = Options {
            trailing_commas: false,
            ..Options::default()
        };
        for src in ["var b = new[] { 1, 2, };", "enum E\n{\n    A,\n    B\n}"] {
            assert_eq!(stable(src, &off), src);
        }
        // An empty list with a comma is an error, so the check may not accept one.
        let mut parser = Parser::new();
        parser
            .set_language(&tree_sitter_c_sharp::LANGUAGE.into())
            .unwrap();
        let mut same = |a: &str, b: &str| {
            let (x, y) = (
                parser.parse(a, None).unwrap(),
                parser.parse(b, None).unwrap(),
            );
            unchanged(x.root_node(), y.root_node(), a, b, true)
        };
        assert!(same("enum E { A }", "enum E { A, }"));
        assert!(!same("enum E { }", "enum E { , }"));
        assert!(!same(
            "var a = new M { { 1, 2 } };",
            "var a = new M { { 1, 2, } };"
        ));
        assert!(!same("enum E { A, B }", "enum E { A, }"));
    }

    #[test]
    fn modifiers() {
        let o = Options::default();
        for (src, expected) in [
            ("static public int A;", "public static int A;"),
            (
                "async protected override Task M() { }",
                "protected override async Task M()\n{\n}",
            ),
            (
                "required public string A { get; set; }",
                "public required string A { get; set; }",
            ),
            ("sealed partial class A;", "sealed partial class A;"),
            (
                "static /* why */ public int A;",
                "static /* why */ public int A;",
            ),
            ("public const int A = 1;", "public const int A = 1;"),
            (
                "readonly public ref partial struct A;",
                "public readonly ref partial struct A;",
            ),
        ] {
            assert_eq!(block(src, &o, 0, true).unwrap(), expected,);
        }
        let ignored = "// indentforge-ignore\nstatic public int A;";
        assert_eq!(stable(ignored, &o), ignored);
        let order = |words: &str| Options {
            modifier_order: words.into(),
            ..Options::default()
        };
        assert_eq!(
            stable("public static int A;", &order("static,public")),
            "static public int A;"
        );
        // These have to stay last in every order.
        let src = "public static partial class A;\npublic new const int B = 1;";
        assert_eq!(stable(src, &order("partial,const,public,static,new")), src);
        // `file` is not in the list.
        let src = "static file class A;";
        assert_eq!(stable(src, &order("public,static")), src);
    }

    #[test]
    fn blank_lines_around_members() {
        let src = "class C\n{\n    int a;\n    int b;\n    /// <summary>B</summary>\n    int B { get; }\n    [X] int D { get; }\n    int E { get { return 1; } }\n    int F { get; }\n    int G { get; }\n}\n\nenum E\n{\n    A,\n    /// <summary>B</summary>\n    B,\n    [X]\n    C,\n}";
        let expected = "class C\n{\n    int a;\n    int b;\n\n    /// <summary>B</summary>\n    int B { get; }\n\n    [X]\n    int D { get; }\n\n    int E\n    {\n        get\n        {\n            return 1;\n        }\n    }\n\n    int F { get; }\n    int G { get; }\n}\n\nenum E\n{\n    A,\n\n    /// <summary>B</summary>\n    B,\n    [X]\n    C,\n}";
        assert_eq!(stable(src, &Options::default()), expected);
        for (src, expected) in [
            (
                "class C { int a; /// b\nint b; }",
                "class C\n{\n    int a;\n\n    /// b\n    int b;\n}",
            ),
            (
                "enum E { A, /// b\nB }",
                "enum E\n{\n    A,\n\n    /// b\n    B,\n}",
            ),
        ] {
            assert_eq!(stable(src, &Options::default()), expected);
        }
        let off = Options {
            separate_members: false,
            ..Options::default()
        };
        assert!(stable(src, &off).contains("int b;\n    /// <summary>"));
    }

    #[test]
    fn breaks_with_a_line_comment() {
        assert_eq!(
            stable(
                "var size = 1 // version\n+ token.Length;",
                &Options::default()
            ),
            "var size = 1 // version\n    + token.Length;"
        );
    }

    #[test]
    fn respects_options() {
        let o = Options {
            indent: "\t".into(),
            brace_new_line: crate::Braces::all(false),
            newline_before_else: false,
            space_around_binary: false,
            space_after_comma: false,
            space_after_keywords: false,
            space_in_control_flow: true,
            space_in_other_parens: true,
            ..Options::default()
        };
        assert_eq!(
            stable("if (x > 0) { F(x, y); } else { y = x + 1; }", &o),
            "if( x>0 ) {\n\tF( x,y );\n} else {\n\ty=x+1;\n}"
        );
    }

    #[test]
    fn literals_comments_and_directives() {
        let result = stable(
            "#if DEBUG\nclass C{\n/// <summary>\n/// Hello\n/// </summary>\nvoid M(){var s=$\"{x+1}  {{}}\"; // token\nvar t=@\"one\ntwo\";var u=\"\"\"\n   hello\n   \"\"\";}}\n#else\nint x=0;\n#endif\n",
            &Options::default(),
        );
        assert!(result.contains("    /// Hello\n    /// </summary>"));
        assert!(result.contains("$\"{x+1}  {{}}\"; // token\n"));
        assert!(result.contains("@\"one\ntwo\";"));
        assert!(result.contains("\"\"\"\n   hello\n   \"\"\";"));
        assert!(result.ends_with("#else\nint x=0;\n#endif"));
    }

    #[test]
    fn operators_generics_and_control_flow() {
        let o = Options::default();
        assert_eq!(
            stable(
                "var x=new Dictionary<string,List<int?>>();var f=(x,y)=>x<y?-x:y++;var s=data[..^1];",
                &o
            ),
            "var x = new Dictionary<string, List<int?>>();\nvar f = (x, y) => x < y ? -x : y++;\nvar s = data[..^1];"
        );
        assert_eq!(
            stable("var o=new JsonObject{[\"a\"]=1,[key]=x[0]};", &o),
            "var o = new JsonObject { [\"a\"] = 1, [key] = x[0] };"
        );
        assert_eq!(
            stable("for(int i=0;i<5;i++){if(!ok)continue;F(i);}", &o),
            "for (int i = 0; i < 5; i++)\n{\n    if (!ok)\n        continue;\n    F(i);\n}"
        );
        assert_eq!(
            expression("x switch{0=>false,_=>true}", &o).unwrap(),
            "x switch { 0 => false, _ => true }"
        );
    }
}
