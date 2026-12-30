use anyhow::{Context, Result, bail, ensure};
use clap::{CommandFactory, Parser, Subcommand};
use ignore::{WalkBuilder, gitignore::Gitignore};
use rayon::prelude::*;
use similar::TextDiff;
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Mutex,
};

mod unused_usings;

// musl's own allocator serializes threads and makes formatting a project 15 times slower.
#[cfg(target_env = "musl")]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[derive(Parser)]
#[command(
    version,
    arg_required_else_help = true,
    subcommand_negates_reqs = true,
    about = "Format .NET, Razor and web files. A single input prints to stdout by default."
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
    /// Files or directories. Directories require --write, --check or --diff.
    #[arg(
        required_unless_present = "stdin_filepath",
        conflicts_with = "stdin_filepath"
    )]
    paths: Vec<PathBuf>,
    /// Read stdin using PATH to select language and EditorConfig.
    #[arg(
        long,
        value_name = "PATH",
        visible_alias = "stdin-filename",
        conflicts_with = "write"
    )]
    stdin_filepath: Option<PathBuf>,
    /// Replace changed files atomically.
    #[arg(short, long, group = "mode")]
    write: bool,
    /// List unformatted paths. Exit 1 for changes, 2 for errors.
    #[arg(short, long, group = "mode")]
    check: bool,
    /// Print a unified diff, using the same exit status as --check.
    #[arg(short, long, group = "mode")]
    diff: bool,
    /// Override the preferred line width (default 100).
    #[arg(long, global = true, visible_alias = "print-width")]
    width: Option<usize>,
    /// Limit parallel workers.
    #[arg(short = 'j', long, global = true)]
    jobs: Option<std::num::NonZeroUsize>,
    /// Keep the list of clean files in FILE instead of your user cache directory.
    #[arg(long, global = true, value_name = "FILE")]
    cache: Option<PathBuf>,
    /// Format every file again, even those that were already clean last time.
    #[arg(long, global = true, conflicts_with = "cache")]
    no_cache: bool,
    /// How check reports files, for example as notes in a pull request.
    #[arg(long, global = true, value_enum, default_value = "text")]
    output_format: OutputFormat,
    /// Only report errors in check mode.
    #[arg(short, long, global = true, conflicts_with = "verbose")]
    quiet: bool,
    /// Report file count and elapsed time on stderr.
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
enum OutputFormat {
    /// One path per line.
    Text,
    /// Annotations in GitHub Actions.
    Github,
    /// Issues in Azure Pipelines.
    Azure,
    /// A Code Quality report for GitLab.
    Gitlab,
}

impl OutputFormat {
    /// One finding. GitLab entries still need to be joined into a JSON array.
    fn finding(self, path: &Path, line: usize, message: &str) -> String {
        // CI services expect paths relative to the repository, with forward slashes.
        // The real spelling also matches links and short Windows names.
        let real = path.canonicalize().unwrap_or_else(|_| path.into());
        let root = Path::new(".").canonicalize().unwrap_or_default();
        let path = real.strip_prefix(root).unwrap_or(path);
        let path = &path.to_string_lossy().replace('\\', "/");
        let escape = |text: &str, pairs: &[(char, &str)]| {
            text.chars().fold(String::new(), |mut out, c| {
                match pairs.iter().find(|(from, _)| *from == c) {
                    Some((_, to)) => out.push_str(to),
                    None => out.push(c),
                }
                out
            })
        };
        match self {
            Self::Text => unreachable!(),
            Self::Github => {
                let data = [('%', "%25"), ('\r', "%0D"), ('\n', "%0A")];
                let property = [&data[..], &[(':', "%3A"), (',', "%2C")]].concat();
                format!(
                    "::error file={},line={line},title=Indentforge::{}\n",
                    escape(path, &property),
                    escape(message, &data)
                )
            }
            Self::Azure => {
                let data = [('%', "%AZP25"), ('\r', "%0D"), ('\n', "%0A")];
                let property = [&data[..], &[(';', "%3B"), (']', "%5D")]].concat();
                format!(
                    "##vso[task.logissue type=error;sourcepath={};linenumber={line}]{}\n",
                    escape(path, &property),
                    escape(message, &data)
                )
            }
            Self::Gitlab => serde_json::json!({
                "description": message,
                "check_name": "indentforge",
                "fingerprint": format!("indentforge:{path}"),
                "severity": "minor",
                "location": { "path": path, "lines": { "begin": line } },
            })
            .to_string(),
        }
    }
}

