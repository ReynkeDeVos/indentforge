use crate::{Braces, LabelIndent, Language, Options};
use anyhow::{Result, anyhow, bail};
use ec4rs::{ConfigParser, Properties, PropertiesSource, Section};
use std::{
    collections::HashMap,
    io::Cursor,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

#[derive(Hash, serde::Serialize)]
pub struct Settings {
    pub options: Options,
    pub eol: &'static str,
    pub bom: bool,
    pub final_newline: bool,
    /// Set with `generated_code = true`. The file stays as it is.
    pub generated_code: bool,
    /// `format` runs `dotnet format` on C# files first.
    pub remove_unused_usings: bool,
}

impl Settings {
    pub(crate) fn load(
        path: &Path,
        lang: Language,
        source: &str,
        width: Option<usize>,
        configs: &ConfigCache,
    ) -> Result<Self> {
        let mut props = configs.properties(&crate::absolute(path)?)?;
        for (key, value) in props.iter_mut() {
            let clean = clean(key, value.into_str());
            if clean.len() < value.into_str().len() {
                *value = clean.to_owned().into();
            }
            if value.into_str().bytes().any(|b| b.is_ascii_uppercase()) {
                *value = value.to_lowercase();
            }
        }
        props.use_fallbacks();
        let get = |key: &str| props.get_raw_for_key(key).filter_unset().into_option();
        let flag = |key: &str, default: bool| match get(key) {
            Some("true") => true,
            Some("false") => false,
            _ => default,
        };
        let size = |name: &str, default: usize| -> Result<usize> {
            match get(name) {
                None | Some("tab") => Ok(default),
                Some(value) => value
                    .parse::<usize>()
                    .ok()
                    .filter(|n| (1..=16).contains(n))
                    .ok_or_else(|| anyhow!("expected {name} between 1 and 16")),
            }
        };
        let default_size = if matches!(lang, Language::Razor | Language::CSharp) {
            4
        } else {
            2
        };
        let tabs = lang != Language::Yaml && get("indent_style") == Some("tab");
        let size = if tabs {
            size("tab_width", default_size)?
        } else {
            size("indent_size", default_size)?
        };
        let width = match (width, get("max_line_length")) {
            (Some(w), _) => w,
            (None, Some("off")) => 1_000_000,
            (None, Some(v)) => v.parse()?,
            _ => 100,
        };
        if !(10..=1_000_000).contains(&width) {
            bail!("width must be between 10 and 1000000")
        }
        let parens = |kind| {
            let mut kinds = get("csharp_space_between_parentheses")
                .unwrap_or("")
                .split(',');
            kinds.any(|k| k.trim() == kind || k.trim() == "all")
        };
        let options = Options {
            width,
            indent: if tabs { "\t".into() } else { " ".repeat(size) },
            tab_width: size,
            brace_new_line: braces(get("csharp_new_line_before_open_brace")),
            space_after_comma: flag("csharp_space_after_comma", true),
            space_after_keywords: flag(
                "csharp_space_after_keywords_in_control_flow_statements",
                true,
            ),
            space_around_binary: get("csharp_space_around_binary_operators") != Some("none"),
            space_in_expressions: parens("expressions"),
            space_in_control_flow: parens("control_flow_statements"),
            space_in_casts: parens("type_casts"),
            space_in_other_parens: parens("all"),
            newline_before_else: flag("csharp_new_line_before_else", true),
            newline_before_catch: flag("csharp_new_line_before_catch", true),
            newline_before_finally: flag("csharp_new_line_before_finally", true),
            space_before_comma: flag("csharp_space_before_comma", false),
            space_after_cast: flag("csharp_space_after_cast", false),
            space_before_call: flag(
                "csharp_space_between_method_call_name_and_opening_parenthesis",
                false,
            ),
            space_before_declaration: flag(
                "csharp_space_between_method_declaration_name_and_open_parenthesis",
                false,
            ),
            space_inside_call: flag(
                "csharp_space_between_method_call_parameter_list_parentheses",
                false,
            ),
            space_inside_declaration: flag(
                "csharp_space_between_method_declaration_parameter_list_parentheses",
                false,
            ),
            space_inside_brackets: flag("csharp_space_between_square_brackets", false),
            space_in_empty_call: flag(
                "csharp_space_between_method_call_empty_parameter_list_parentheses",
                false,
            ),
            space_in_empty_declaration: flag(
                "csharp_space_between_method_declaration_empty_parameter_list_parentheses",
                false,
            ),
            space_before_brackets: flag("csharp_space_before_open_square_brackets", false),
            space_in_empty_brackets: flag("csharp_space_between_empty_square_brackets", false),
            space_before_dot: flag("csharp_space_before_dot", false),
            space_after_dot: flag("csharp_space_after_dot", false),
            space_before_base_colon: flag("csharp_space_before_colon_in_inheritance_clause", true),
            space_after_base_colon: flag("csharp_space_after_colon_in_inheritance_clause", true),
            space_before_for_semicolon: flag(
                "csharp_space_before_semicolon_in_for_statement",
                false,
            ),
            space_after_for_semicolon: flag("csharp_space_after_semicolon_in_for_statement", true),
            indent_switch_labels: flag("csharp_indent_switch_labels", true),
            indent_case_contents: flag("csharp_indent_case_contents", true),
            indent_case_block: flag("csharp_indent_case_contents_when_block", true),
            label_indent: match get("csharp_indent_labels") {
                Some("flush_left") => LabelIndent::FlushLeft,
                Some("no_change") => LabelIndent::Same,
                _ => LabelIndent::OneLess,
            },
            operator_at_line_end: get("dotnet_style_operator_placement_when_wrapping")
                == Some("end_of_line"),
            single_quotes: get("quote_type") == Some("single"),
            wrap_attributes: flag("indentforge_wrap_attributes", true),
            sort_named_imports_exports: flag("indentforge_sort_named_imports_exports", false),
            sort_imports: flag("indentforge_sort_imports", false),
            sort_usings: flag("indentforge_sort_usings", true),
            system_usings_first: flag("dotnet_sort_system_directives_first", true),
            separate_usings: flag("dotnet_separate_import_directive_groups", false),
            trailing_commas: flag("indentforge_trailing_commas", true),
            separate_members: flag("indentforge_separate_members", true),
            modifier_order: if flag("indentforge_sort_modifiers", true) {
                let order = get("csharp_preferred_modifier_order").unwrap_or(crate::MODIFIERS);
                order.replace(char::is_whitespace, "")
            } else {
                String::new()
            },
        };
        let eol = match get("end_of_line") {
            Some("crlf") => "\r\n",
            Some("cr") => "\r",
            Some("lf") => "\n",
            _ if lang != Language::Web && source.contains("\r\n") => "\r\n",
            _ => "\n",
        };
        let bom = match get("charset") {
            Some("utf-8-bom") => true,
            Some("utf-8") => false,
            _ => source.starts_with('\u{feff}'),
        };
        Ok(Self {
            options,
            eol,
            bom,
            final_newline: flag("insert_final_newline", true),
            generated_code: flag("generated_code", false),
            remove_unused_usings: flag("indentforge_remove_unused_usings", false),
        })
    }
}

/// Drops a comment and the severity of the older `value:severity` form, as .NET does.
fn clean<'a>(key: &str, value: &'a str) -> &'a str {
    let comment = value
        .match_indices(['#', ';'])
        .find(|&(i, _)| value[..i].ends_with([' ', '\t']));
    let value = comment.map_or(value, |(i, _)| value[..i].trim_end());
    match value.rsplit_once(':') {
        Some((setting, severity))
            if (key.starts_with("csharp_") || key.starts_with("dotnet_"))
                && [
                    "none",
                    "silent",
                    "refactoring",
                    "suggestion",
                    "warning",
                    "error",
                ]
                .iter()
                .any(|s| severity.trim().eq_ignore_ascii_case(s)) =>
        {
            setting.trim_end()
        }
        _ => value,
    }
}

