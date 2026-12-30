# Indentforge

**One formatter for C#, Razor and Blazor.** Save a `.razor` file and Indentforge wraps the component attributes and the C# inside `@code`. Move the method into a `.cs` file and it wraps the same way.

[Editor setup](#set-up-your-editor) · [CLI and CI](#cli-and-ci) · [Switch a project](docs/adopting.md) · [Benchmarks](#how-fast-is-it) · [Releases](https://github.com/ReynkeDeVos/indentforge/releases)

**Watch what changes on save.** One Blazor file with five languages, one long LINQ query, then 682 C# files in the terminal. Unmute for the keystrokes and original soundtrack.

https://github.com/user-attachments/assets/f8b33d32-0542-4dae-a941-18d11fc2f83c

[Demo and audio credits](docs/audio-credits.md)

## Why Indentforge?

A Blazor component can mix markup, C# expressions and a whole class body. Indentforge formats them together. It takes an unsaved buffer over stdin, returns the result on stdout and runs in CI without loading a solution. Keep Roslyn for completion, diagnostics and refactoring.

The Rust binary includes [CSharpier](https://csharpier.com/)-inspired C# formatting and [Oxfmt](https://oxc.rs/docs/guide/usage/formatter.html)-inspired web defaults. Start with 100 columns, four spaces for C# and Razor, and two for web files.

<details>
<summary><strong>Try the example from the video</strong></summary>

The demo uses 72 columns. Paste this into a shell with Indentforge installed.

```sh
indentforge --width 72 --stdin-filepath Checkout.razor <<'RAZOR'
@page "/checkout"
<button class="buy" disabled="@busy" @onclick="async()=>await Buy(2)">$@(price*2)</button>
<style>
.buy{color:white;background:#e34a16}
</style>
<script>
function ding(n){for(let i=0;i<n;i++)bell.play()}
</script>
@code {
decimal price=15;bool busy;
async Task Buy(int n){busy=true;await Cart.Order(n);busy=false;}
}
RAZOR
```

Indentforge prints the result without writing a file.

```razor
@page "/checkout"
<button
    class="buy"
    disabled="@busy"
    @onclick="async () => await Buy(2)">$@(price * 2)</button>
<style>
    .buy {
        color: white;
        background: #e34a16;
    }
</style>
<script>
    function ding(n) {
        for (let i = 0; i < n; i++) bell.play();
    }
</script>
@code
{
    decimal price = 15;
    bool busy;

    async Task Buy(int n)
    {
        busy = true;
        await Cart.Order(n);
        busy = false;
    }
}
```

</details>

<details>
<summary><strong>Compare Indentforge with 16 alternatives</strong></summary>

**Already happy with Rider?** Its integrated C# and Razor formatter is a strong choice, especially for teams with ReSharper rules. [CleanupCode](https://www.jetbrains.com/help/resharper/CleanupCode.html) brings that tooling to project files and CI. Its documented workflow works on disk. Indentforge takes unsaved buffers over stdin and returns formatted text on stdout without loading a solution. It follows the .NET formatting options in EditorConfig but not the `resharper_*` ones, so it cannot promise a clean Rider check.

**CSharpier + RazorFmt** is a good combination for teams that want CSharpier’s exact C# style and Roslyn formatting in Razor. Indentforge uses the same wrapping rules in both places. In MudBlazor, Orchard Core and ASP.NET Core it rejects two files, and both are [broken on purpose](benchmarks/remaining.md). [See the large-project tests](benchmarks/README.md).

✅ Supported · ◐ Partial, optional or delegated · 🧪 Experimental · ❌ Outside the documented scope · ? Unconfirmed · — No Razor support

| Formatter | .cs | .razor | .cshtml | XML / .csproj | Wrap C# | Wrap C# in Razor | Indent Razor HTML | Wrap attributes by width | Razor expressions | Inline JS / CSS | Web files¹ | JSON | YAML | EditorConfig | Opinionated | VS Code | CLI |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **Indentforge** | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ | ✅² | ✅ | ✅ | ✅ |
| [Roslyn + Razor tooling](https://github.com/dotnet/razor) | ✅ | ✅ | ✅ | ❌ | ❌ | ❌ | ✅ | ? | ✅ | ? | ❌ | ❌ | ❌ | ✅ | ❌ | ✅ | ◐ |
| [dotnet format](https://learn.microsoft.com/en-us/dotnet/core/tools/dotnet-format) | ✅ | ❌ | ❌ | ❌ | ❌ | — | — | — | — | — | ❌ | ❌ | ❌ | ✅ | ❌ | — | ✅ |
| [CSharpier](https://csharpier.com/docs/Configuration) | ✅ | ❌ | ❌ | ✅ | ✅ | — | — | — | — | — | ❌ | ❌ | ❌ | ◐ | ✅ | ✅ | ✅ |
| [Curb](https://github.com/nullean/curb#razor-experimental) | ✅ | 🧪 | 🧪 | ❌ | ◐ | 🧪 | 🧪 | ❌ | ❌ | ❌ | ❌ | ❌ | ❌ | ✅ | ❌ | ? | ✅ |
| [RazorFmt](https://github.com/vybraan/razorfmt) | ❌ | ✅ | ✅ | ❌ | ❌ | ❌ | ✅ | ◐ | ◐ | ❌ | ❌ | ❌ | ❌ | ◐ | ◐ | ✅ | ✅ |
| [CSharpier + RazorFmt](https://github.com/vybraan/razorfmt) | ✅ | ✅ | ✅ | ✅ | ✅ | ❌ | ✅ | ◐ | ◐ | ❌ | ❌ | ❌ | ❌ | ◐ | ◐ | ✅ | ✅ |
| [RazorFormatter](https://github.com/Khilaraj123/RazorFormatter) | ❌ | ✅ | ✅ | ❌ | ❌ | ? | ✅ | ◐ | ? | ✅ | ❌ | ❌ | ❌ | ◐ | ◐ | ✅ | ✅ |
| [BlazorLore](https://marketplace.visualstudio.com/items?itemName=BlazorLore.blazor-formatter) | ❌ | ✅ | ✅ | ❌ | ❌ | ? | ✅ | ◐ | ? | ? | ❌ | ❌ | ❌ | ? | ◐ | ✅ | ✅ |
| [Prettier + razor2 + CSharpier](https://github.com/rmacfie/prettier-plugin-razor2) | ✅ | ✅ | ✅ | ✅ | ✅ | ◐ | ✅ | ◐ | ? | ? | ✅ | ✅ | ✅ | ◐ | ✅ | ◐ | ✅ |
| [rsharpier](https://github.com/vivainio/rsharpier) | ✅ | ❌ | ❌ | ✅ | ✅ | — | — | — | — | — | ❌ | ❌ | ❌ | ◐ | ✅ | ? | ✅ |
| [csharp-format](https://github.com/uwx/csharp-format) | ✅ | ❌ | ❌ | ❌ | ✅ | — | — | — | — | — | ❌ | ❌ | ❌ | ✅ | ❌ | ? | ✅ |
| [Rider / ReSharper](https://www.jetbrains.com/help/rider/Code_Style_CSHARP_LineBreaksPageSchema.html) | ✅ | ✅ | ✅ | ✅ | ✅ | ? | ✅ | ? | ◐ | ? | ✅ | ✅ | ✅ | ✅ | ❌ | ❌ | ◐ |
| [dprint + CSharpier + Oxc](https://plugins.dprint.dev/info.json) | ◐ | ❌ | ❌ | ◐ | ◐ | — | — | — | — | — | ◐ | ◐ | ? | ? | ◐ | ✅ | ✅ |
| [Oxfmt](https://oxc.rs/docs/guide/usage/formatter.html) | ❌ | ❌ | ❌ | ❌ | ❌ | — | — | — | — | — | ✅ | ✅ | ✅ | ◐ | ✅ | ✅ | ✅ |
| [Prettier](https://prettier.io/docs/options) | ❌ | ❌ | ❌ | ❌ | ❌ | — | — | — | — | — | ✅ | ✅ | ✅ | ◐ | ✅ | ✅ | ✅ |
| [Rapikan](https://marketplace.visualstudio.com/items?itemName=Rapikan.rapikan) | ◐ | ❌ | ❌ | ? | ◐ | — | — | — | — | — | ◐ | ◐ | ◐ | ? | ◐ | ✅ | ? |

¹ Standalone HTML, CSS, JS and TS. The markup columns refer to Razor files only. Wrapping means inserting line breaks to fit a width. BlazorLore uses attribute counts. RazorFmt can wrap tags and formats single-line `@(...)` expressions. Pairing it with CSharpier keeps CSharpier in separate files. The [razor2 plugin](https://github.com/rmacfie/prettier-plugin-razor2#c-formatting) calls it inside Razor blocks.

² The .NET options for spacing, braces and the indentation of `switch` and labels. The [few without an effect](REFERENCE.md#editorconfig) are mostly about line breaks, which follow the line width. [`using` lines are sorted](REFERENCE.md#sorting-commas-and-blank-lines) as in Visual Studio.

Based on the linked documentation in December 2026. Rows that name multiple tools need those tools together. [Microsoft’s Razor tooling](https://github.com/dotnet/razor) supplies Razor support in the editor. [`dotnet format`](https://learn.microsoft.com/en-us/dotnet/core/tools/dotnet-format) covers the C# side in CI. Roslyn LSP and Conform can still provide code intelligence and format-on-save respectively.

</details>

<details>
<summary><strong>Supported files and project settings</strong></summary>

| Purpose | Extensions |
| --- | --- |
| C# and Razor | `.cs` `.csx` `.razor` `.cshtml` |
| Build, publish and test | `.csproj` `.slnx` `.slnf` `.proj` `.dcproj` `.props` `.targets` `.nuspec` `.pubxml` `.runsettings` `.ruleset` |
| Configuration and resources | `.xml` `.config` (XML) `.resx` `.json` `.jsonc` `.webmanifest` |
| CI and deployment | `.yaml` `.yml` (GitHub Actions, GitLab CI, Docker Compose) |
| Pages, styles and interop | `.html` `.htm` `.css` `.scss` `.js` `.mjs` `.cjs` `.ts` `.mts` `.cts` |

That includes `Directory.Build.props`, `Directory.Packages.props`, `NuGet.Config`, `global.json`, `appsettings.*.json`, `launchSettings.json`, `Counter.razor.css` and [`Counter.razor.js`](https://learn.microsoft.com/en-us/aspnet/core/blazor/javascript-interoperability/location-of-javascript). TypeScript is optional source for projects that compile it to JavaScript. Indentforge does no compilation.

[EditorConfig](REFERENCE.md#editorconfig) is read for settings. Classic `.sln` and INI files are outside the formatter’s scope.

</details>

## Set up your editor

Works on Windows, macOS and Linux, on x64 and Arm64. The extensions for Visual Studio, Rider, IntelliJ IDEA and VS Code contain the formatter, and the installers for the other editors download it. You only need a separate CLI for the terminal, CI or [manual setup](editors/README.md).

<details>
<summary><strong>Copy a setup prompt for an AI assistant</strong></summary>

```text
Set up https://github.com/ReynkeDeVos/indentforge for [editor] on this machine.
Check the OS, CPU and existing formatter settings first. Use the official
release for this host and the README’s editor-specific setup. Avoid a
separate CLI if the editor already bundles it. Preserve my settings, merge
only the necessary entries and ask before replacing another formatter.
Verify format on save with a temporary .razor file. Do not reformat my project.
```

</details>

<details>
<summary><strong>Visual Studio 18.11 LTS or newer</strong></summary>

[Download the VSIX](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-visualstudio-0.4.1.vsix), close Visual Studio and open the file. Then turn on **Tools → Options → Indentforge → General → Format on save**, or run **Edit → Format with Indentforge**.

</details>

<details>
<summary><strong>Rider and IntelliJ IDEA 2026.3 or newer</strong></summary>

[Download the plugin ZIP](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-jetbrains-0.4.1.zip) and leave it zipped. In **Settings → Plugins → ⚙ → Install Plugin from Disk…**, select the ZIP. Then turn on **Settings → Tools → Actions on Save → Format with Indentforge**, or run **Tools → Format with Indentforge**.

</details>

<details>
<summary><strong>VS Code</strong></summary>

Download the VSIX for your system, then open **Extensions → … → Install from VSIX…**.

| | x64 | Arm64 |
| --- | --- | --- |
| Windows | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-windows-x64.vsix) | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-windows-arm64.vsix) |
| macOS | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-macos-x64.vsix) | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-macos-arm64.vsix) |
| Linux | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-linux-x64.vsix) | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-linux-arm64.vsix) |
| Alpine containers | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-alpine-x64.vsix) | [Download](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-alpine-arm64.vsix) |

On macOS and Linux, this does the same.

```sh
curl -fsSL https://raw.githubusercontent.com/ReynkeDeVos/indentforge/v0.4.1/install.sh | sh -s -- vscode
```

Choose **Format Document With… → Configure Default Formatter… → Indentforge** for each language. Turn on [Editor → Format On Save](editors/vscode/README.md).

</details>

<details>
<summary><strong>Neovim 0.10+</strong></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/ReynkeDeVos/indentforge/v0.4.1/install.sh | sh -s -- nvim
```

Restart Neovim. Save a file or run `:Indentforge`. No plugin manager required. If you already use Conform, see the [manual setup](editors/README.md#neovim).

</details>

<details>
<summary><strong>LazyVim</strong></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/ReynkeDeVos/indentforge/v0.4.1/install.sh | sh -s -- lazyvim
```

Restart LazyVim and press <kbd>Ctrl</kbd> + <kbd>S</kbd> to save. If autoformat is off, run `:lua vim.b.autoformat = true` for this buffer. Use `<leader>cf` for a manual pass. This uses LazyVim’s Conform setup. Skip the plain Neovim installer.

</details>

<details>
<summary><strong>Zed</strong></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/ReynkeDeVos/indentforge/v0.4.1/install.sh | sh -s -- zed
```

Restart Zed and save a file. Enable the [language extensions](editors/README.md#zed) you use. Razor files use HTML highlighting.

</details>

<details>
<summary><strong>Helix</strong></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/ReynkeDeVos/indentforge/v0.4.1/install.sh | sh -s -- helix
```

Restart Helix and save a file or run `:format`. The built-in external formatter needs no plugin.

</details>

## CLI and CI

```sh
indentforge diff .     # Preview changes
indentforge format .   # Apply them
indentforge check .    # CI exits 0 if clean, 1 for changes, 2 on error
```

Files that were already clean are skipped the next time, which makes repeated runs at least ten times faster. `--no-cache` turns that off. [How the cache works](REFERENCE.md#cache).

<details>
<summary><strong>Install as a .NET tool · needs the .NET 10 SDK or newer</strong></summary>

[Download the `.nupkg` for your system](https://github.com/ReynkeDeVos/indentforge/releases/tag/v0.4.1) and `Indentforge.0.4.1.nupkg` into one folder.

```sh
dotnet new tool-manifest
dotnet tool install Indentforge --add-source ./that-folder
dotnet indentforge check .
```

</details>

<details>
<summary><strong>Install with mise</strong></summary>

```sh
mise use -g github:ReynkeDeVos/indentforge
```

Replace `-g` with `--pin` to pin the resolved version in this project.

By default, mise skips releases less than 24 hours old. If `minimum_release_age` hides every release, wait until one is eligible or append the exact `@version` shown in the error.

</details>

<details>
<summary><strong>Install with Homebrew · macOS or Linux</strong></summary>

```sh
brew tap reynkedevos/indentforge https://github.com/ReynkeDeVos/indentforge
brew install reynkedevos/indentforge/indentforge
```

</details>

<details>
<summary><strong>Install with the shell script · macOS or Linux</strong></summary>

```sh
curl -fsSL https://raw.githubusercontent.com/ReynkeDeVos/indentforge/v0.4.1/install.sh | sh -s -- cli
```

Installs to `~/.local/bin`. Keep that directory on your PATH.

</details>

<details>
<summary><strong>Download the binary · Windows, macOS or Linux</strong></summary>

| | x64 | Arm64 |
| --- | --- | --- |
| Windows | [ZIP](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-windows-x64.zip) | [ZIP](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-windows-arm64.zip) |
| macOS | [Archive](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-macos-x64.tar.gz) | [Archive](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-macos-arm64.tar.gz) |
| Linux | [Archive](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-linux-x64.tar.gz) | [Archive](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge-0.4.1-linux-arm64.tar.gz) |

Extract `indentforge` into a directory on your PATH. To check that GitHub built the file from this repository, run `gh attestation verify FILE -R ReynkeDeVos/indentforge`. There are also [checksums](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/SHA256SUMS) and a [list of components](https://github.com/ReynkeDeVos/indentforge/releases/download/v0.4.1/indentforge.cdx.json).

</details>

<details>
<summary><strong>Build with Cargo</strong></summary>

Requires stable Rust and a C compiler.

```sh
cargo install --locked --git https://github.com/ReynkeDeVos/indentforge --tag v0.4.1
```

</details>

## Project settings

Keep snapshots and deliberate syntax errors out of format-on-save and CI with [`.indentforgeignore`](REFERENCE.md#ignoring-files). Put one Git-style pattern per line in the project root.

```gitignore
**/Snapshots/
**/*.generated.cs
```

To keep a hand-formatted C# statement or member, put `// indentforge-ignore` above it. For Razor markup, put `@* indentforge-ignore *@` above the element or component. [Inline ignores](REFERENCE.md#inline-ignores) also support ranges, XML elements and existing CSharpier comments.

No config file is required. To start from a [preset](REFERENCE.md#presets), run `indentforge init --help`. Editors and CI share the same `.editorconfig`. `using` lines and modifiers are sorted, and broken lists end with a comma. [Each of these can be turned off](REFERENCE.md#sorting-commas-and-blank-lines). [Removing unused `using` lines](REFERENCE.md#unused-using-lines) and [sorting JS and TS imports](REFERENCE.md#javascript-and-typescript) like Oxfmt are opt-in.

## How fast is it?

[![Bar chart of median formatting times on MudBlazor. 682 C# files: Indentforge 0.31 s, CSharpier 2.9 s, dotnet format 4.2 s, ReSharper CleanupCode 53 s. Again with nothing changed and caches on: Indentforge 0.01 s, CSharpier 0.26 s, dotnet format 4.6 s without a cache, ReSharper 42 s. 159 Razor files: Indentforge 0.06 s, RazorFmt 1.4 s.](docs/benchmarks.png)](benchmarks/README.md)

These timings use fresh processes on the same sources. In the first group, CSharpier ran without its cache and dotnet format found no whitespace to change. ReSharper loaded a solution. These numbers include startup and say little about an already running Rider session.

**Repeat runs with a cache** · CSharpier and ReSharper have caches too, so each tool gets to use its own. Here each tool runs its format command again on 682 files it has already formatted, and nothing has changed since.

| Command | Without cache | With its own cache |
| --- | ---: | ---: |
| Indentforge 0.2.0, `--cache` | 170 ms | **11 ms** |
| CSharpier 1.4.3, on by default | 1.56 s | 262 ms |
| dotnet format whitespace, folder mode | 4.63 s | no cache |
| dotnet format whitespace, project mode | 5.37 s | no cache |
| ReSharper CleanupCode 2026.3.2, always on | 45.7 s | 41.7 s |

Since 0.3.0, Indentforge uses its cache by default too. [How it works](REFERENCE.md#cache) · [How we measured](benchmarks/README.md#how-much-does-a-cache-help).

**Coverage** · We ran 0.1.5 twice on 29,215 files from MudBlazor, Orchard Core and ASP.NET Core. Only [two intentionally broken test files](benchmarks/remaining.md) raised errors. The second pass produced no further edits. Every change now also runs on [ten projects](benchmarks/projects.txt) with about 70,000 files. [Test results and benchmark method](benchmarks/README.md).

[All commands](REFERENCE.md#cli) · [Formatting defaults](REFERENCE.md#formatting) · [Known limits](REFERENCE.md#limits) · [Layout changes between versions](REFERENCE.md#versions-and-layout-changes) · [Development](REFERENCE.md#development) · [Security](SECURITY.md) · [MIT License](LICENSE)