#[derive(Clone, clap::ValueEnum)]
enum Preset {
    /// Four spaces, Allman braces and 100 columns.
    Indentforge,
    /// Google C# guide, two spaces and same-line braces.
    Google,
    /// ASP.NET Core, four spaces and Allman braces.
    Microsoft,
    /// OpenAI .NET SDK C# layout.
    Openai,
    /// Anthropic C# SDK, four spaces and CRLF.
    Anthropic,
    /// AWS Lambda for .NET, 140 columns and CRLF.
    AwsLambda,
    /// Unity Graphics, four spaces and LF.
    UnityGraphics,
    /// JetBrains ReSharper F# plugin, two spaces and LF for C#.
    JetbrainsFsharp,
    /// .NET MAUI, tabs and Allman braces.
    Maui,
}

#[derive(Subcommand)]
enum Command {
    /// Format files in place. Use --check or --diff to preview.
    #[command(visible_aliases=["fmt","write"])]
    Format {
        #[arg(required = true)]
        paths: Vec<PathBuf>,
        #[arg(long, conflicts_with = "diff")]
        check: bool,
        #[arg(long)]
        diff: bool,
        /// Remove unused C# using lines first. Runs dotnet format on the nearest solution or
        /// project, or on PROJECT.
        #[arg(
            long,
            value_name = "PROJECT",
            num_args = 0..=1,
            require_equals = true,
            conflicts_with_all = ["check", "diff"]
        )]
        remove_unused_usings: Option<Option<PathBuf>>,
    },
    /// List unformatted files without changing them.
    Check {
        #[arg(default_value = ".")]
        paths: Vec<PathBuf>,
    },
    /// Show a unified diff without changing files.
    Diff {
        #[arg(default_value = ".")]
        paths: Vec<PathBuf>,
    },
    /// List supported inputs after applying ignore rules.
    ListFiles {
        #[arg(default_value = ".")]
        paths: Vec<PathBuf>,
    },
    /// Print effective formatting options as JSON.
    PrintConfig { path: PathBuf },
    /// Create a starter .editorconfig without overwriting one.
    Init {
        /// Starting layout for C# and Razor.
        #[arg(long, value_enum, default_value = "indentforge")]
        preset: Preset,
    },
    /// Print shell completions.
    Completions { shell: clap_complete::Shell },
    /// Print the installed version.
    Version,
}

fn files(paths: &[PathBuf], verbose: bool) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let mut skipped = false;
    let mut rules = HashMap::new();
    for path in paths {
        let kind = fs::symlink_metadata(path)
            .with_context(|| path.display().to_string())?
            .file_type();
        ensure!(
            kind.is_dir() || kind.is_file(),
            "expected regular file or directory: {}",
            path.display()
        );
        ensure!(
            kind.is_dir() || indentforge::supported(path),
            "unsupported file: {}",
            path.display()
        );
        if ignored(path, kind.is_dir(), verbose, &mut rules)? {
            skipped = true;
            continue;
        }
        if kind.is_file() {
            files.push(path.clone());
            continue;
        }
        let mut walker = WalkBuilder::new(path);
        walker
            .hidden(false)
            .require_git(false)
            .add_custom_ignore_filename(".indentforgeignore");
        walker.filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            if name.starts_with('.') && !matches!(&*name, ".github" | ".gitlab-ci.yml") {
                return false;
            }
            if let Some(parent) = e.path().parent() {
                if e.depth() > 1 && parent.ends_with(".github") {
                    return name == "workflows";
                }
                if e.depth() > 2 && parent.ends_with(".github/workflows") {
                    return name.ends_with(".yaml") || name.ends_with(".yml");
                }
            }
            !e.path().ends_with("wwwroot/lib")
                && !matches!(
                    name.as_ref(),
                    "bin" | "obj" | "node_modules" | "target" | "dist"
                )
        });
        for item in walker.build() {
            let item = item?;
            if !item.file_type().is_some_and(|t| t.is_file())
                || !indentforge::supported(item.path())
            {
                continue;
            }
            let name = item.file_name().to_string_lossy().to_lowercase();
            if [
                ".g.cs",
                ".g.i.cs",
                ".designer.cs",
                ".generated.cs",
                ".g.razor",
                ".g.cshtml",
                ".min.js",
                ".min.css",
            ]
            .iter()
            .any(|s| name.ends_with(s))
            {
                continue;
            }
            files.push(item.into_path());
        }
    }
    files.sort_unstable();
    files.dedup();
    ensure!(skipped || !files.is_empty(), "no supported files found");
    Ok(files)
}

