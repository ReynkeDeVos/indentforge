mod code_markup;
mod config;
mod csharp;
mod embedded;
mod imports;
mod inline_ignore;
mod razor;
mod template;
mod usings;
mod web;
mod xml;
mod yaml;

use anyhow::{Result, bail};
pub use config::{ConfigCache, Settings};
use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Component, Path, PathBuf},
};

/// The kinds of code whose opening brace gets its own line.
#[derive(Clone, Copy, Debug, Hash, serde::Serialize)]
pub struct Braces {
    pub types: bool,
    pub methods: bool,
    pub properties: bool,
    pub accessors: bool,
    pub control_blocks: bool,
    pub anonymous_methods: bool,
    pub lambdas: bool,
    pub anonymous_types: bool,
    pub initializers: bool,
}

impl Braces {
    pub fn all(on: bool) -> Self {
        Self {
            types: on,
            methods: on,
            properties: on,
            accessors: on,
            control_blocks: on,
            anonymous_methods: on,
            lambdas: on,
            anonymous_types: on,
            initializers: on,
        }
    }
}

/// How far `goto` labels are indented compared with the statements around them.
#[derive(Clone, Copy, Debug, Hash, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LabelIndent {
    FlushLeft,
    OneLess,
    Same,
}

#[derive(Clone, Debug, Hash, serde::Serialize)]
pub struct Options {
    pub width: usize,
    pub indent: String,
    pub tab_width: usize,
    pub brace_new_line: Braces,
    pub space_after_comma: bool,
    pub space_after_keywords: bool,
    pub space_around_binary: bool,
    pub space_in_expressions: bool,
    pub space_in_control_flow: bool,
    pub space_in_casts: bool,
    pub space_in_other_parens: bool,
    pub newline_before_else: bool,
    pub space_before_comma: bool,
    pub space_after_cast: bool,
    pub space_before_call: bool,
    pub space_before_declaration: bool,
    pub space_inside_call: bool,
    pub space_inside_declaration: bool,
    pub space_inside_brackets: bool,
    pub newline_before_catch: bool,
    pub newline_before_finally: bool,
    pub space_in_empty_call: bool,
    pub space_in_empty_declaration: bool,
    pub space_before_brackets: bool,
    pub space_in_empty_brackets: bool,
    pub space_before_dot: bool,
    pub space_after_dot: bool,
    pub space_before_base_colon: bool,
    pub space_after_base_colon: bool,
    pub space_before_for_semicolon: bool,
    pub space_after_for_semicolon: bool,
    pub indent_switch_labels: bool,
    pub indent_case_contents: bool,
    pub indent_case_block: bool,
    pub label_indent: LabelIndent,
    pub operator_at_line_end: bool,
    pub single_quotes: bool,
    pub wrap_attributes: bool,
    pub sort_named_imports_exports: bool,
    /// Sort JavaScript and TypeScript imports like Oxfmt.
    pub sort_imports: bool,
    pub sort_usings: bool,
    pub system_usings_first: bool,
    pub separate_usings: bool,
    pub trailing_commas: bool,
    pub separate_members: bool,
    /// With commas in between. Empty keeps the written order.
    pub modifier_order: String,
}

/// The default of `csharp_preferred_modifier_order` in .NET.
pub(crate) const MODIFIERS: &str = "public,private,protected,internal,file,static,extern,new,virtual,abstract,sealed,override,readonly,unsafe,required,volatile,async";

impl Options {
    /// Changes nothing but whitespace. None if these options already do that.
    pub(crate) fn whitespace_only(&self) -> Option<Self> {
        let more = self.sort_usings
            || self.sort_imports
            || self.sort_named_imports_exports
            || self.trailing_commas
            || !self.modifier_order.is_empty();
        more.then(|| Self {
            sort_usings: false,
            sort_imports: false,
            sort_named_imports_exports: false,
            trailing_commas: false,
            modifier_order: String::new(),
            ..self.clone()
        })
    }

    fn indent_width(&self) -> usize {
        if self.indent == "\t" {
            self.tab_width
        } else {
            self.indent.len()
        }
    }
}