/// `all`, `none` or a list. As in .NET, local functions follow `methods`, indexers and events
/// follow `properties`, and their own names have no effect.
fn braces(value: Option<&str>) -> Braces {
    let mut braces = Braces::all(false);
    let mut known = false;
    for kind in value.unwrap_or("all").split(',') {
        let on = match kind.trim() {
            "none" => return Braces::all(false),
            "local_functions" | "indexers" | "events" => {
                known = true;
                continue;
            }
            "all" => return Braces::all(true),
            "types" => &mut braces.types,
            "methods" => &mut braces.methods,
            "properties" => &mut braces.properties,
            "accessors" => &mut braces.accessors,
            "control_blocks" => &mut braces.control_blocks,
            "anonymous_methods" => &mut braces.anonymous_methods,
            "lambdas" => &mut braces.lambdas,
            "anonymous_types" => &mut braces.anonymous_types,
            "object_collection_array_initializers" => &mut braces.initializers,
            _ => continue,
        };
        *on = true;
        known = true;
    }
    if known { braces } else { Braces::all(true) }
}

struct Parsed {
    dir: PathBuf,
    sections: Vec<Section>,
}

/// The .editorconfig files for one directory, outermost first.
type Chain = Vec<Arc<Parsed>>;

/// The .editorconfig files read so far. Use a new one to see later changes.
#[derive(Default)]
pub struct ConfigCache(Mutex<HashMap<PathBuf, Chain>>);

impl ConfigCache {
    // Like ec4rs::properties_of, which reads and parses every file again on each call.
    fn properties(&self, path: &Path) -> Result<Properties> {
        let mut props = Properties::new();
        for file in path.parent().map_or_else(Vec::new, |dir| self.chain(dir)) {
            let relative = path.strip_prefix(&file.dir).unwrap_or(path);
            for section in &file.sections {
                section.apply_to(&mut props, relative)?;
            }
        }
        Ok(props)
    }

    fn chain(&self, dir: &Path) -> Chain {
        if let Some(known) = self.0.lock().unwrap().get(dir) {
            return known.clone();
        }
        // ec4rs also skips files it cannot open.
        let own = std::fs::read(dir.join(".editorconfig"))
            .ok()
            .and_then(|bytes| ConfigParser::new(Cursor::new(valid_lines(&bytes))).ok());
        let mut files = match dir.parent() {
            Some(parent) if !own.as_ref().is_some_and(|f| f.is_root) => self.chain(parent),
            _ => Vec::new(),
        };
        if let Some(file) = own {
            files.push(Arc::new(Parsed {
                dir: dir.to_owned(),
                sections: file.flatten().collect(),
            }));
        }
        let mut known = self.0.lock().unwrap();
        known.insert(dir.to_owned(), files.clone());
        files
    }
}

/// ec4rs gives up on the whole file at an invalid line, such as `key =`. Other tools skip the line.
fn valid_lines(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .trim_start_matches('\u{feff}')
        .lines()
        .filter(|line| ConfigParser::new(line.as_bytes()).is_ok())
        .flat_map(|line| [line, "\n"])
        .collect()
}
