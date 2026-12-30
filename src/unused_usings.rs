//! Removes unused `using` lines with `dotnet format`. Only the compiler knows which lines a project
//! needs, so this is the one step that loads the project instead of reading single files.
use anyhow::{Context, Result, bail, ensure};
use rayon::prelude::*;
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

/// IDE0005 is hidden by default, and `dotnet format` skips hidden rules.
/// A project's own `.editorconfig` still wins over this global one.
const RULE: &str = "is_global = true\ndotnet_diagnostic.IDE0005.severity = warning\n";

/// `request` is the command line option with its project. Without it, each file's setting decides.
pub fn remove(
    files: &[PathBuf],
    request: Option<Option<PathBuf>>,
    configs: &indentforge::ConfigCache,
    verbose: bool,
) -> Result<()> {
    let wanted = |path: &Path, source: &str| {
        // Formatting reports the errors. None is a generated file.
        matches!(
            indentforge::settings(path, source, None, configs),
            Ok(Some(settings)) if request.is_some() || settings.remove_unused_usings
        )
    };
    let candidates: Vec<_> = files
        .par_iter()
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("cs"))
                && wanted(path, "")
        })
        .collect();
    let mut sources = Vec::new();
    for path in candidates {
        let bytes = fs::read(path).with_context(|| path.display().to_string())?;
        let Ok(source) = indentforge::decode(&bytes) else {
            continue;
        };
        if !wanted(path, &source) {
            continue;
        }
        if let Some(reason) = unclear(&source) {
            if verbose {
                eprintln!("Kept the using lines of {} ({reason})", path.display());
            }
            continue;
        }
        sources.push(indentforge::absolute(path)?);
    }
    if sources.is_empty() {
        return Ok(());
    }
    let workspace = match request.flatten() {
        Some(path) => indentforge::absolute(&path)?,
        None => find(shared(&sources)?)?,
    };
    // dotnet only accepts paths relative to its working directory.
    let mut all = sources.clone();
    all.push(workspace.clone());
    let root = shared(&all)?;
    let mut include = String::new();
    for path in &sources {
        let path = path.strip_prefix(root)?.to_str();
        include += path.context("a path is not valid Unicode")?;
        include.push('\n');
    }

    let dir = tempfile::tempdir()?;
    let rule = dir.path().join("unused-usings.globalconfig");
    let targets = dir.path().join("unused-usings.targets");
    fs::write(&rule, RULE)?;
    let rule = rule.to_string_lossy().replace('&', "&amp;");
    fs::write(
        &targets,
        format!(
            "<Project><ItemGroup><EditorConfigFiles Include=\"{rule}\" /></ItemGroup></Project>"
        ),
    )?;
    let mut child = Command::new("dotnet")
        .args(["format", "style"])
        .arg(&workspace)
        .args(["--diagnostics", "IDE0005", "--severity", "info"])
        .args(["--include", "-"])
        .env("CustomBeforeMicrosoftCommonTargets", &targets)
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(io::stderr())
        .spawn()
        .context("cannot start dotnet, removing unused usings needs the .NET SDK")?;
    let sent = child.stdin.take().unwrap().write_all(include.as_bytes());
    let status = child.wait()?;
    ensure!(
        status.success(),
        "dotnet format failed for {}",
        workspace.display()
    );
    Ok(sent?)
}

/// Lines that one build cannot prove unused: another configuration or another file may need them.
fn unclear(source: &str) -> Option<&'static str> {
    let condition = |line: &str| {
        let line = line.trim_start_matches('\u{feff}').trim_start();
        line.strip_prefix('#')
            .is_some_and(|rest| rest.trim_start().starts_with("if"))
    };
    let words = || source.trim_start_matches('\u{feff}').split_whitespace();
    if source.lines().any(condition) {
        Some("#if")
    } else if words()
        .zip(words().skip(1))
        .any(|pair| pair == ("global", "using"))
    {
        Some("global using")
    } else {
        None
    }
}

/// The deepest directory that contains every path.
fn shared(paths: &[PathBuf]) -> Result<&Path> {
    paths[0]
        .ancestors()
        .skip(1)
        .find(|dir| paths.iter().all(|path| path.starts_with(dir)))
        .context("the files and the project need a common directory")
}

/// The nearest solution or project in a directory or above it.
fn find(start: &Path) -> Result<PathBuf> {
    for dir in start.ancestors() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        let found: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
        for kinds in [&["sln", "slnx"][..], &["csproj"]] {
            let mut matches = found.iter().filter(|path| {
                path.extension()
                    .is_some_and(|ext| kinds.iter().any(|k| ext == *k))
            });
            match (matches.next(), matches.next()) {
                (Some(path), None) => return Ok(path.clone()),
                (Some(_), Some(_)) => bail!(
                    "several solutions or projects in {}, choose one with --remove-unused-usings=PATH",
                    dir.display()
                ),
                _ => (),
            }
        }
    }
    bail!(
        "no solution or project in {} or above, choose one with --remove-unused-usings=PATH",
        start.display()
    )
}