fn replace(path: &Path, original: &[u8], output: &[u8]) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        meta.is_file() && !meta.permissions().readonly(),
        "refusing to overwrite non-file or read-only file"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(meta.nlink() == 1, "refusing to replace a hard link");
    }
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    file.write_all(output)?;
    file.as_file().set_permissions(meta.permissions())?;
    ensure!(fs::read(path)? == original, "file changed while formatting");
    file.persist(path)?;
    Ok(())
}

// The walker only filters descendants, not its starting paths or editor buffers.
// Rules are kept per directory because Git hooks can pass thousands of files.
fn ignored(
    input: &Path,
    is_dir: bool,
    verbose: bool,
    rules: &mut HashMap<PathBuf, Option<Gitignore>>,
) -> Result<bool> {
    let path = indentforge::absolute(input)?;
    for dir in path.ancestors().skip(1) {
        if !rules.contains_key(dir) {
            rules.insert(dir.to_owned(), ignore_file(dir)?);
        }
        let Some(rules) = &rules[dir] else {
            continue;
        };
        let matched = rules.matched_path_or_any_parents(&path, is_dir);
        if !matched.is_none() {
            if verbose && matched.is_ignore() {
                eprintln!("Ignored {} (.indentforgeignore)", input.display());
            }
            return Ok(matched.is_ignore());
        }
    }
    Ok(false)
}

fn ignore_file(dir: &Path) -> Result<Option<Gitignore>> {
    let file = dir.join(".indentforgeignore");
    if !file.try_exists()? {
        return Ok(None);
    }
    match Gitignore::new(&file) {
        (rules, None) => Ok(Some(rules)),
        (_, Some(error)) => Err(error.into()),
    }
}

/// The cache for runs without --cache. None if there is no usable directory, as in some containers.
fn default_cache() -> Option<(Cache, PathBuf)> {
    let var = |name| {
        std::env::var_os(name)
            .map(PathBuf::from)
            .filter(|dir| dir.is_absolute())
    };
    let dir = if cfg!(windows) {
        var("LOCALAPPDATA")?
    } else if cfg!(target_os = "macos") {
        var("HOME")?.join("Library/Caches")
    } else {
        var("XDG_CACHE_HOME").or_else(|| Some(var("HOME")?.join(".cache")))?
    }
    .join("indentforge");
    fs::create_dir_all(&dir).ok()?;
    let path = dir.join("clean-files");
    // Nobody chose this file, so a damaged one starts over instead of failing the run.
    Some((Cache::load(&path).unwrap_or_default(), path))
}

/// Fingerprints of files that needed no changes.
#[derive(Default)]
struct Cache {
    known: HashSet<u64>,
    new: Mutex<HashSet<u64>>,
}

impl Cache {
    const HEADER: &[u8] = b"indentforge cache 1\n";

    fn load(path: &Path) -> Result<Self> {
        // Fail before formatting, not when the cache is saved.
        ensure!(
            std::path::absolute(path)?
                .parent()
                .is_some_and(Path::is_dir),
            "no such directory for the cache: {}",
            path.display()
        );
        let known = match fs::read(path) {
            Ok(data) => {
                // Never overwrite a file that something else wrote.
                let entries = data
                    .strip_prefix(Self::HEADER)
                    .map(<[u8]>::as_chunks)
                    .filter(|(_, rest)| rest.is_empty())
                    .with_context(|| format!("not an Indentforge cache: {}", path.display()))?;
                entries.0.iter().copied().map(u64::from_le_bytes).collect()
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => HashSet::new(),
            Err(e) => return Err(e).with_context(|| path.display().to_string()),
        };
        let new = Mutex::default();
        Ok(Self { known, new })
    }

    fn save(self, path: &Path) -> Result<()> {
        let new = self.new.into_inner().unwrap();
        if new.is_empty() {
            return Ok(());
        }
        // Old versions of files stay in the list. Start over before it grows past 8 MB.
        let mut entries = self.known;
        if entries.len() >= 1_000_000 {
            entries.clear();
        }
        entries.extend(new);
        let mut data = Self::HEADER.to_vec();
        data.extend(entries.iter().flat_map(|entry| entry.to_le_bytes()));
        let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap_or(path))?;
        file.write_all(&data)?;
        file.persist(path)?;
        Ok(())
    }
}

