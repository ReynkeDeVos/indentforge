# Indentforge 0.1.5 field test

## What worked on real projects?

We ran the default formatter in separate copies of three repositories, respecting their EditorConfig and ignore files. Then we ran `check` on those copies. A rejection includes any file the CLI reported as an error, even malformed test inputs and unsupported encodings. Accepted files include files already formatted and files intentionally left alone.

| Repository at tested revision | Files scanned | Rejected | Razor rejected / scanned | Further changes on second pass |
| --- | ---: | ---: | ---: | ---: |
| [MudBlazor](https://github.com/MudBlazor/MudBlazor/tree/54cee6a8a6b3bcf051489a12ff66ac48af145a3d) | 3,601 | 0 | 0 / 2,142 | 0 |
| [Orchard Core](https://github.com/OrchardCMS/OrchardCore/tree/07eaff605c59cc4bbb956ee357c045935ebf3a74) | 11,066 | 1 | 0 / 2,211 | 0 |
| [ASP.NET Core](https://github.com/dotnet/aspnetcore/tree/e57b0c26a1815ead6927d904ebd37e92961a6a5d) | 14,548 | 1 | 1 / 1,622 | 0 |
| **Total** | **29,215** | **2** | **1 / 5,975** | **0** |

The same inputs produced [364 errors in 0.1.3](https://github.com/ReynkeDeVos/indentforge/blob/v0.1.3/benchmarks/README.md), [23 in 0.1.4](https://github.com/ReynkeDeVos/indentforge/blob/v0.1.4/benchmarks/README.md) and **two in 0.1.5**. Both remaining files deliberately trigger compiler or parser errors. Both commands reported the same two paths and exited 2 in the affected repositories. MudBlazor passed without exclusions.

Of the [previous 23 errors](remaining.md), 17 files went through formatting, including 16 conditional templates. Seven needed edits. Four more files were non-XML configurations or encoded snapshots and stayed untouched. Across the entire run, the CLI explicitly marked 12 files as preserved. With the two optional fixture exclusions, `check` exited 0 on all three formatted copies, covering 29,213 files.

**Why keep 100 columns?** With four spaces for C# and Razor, it leaves room for a typical component call while allowing long argument lists to wrap. Two spaces keep nested web assets compact. We kept those defaults after reviewing sample diffs. The repositories have their own overrides. This exercise measures stability and coverage, not developer preference.

### Independent checks

The [.NET 10 validator](validate/Program.cs) compared 13,933 changed C# files. Roslyn found zero differences in ordered node kinds, token kinds, token text or missing flags. This skips trivia such as comments and inactive preprocessor regions. The validator reads text, ignoring BOM-only differences.

Since 0.5.0, Indentforge also sorts `using` lines and modifiers and adds or removes the comma after the last item of a list. The validator accepts exactly these changes and compares all comments too. It found no other difference in 30,838 changed C# files from the [ten projects](projects.txt).

Across 4,250 changed Razor files, the standalone Razor SDK parser reported a different set of error IDs with multiplicities for [Interop.razor](https://github.com/dotnet/aspnetcore/blob/e57b0c26a1815ead6927d904ebd37e92961a6a5d/src/Components/Testing/testassets/NativeAotTestApp/Components/Pages/Interop.razor). This parser runs without project imports or tag helpers and reported errors in both versions. Both versions compiled cleanly in a minimal .NET 10 Razor project with supporting types. We did not build the three full applications or compare rendered pages. Stable output alone cannot establish semantic equivalence.

We also expanded the 16 template inputs before and after formatting using `dotnet new` with a temporary template manifest and four sets of Boolean flags. All 52 JSON comparisons matched after parsing without comments. All 12 Razor comparisons matched after removing whitespace. These checks cover sample combinations and cannot detect changes in whitespace-sensitive Razor output.

## How long does a fresh CLI call take?

The timings below are from **0.2.0**. The compatibility tests above are from 0.1.5. [Timings of 0.1.4](https://github.com/ReynkeDeVos/indentforge/blob/v0.1.5/benchmarks/README.md#how-long-does-a-fresh-cli-call-take) were taken on another day, so do not read the difference as a change in speed.

![Median CLI timings on MudBlazor](../docs/benchmarks.png)

### C# project test

All tools received copies of the same 682 C# sources from `src/MudBlazor` with no repository configuration. We used a minimal .NET 10 project and solution, with restore outside the timed interval. Each command ran once to warm up, then five times with inputs reset each time. The order alternated between Indentforge, CSharpier and both Microsoft modes. JetBrains ran on its own afterwards. Timings include process startup, project loading and file writes. Machine load varied, so the ranges matter.

| Command | Median | Range | Files changed |
| --- | ---: | ---: | ---: |
| Indentforge 0.2.0 | 311 ms | 295–393 ms | 446 |
| CSharpier 1.4.3 | 2,935 ms | 2,856–3,647 ms | 545 |
| dotnet format whitespace · folder | 4,203 ms | 4,024–4,600 ms | 0 |
| dotnet format whitespace · project | 5,618 ms | 4,864–6,183 ms | 0 |
| JetBrains ReSharper CleanupCode 2026.3.2 | 52,551 ms | 50,968–56,476 ms | 682 |

[Project samples](project.json) · [Commands and checks](time_project.py)

Roslyn’s whitespace rules left the original sources unchanged. The diagnostic summary confirmed the workspace size. A separate control run corrected a deliberately misformatted file. ReSharper used the built-in Reformat Code profile with building disabled. CSharpier ran without caching or its MSBuild check. ReSharper kept its default caches between runs. The tools do different work. This measures a fresh CLI invocation with warm filesystem caches, excluding project creation and input copying. We did not measure the Rider IDE, editor plugins or persistent servers.

### How much does a cache help?

This test uses the same 682 C# sources. Each tool got its own project, which it formatted until another pass changed nothing. We then timed `format` on those unchanged files, so these numbers do not compare with the table above, where files had to be rewritten. One warm-up, five runs, alternating order, on a desktop that was not idle. Indentforge, CSharpier and Microsoft ran as one group, ReSharper as another.

| Command | Without cache | Range | With its own cache | Range |
| --- | ---: | ---: | ---: | ---: |
| Indentforge 0.2.0 | 170 ms | 151–254 ms | 11 ms | 10–14 ms |
| CSharpier 1.4.3 | 1,558 ms | 1,550–2,114 ms | 262 ms | 255–362 ms |
| dotnet format whitespace · folder | 4,628 ms | 3,474–5,199 ms | none | |
| dotnet format whitespace · project | 5,372 ms | 4,610–6,219 ms | none | |
| JetBrains ReSharper CleanupCode 2026.3.2 | 45,654 ms | 44,153–53,406 ms | 41,670 ms | 40,435–47,670 ms |

- **Indentforge** 0.2.0 needs `--cache FILE`. Later versions cache by default, and the scripts here pass `--no-cache` for the uncached runs. They no longer work with 0.2.0.
- **CSharpier** caches by default for `format`. `--no-cache` turns that off. Its `check` command needs `--use-cache`.
- **ReSharper** always writes caches. We emptied its data folder before each run for the first column and kept it for the second. The cached run was faster in all five rounds.
- **dotnet format** 10.0.405 and **RazorFmt** 0.7.0 have no cache option. RazorFmt handles only Razor files, so it is not in this table.

Indentforge and CSharpier both still read and hash every file. This is the best case for a cache. Every changed file costs its normal formatting time again. Two earlier runs of the first group gave medians within 11% of these for Indentforge and CSharpier and within 22% for dotnet format.

[Cache samples](cache.json) · [Timing script](time_cache.py)

### Razor and single-buffer tests

Of 168 Razor components, Indentforge accepted all and RazorFmt rejected 9. We timed the 159 accepted by both. For editor-style input, each invocation processes one unsaved buffer over stdin. These are separate seven-run medians after one warm-up, alternating order. The script also records a second C# batch outside the project test.

| Input | Indentforge | Other CLI |
| --- | ---: | ---: |
| 159 Razor files, write to disk | 64.326 ms | RazorFmt 1411.542 ms |
| MudAlert.razor, 790 bytes | 3.113 ms | RazorFmt 493.304 ms |
| MudAlert.razor.cs, 8,321 bytes | 5.052 ms | CSharpier 310.841 ms |

[Samples and exclusions](times.json) · [Timing script](time_cli.py)

Linux x64, Intel Core Ultra 5 135U, 14 logical CPUs, .NET SDK 10.0.405, RazorFmt 0.7.0. Output styles differ.

## Reproduce

Set `RF` to an absolute Indentforge checkout path. Put the release CLI, CSharpier, RazorFmt and JetBrains `jb` on PATH. Use a fresh directory outside your projects. Check out the three revisions linked above with the directory names below. Run the following in Bash with .NET SDK 10.0.405. The validator uses SDK internals that may change.

```bash
for repo in MudBlazor OrchardCore aspnetcore; do
  indentforge list-files "$repo" > "$repo.files"
  cp -a "$repo" "$repo.out"
  (cd "$repo.out" && indentforge format . --no-cache --verbose) 2> "$repo.errors" || test $? -eq 2
  (cd "$repo.out" && indentforge check . --no-cache --verbose) > "$repo.drift" 2> "$repo.errors2" || test $? -eq 2
  grep -c '^indentforge:' "$repo.errors"
  wc -l "$repo.drift"
done
dotnet run --project "$RF/benchmarks/validate" -c Release -- MudBlazor OrchardCore aspnetcore
python3 "$RF/benchmarks/time_project.py" MudBlazor indentforge csharpier dotnet dotnet-folder > project-fast.json
python3 "$RF/benchmarks/time_project.py" MudBlazor jetbrains > project-jetbrains.json
python3 "$RF/benchmarks/time_cli.py" MudBlazor > times.json
python3 "$RF/benchmarks/time_cache.py" MudBlazor indentforge csharpier dotnet dotnet-folder > cache-fast.json
python3 "$RF/benchmarks/time_cache.py" MudBlazor jetbrains > cache-jetbrains.json
```

To redraw the chart, merge the two project files into `$RF/benchmarks/project.json` and the two cache files into `$RF/benchmarks/cache.json`. Copy `times.json` there too, set the Indentforge version in `chart.py` and run `python3 "$RF/benchmarks/chart.py"`. It needs `rsvg-convert` and the Inter font.