impl Default for Options {
    fn default() -> Self {
        Self {
            width: 100,
            indent: "    ".into(),
            tab_width: 4,
            brace_new_line: Braces::all(true),
            space_after_comma: true,
            space_after_keywords: true,
            space_around_binary: true,
            space_in_expressions: false,
            space_in_control_flow: false,
            space_in_casts: false,
            space_in_other_parens: false,
            newline_before_else: true,
            space_before_comma: false,
            space_after_cast: false,
            space_before_call: false,
            space_before_declaration: false,
            space_inside_call: false,
            space_inside_declaration: false,
            space_inside_brackets: false,
            newline_before_catch: true,
            newline_before_finally: true,
            space_in_empty_call: false,
            space_in_empty_declaration: false,
            space_before_brackets: false,
            space_in_empty_brackets: false,
            space_before_dot: false,
            space_after_dot: false,
            space_before_base_colon: true,
            space_after_base_colon: true,
            space_before_for_semicolon: false,
            space_after_for_semicolon: true,
            indent_switch_labels: true,
            indent_case_contents: true,
            indent_case_block: true,
            label_indent: LabelIndent::OneLess,
            operator_at_line_end: false,
            single_quotes: false,
            wrap_attributes: true,
            sort_named_imports_exports: false,
            sort_imports: false,
            sort_usings: true,
            system_usings_first: true,
            separate_usings: false,
            trailing_commas: true,
            separate_members: true,
            modifier_order: MODIFIERS.into(),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Language {
    CSharp,
    Razor,
    Xml,
    Yaml,
    Web,
}
fn language(ext: &str) -> Option<Language> {
    Some(match ext {
        "yaml" | "yml" => Language::Yaml,
        "cs" | "csx" => Language::CSharp,
        "razor" | "cshtml" => Language::Razor,
        "csproj" | "slnx" | "proj" | "props" | "targets" | "xml" | "resx" | "config"
        | "ruleset" | "dcproj" | "nuspec" | "runsettings" | "pubxml" => Language::Xml,
        "js" | "mjs" | "cjs" | "ts" | "mts" | "cts" | "slnf" | "webmanifest" | "css" | "scss"
        | "html" | "htm" | "json" | "jsonc" => Language::Web,
        _ => return None,
    })
}
fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}
pub fn supported(path: &Path) -> bool {
    language(&extension(path)).is_some()
}

// Disk formatting preserves the original UTF-16 byte order. Editor buffers use UTF-8.
pub fn decode(bytes: &[u8]) -> Result<std::borrow::Cow<'_, str>> {
    if !matches!(bytes, [0xff, 0xfe, ..] | [0xfe, 0xff, ..]) {
        return Ok(std::str::from_utf8(bytes)?.into());
    }
    if !bytes.len().is_multiple_of(2) {
        bail!("truncated UTF-16 code unit");
    }
    let decode = if bytes[0] == 0xff {
        u16::from_le_bytes
    } else {
        u16::from_be_bytes
    };
    let units = bytes[2..].as_chunks::<2>().0.iter().copied().map(decode);
    Ok(char::decode_utf16(units)
        .collect::<Result<String, _>>()?
        .into())
}

/// Like `std::path::absolute`, but also resolves `..` on Unix. Otherwise `a/../b` counts as inside `a`.
pub fn absolute(path: &Path) -> std::io::Result<PathBuf> {
    let mut out = PathBuf::new();
    for part in std::path::absolute(path)?.components() {
        if part == Component::ParentDir {
            out.pop();
        } else {
            out.push(part);
        }
    }
    Ok(out)
}

pub fn print_config(path: &Path, width: Option<usize>) -> Result<String> {
    let Some(lang) = language(&extension(path)) else {
        bail!("unsupported filename: {}", path.display())
    };
    let bytes = match std::fs::read(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e.into()),
    };
    Ok(serde_json::to_string_pretty(&Settings::load(
        path,
        lang,
        &decode(&bytes)?,
        width,
        &ConfigCache::default(),
    )?)?)
}

/// Identifies everything that decides how a file is formatted: this version, the filename, the
/// resolved settings and the bytes on disk. None if files elsewhere decide too.
pub fn fingerprint(path: &Path, bytes: &[u8], source: &str, cfg: &Settings) -> Option<u64> {
    // Conditional templates depend on a template.json in a parent directory.
    if language(&extension(path)) != Some(Language::CSharp) && source.contains("#if (") {
        return None;
    }
    let mut hash = DefaultHasher::new();
    (env!("CARGO_PKG_VERSION"), path.file_name(), cfg, bytes).hash(&mut hash);
    Some(hash.finish())
}

fn same_text(a: &str, b: &str) -> bool {
    a.split_ascii_whitespace()
        .flat_map(str::bytes)
        .eq(b.split_ascii_whitespace().flat_map(str::bytes))
}