fn process(
    path: &Path,
    args: &Cli,
    cache: Option<&Cache>,
    configs: &indentforge::ConfigCache,
) -> Result<Option<String>> {
    let bytes = if args.stdin_filepath.is_some() {
        io::read_to_string(io::stdin().lock())?.into_bytes()
    } else {
        fs::read(path)?
    };
    let input = indentforge::decode(&bytes)?;
    if args.stdin_filepath.is_some() && ignored(path, false, args.verbose, &mut HashMap::new())? {
        return Ok((!args.diff && !args.check).then(|| input.into_owned()));
    }
    let settings = indentforge::settings(path, &input, args.width, configs)?;
    let entry = cache.zip(settings.as_ref()).and_then(|(cache, cfg)| {
        Some((cache, indentforge::fingerprint(path, &bytes, &input, cfg)?))
    });
    if entry.is_some_and(|(cache, entry)| cache.known.contains(&entry)) {
        return Ok(None);
    }
    let output = match settings {
        Some(cfg) => indentforge::format_with(path, &input, &cfg)?,
        None => input.clone().into_owned(),
    };
    if args.verbose
        && let Some(reason) = indentforge::preserved_reason(path, &input)
    {
        eprintln!("Preserved {} ({reason})", path.display());
    }
    if !args.check && !args.write && !args.diff {
        return Ok(Some(output));
    }
    let utf16 = matches!(bytes.as_slice(), [0xff, 0xfe, ..] | [0xfe, 0xff, ..]);
    let output = if utf16 {
        output.strip_prefix('\u{feff}').unwrap_or(&output)
    } else {
        &output
    };
    if input == output {
        if let Some((cache, entry)) = entry {
            cache.new.lock().unwrap().insert(entry);
        }
        return Ok(None);
    }
    if args.write {
        if utf16 {
            let encode = if bytes[0] == 0xff {
                u16::to_le_bytes
            } else {
                u16::to_be_bytes
            };
            let mut encoded = bytes[..2].to_vec();
            encoded.extend(output.encode_utf16().flat_map(encode));
            replace(path, &bytes, &encoded)?;
        } else {
            replace(path, &bytes, output.as_bytes())?;
        }
        Ok(None)
    } else if args.quiet && args.check {
        Ok(Some(String::new()))
    } else if args.diff {
        let name = path.display().to_string();
        Ok(Some(
            TextDiff::from_lines(input.as_ref(), output)
                .unified_diff()
                .header(&name, &name)
                .to_string(),
        ))
    } else if args.output_format == OutputFormat::Text {
        Ok(Some(format!("{}\n", path.display())))
    } else {
        let same = input
            .split_inclusive('\n')
            .zip(output.split_inclusive('\n'))
            .take_while(|(a, b)| a == b);
        let message = "Not formatted. Run `indentforge format` on this file.";
        Ok(Some(args.output_format.finding(
            path,
            same.count() + 1,
            message,
        )))
    }
}