/// Files with a supported suffix that contain another data format.
pub fn preserved_reason(path: &Path, source: &str) -> Option<&'static str> {
    let source = source.trim_start_matches('\u{feff}').trim();
    let name = path.file_name()?.to_str()?;
    if name.ends_with(".Encoded.html") && source.contains("HtmlEncode[[") && source.contains("]]") {
        return Some("encoded HTML test snapshot");
    }
    if path.extension()?.eq_ignore_ascii_case("cs") && generated(source) {
        return Some("generated code");
    }
    if path.extension()?.eq_ignore_ascii_case("config") {
        if source.is_empty() {
            return Some("empty configuration");
        }
        if source.lines().filter(|l| !l.trim().is_empty()).all(|line| {
            let mut fields = line.split_whitespace();
            fields
                .next()
                .and_then(|s| s.strip_prefix('-'))
                .is_some_and(|s| s.starts_with(|c: char| c.is_ascii_alphabetic()))
                && fields.next().is_some()
        }) {
            return Some("command arguments in a non-XML configuration");
        }
    }
    None
}

/// Whether the comments at the start of a C# file mark it as generated, as .NET defines it.
fn generated(source: &str) -> bool {
    let mut rest = source;
    loop {
        let comment = if rest.starts_with("//") {
            rest.lines().next().unwrap_or(rest)
        } else if let Some(text) = rest.strip_prefix("/*") {
            &rest[..text.find("*/").map_or(rest.len(), |end| end + 4)]
        } else {
            return false;
        };
        let text = comment.to_ascii_lowercase();
        if text.contains("<auto-generated") || text.contains("<autogenerated") {
            return true;
        }
        rest = rest[comment.len()..].trim_start();
    }
}

pub fn format(path: &Path, source: &str, width: Option<usize>) -> Result<String> {
    match settings(path, source, width, &ConfigCache::default())? {
        Some(cfg) => format_with(path, source, &cfg),
        None => Ok(source.to_owned()),
    }
}

/// The settings for a file. None if its contents are preserved.
pub fn settings(
    path: &Path,
    source: &str,
    width: Option<usize>,
    configs: &ConfigCache,
) -> Result<Option<Settings>> {
    let ext = extension(path);
    let Some(lang) = language(&ext) else {
        bail!("unsupported file extension .{ext}")
    };
    if source.contains('\0')
        && !(lang == Language::CSharp && !source.replace("'\0'", "").contains('\0'))
    {
        bail!("expected UTF-8 text without NUL bytes")
    }
    if preserved_reason(path, source).is_some() {
        return Ok(None);
    }
    let cfg = Settings::load(path, lang, source, width, configs)?;
    Ok((!cfg.generated_code).then_some(cfg))
}

/// Formats with settings from `settings`, which also rejects or preserves files.
pub fn format_with(path: &Path, source: &str, cfg: &Settings) -> Result<String> {
    let ext = extension(path);
    let Some(lang) = language(&ext) else {
        bail!("unsupported file extension .{ext}")
    };
    let opts = &cfg.options;
    let mut text = source.strip_prefix('\u{feff}').unwrap_or(source);
    // Some editors have added a second byte order mark, which the C# grammar refuses.
    if lang == Language::CSharp {
        text = text.trim_start_matches('\u{feff}');
    }
    let normalized;
    let text = if text.contains('\r') {
        normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        &normalized
    } else {
        text
    };
    let render = || -> Result<Result<String, String>> {
        Ok(match lang {
            Language::Web
                if matches!(ext.as_str(), "json" | "jsonc")
                    && template::applies(path, text, false)? =>
            {
                Ok(template::format(text, opts, false)?)
            }
            Language::CSharp => csharp::format(text, opts),
            Language::Razor => match razor::format(text, opts) {
                Err(error) if !template::applies(path, text, true)? => {
                    razor::format_rare(text, opts).map_err(|_| error)
                }
                result => result,
            }
            .map(|page| razor::sort_usings(page, opts)),
            Language::Yaml => yaml::format(text, opts),
            Language::Xml => xml::format(text, opts),
            Language::Web => {
                let syntax = match ext.as_str() {
                    "slnf" | "webmanifest" => "json",
                    "json" => "jsonc",
                    _ => &ext,
                };
                web::document(text, opts, syntax)
            }
        })
    };
    // A crash in a parser is an error in this file. The other files still get formatted.
    let rendered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(render))
        .unwrap_or_else(|_| Ok(Err("the parser crashed on this file".into())))?;
    let mut result = match rendered {
        Ok(text) => text,
        Err(_) if lang == Language::Razor && template::applies(path, text, true)? => {
            template::format(text, opts, true)?
        }
        Err(e) => bail!("{e}"),
    };
    let preserve_ending = if lang == Language::Yaml {
        yaml::verify(text, &result)?
    } else {
        false
    };
    if !preserve_ending {
        result.truncate(result.trim_end_matches('\n').len());
        if cfg.final_newline && !result.is_empty() {
            result.push('\n');
        }
    }
    if cfg.eol != "\n" {
        result = result.replace('\n', cfg.eol);
    }
    if cfg.bom {
        result.insert(0, '\u{feff}');
    }
    Ok(result)
}