fn run(mut args: Cli) -> Result<u8> {
    let start = std::time::Instant::now();
    let mut removal = None;
    if let Some(cmd) = args.command.take() {
        ensure!(
            args.paths.is_empty()
                && args.stdin_filepath.is_none()
                && !args.write
                && !args.check
                && !args.diff,
            "choose one command or mode"
        );
        match cmd {
            Command::Format {
                paths,
                check,
                diff,
                remove_unused_usings,
            } => {
                // Not for --write, which editors run on every save.
                removal = (!check && !diff).then_some(remove_unused_usings);
                args.paths = paths;
                args.write = !check && !diff;
                args.check = check;
                args.diff = diff;
            }
            Command::Check { paths } => {
                args.check = true;
                args.paths = paths;
            }
            Command::Diff { paths } => {
                args.diff = true;
                args.paths = paths;
            }
            Command::ListFiles { paths } => {
                let mut out = io::stdout().lock();
                for file in files(&paths, args.verbose)? {
                    writeln!(out, "{}", file.display())?;
                }
                return Ok(0);
            }
            Command::PrintConfig { path } => {
                println!("{}", indentforge::print_config(&path, args.width)?);
                return Ok(0);
            }
            Command::Init { preset } => {
                let mut file =
                    fs::File::create_new(".editorconfig").context("cannot create .editorconfig")?;
                file.write_all(match preset {
                    Preset::Indentforge => include_bytes!("../editorconfig.example"),
                    Preset::Google => include_bytes!("../presets/google.editorconfig"),
                    Preset::Microsoft => include_bytes!("../presets/microsoft.editorconfig"),
                    Preset::Openai => include_bytes!("../presets/openai.editorconfig"),
                    Preset::Anthropic => include_bytes!("../presets/anthropic.editorconfig"),
                    Preset::AwsLambda => include_bytes!("../presets/aws-lambda.editorconfig"),
                    Preset::UnityGraphics => {
                        include_bytes!("../presets/unity-graphics.editorconfig")
                    }
                    Preset::JetbrainsFsharp => {
                        include_bytes!("../presets/jetbrains-fsharp.editorconfig")
                    }
                    Preset::Maui => include_bytes!("../presets/maui.editorconfig"),
                })?;
                return Ok(0);
            }
            Command::Completions { shell } => {
                clap_complete::generate(
                    shell,
                    &mut Cli::command(),
                    "indentforge",
                    &mut io::stdout(),
                );
                return Ok(0);
            }
            Command::Version => {
                println!("indentforge {}", env!("CARGO_PKG_VERSION"));
                return Ok(0);
            }
        }
    }
    ensure!(
        !args.quiet || args.check,
        "--quiet requires check or --check"
    );
    ensure!(
        args.output_format == OutputFormat::Text || args.check && !args.quiet,
        "--output-format requires check without --quiet"
    );
    if let Some(jobs) = args.jobs {
        rayon::ThreadPoolBuilder::new()
            .num_threads(jobs.get())
            .build_global()?;
    }

    let print_source = !args.write && !args.check && !args.diff;
    if print_source
        && args.stdin_filepath.is_none()
        && (args.paths.len() != 1 || args.paths[0].is_dir())
    {
        bail!("choose --check, --diff or --write for multiple files or directories");
    }
    ensure!(
        args.cache.is_none() || !print_source && args.stdin_filepath.is_none(),
        "--cache requires check, diff or format on files"
    );
    let cache = match &args.cache {
        Some(path) => Some((Cache::load(path)?, path.clone())),
        None if args.no_cache || print_source || args.stdin_filepath.is_some() => None,
        None => default_cache(),
    };
    let paths = match &args.stdin_filepath {
        Some(p) => vec![p.clone()],
        None => files(&args.paths, args.verbose)?,
    };
    if print_source && paths.is_empty() {
        // An explicitly ignored file still needs to round-trip through stdout.
        io::stdout().write_all(indentforge::decode(&fs::read(&args.paths[0])?)?.as_bytes())?;
        return Ok(0);
    }
    let configs = indentforge::ConfigCache::default();
    if let Some(request) = removal {
        unused_usings::remove(&paths, request, &configs, args.verbose)?;
    }
    let format_one = |path: &PathBuf| {
        process(
            path,
            &args,
            cache.as_ref().map(|(cache, _)| cache),
            &configs,
        )
        .with_context(|| path.display().to_string())
    };
    let results: Vec<_> = if paths.len() < 4 {
        paths.iter().map(format_one).enumerate().collect()
    } else {
        // Workers take the largest files first, so none of them starts one at the very end.
        let size = |path: &PathBuf| fs::metadata(path).map_or(0, |meta| meta.len());
        let mut queue: Vec<_> = paths.iter().enumerate().collect();
        queue.sort_by_cached_key(|(_, path)| std::cmp::Reverse(size(path)));
        let mut results: Vec<_> = queue
            .into_iter()
            .par_bridge()
            .map(|(i, path)| (i, format_one(path)))
            .collect();
        results.sort_unstable_by_key(|(i, _)| *i);
        results
    };
    let mut status = 0;
    let mut stdout = io::stdout().lock();
    let mut entries = Vec::new();
    for (i, result) in results {
        match result {
            Err(e) => {
                eprintln!("indentforge: {e:#}");
                status = 2;
                if args.output_format != OutputFormat::Text {
                    let message = e.root_cause().to_string();
                    entries.push(args.output_format.finding(&paths[i], 1, &message));
                }
            }
            Ok(Some(s)) => {
                if args.output_format == OutputFormat::Text {
                    stdout.write_all(s.as_bytes())?;
                } else {
                    entries.push(s);
                }
                if args.check || args.diff {
                    status = status.max(1);
                }
            }
            Ok(None) => (),
        }
    }
    if args.output_format == OutputFormat::Gitlab {
        writeln!(stdout, "[{}]", entries.join(",\n"))?;
    } else {
        stdout.write_all(entries.concat().as_bytes())?;
    }
    if let Some((cache, path)) = cache {
        let saved = cache.save(&path);
        // Losing the default cache only costs time on the next run.
        if args.cache.is_some() {
            saved.with_context(|| path.display().to_string())?;
        }
    }
    if args.verbose {
        eprintln!("{} files in {:.2?}", paths.len(), start.elapsed());
    }
    Ok(status)
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(status) => ExitCode::from(status),
        Err(e) => {
            eprintln!("indentforge: {e:#}");
            ExitCode::from(2)
        }
    }
}
