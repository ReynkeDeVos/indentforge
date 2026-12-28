# Indentforge reference

## CLI

Build with stable Rust, Cargo and a C compiler for the Tree-sitter grammars.

```sh
cargo install --locked --path .
indentforge Pages/Counter.razor             # print the result
indentforge diff .                          # preview changes
indentforge format .                        # format in place
indentforge check .                         # verify in CI
indentforge list-files .                    # inspect the scan
indentforge print-config Pages/Counter.razor # resolved options as JSON
indentforge init                            # create a new .editorconfig
indentforge completions bash                # also zsh, fish, powershell and elvish
indentforge --width 80 --stdin-filepath Pages/Counter.razor < Pages/Counter.razor
```

Use `--help` or `--version` to inspect the installed CLI. `format` (aliases `fmt` and `write`) requires explicit paths. `check`, `diff` and `list-files` default to the current directory. Use `--jobs 4` to limit workers, `--verbose` for timing or `check --quiet` for errors only. The original modes `--check`, `--diff` and `--write` also work.

`check --output-format github`, `azure` or `gitlab` marks unformatted files in a pull request. See the [pipeline examples](docs/adopting.md#6-check-pull-requests).

Check and diff exit with **0** for clean, **1** for changes and **2** for errors. Standard input never writes to the named file. Independent files run in parallel. Each changed file is replaced separately, so a failed batch can still update other files. Preview the first run in a clean checkout.

## Cache

Indentforge remembers which files were already clean and skips them the next time `check`, `diff` or `format` runs. This is on by default and makes repeated runs over the same project at least ten times faster.

A file is formatted again when its content, name, resolved settings or the Indentforge version changes. You never need to clear the cache after editing `.editorconfig`. Files with conditional .NET template blocks are always formatted. Only files that need no change are remembered, so the first run after a large reformat still takes the full time.

| Option | Effect |
| --- | --- |
| `--no-cache` | Formats every file again. Use it for a final check before a release or when you change Indentforge itself. |
| `--cache FILE` | Keeps the list in `FILE` instead. Its directory must already exist. Do not commit the file. |

All projects share one small file that holds only hashes. You can delete it at any time.

| System | Location |
| --- | --- |
| Linux | `$XDG_CACHE_HOME/indentforge/clean-files`, or `~/.cache/indentforge/clean-files` |
| macOS | `~/Library/Caches/indentforge/clean-files` |
| Windows | `%LOCALAPPDATA%\indentforge\clean-files` |

If that directory is missing or read-only, as in some containers, Indentforge formats every file and carries on.

**Editors** · Format on save sends one unsaved buffer through `--stdin-filepath`. That takes milliseconds and does not use the cache.

**CI** · A runner that keeps its home directory between jobs needs no setup. Hosted runners start empty, so every run formats everything. Restoring the cache there takes a few seconds itself and only pays off for very large projects. On GitHub Actions with Linux, add this after the checkout step.

```yaml
- uses: actions/cache@v6
  with:
    path: ~/.cache/indentforge
    key: indentforge-${{ runner.os }}-${{ github.run_id }}
    restore-keys: indentforge-${{ runner.os }}-
- run: indentforge check .
```

## Ignoring files

Put one Git-style pattern per line in `.indentforgeignore`. For example, to skip snapshots and generated C# clients while keeping one client in the formatter’s scope, use

```gitignore
Snapshots/
Clients/*.cs
!Clients/Manual.cs
```

`format`, `check`, `diff` and `list-files` skip matching files and directories even when named directly. Formatting a single ignored file to stdout or passing an ignored editor buffer through `--stdin-filepath` returns the original text. Use `--verbose` to see skipped inputs.

Directory scans respect Git ignore rules and `.indentforgeignore`. They include YAML workflows in `.github/workflows/` and `.gitlab-ci.yml`. They skip other hidden entries, symlinks, common generated suffixes, minified JS/CSS, `bin`, `obj`, `target`, `dist`, `node_modules` and `wwwroot/lib`. Explicit files bypass other scan exclusions, including `.gitignore`.

## Inline ignores

Put `// indentforge-ignore` above a C# statement or member to keep its internal layout. This also works in C# blocks in Razor. Use `-start` and `-end` for several statements, members or object initializer entries. An optional reason follows a space and a hyphen.

```csharp
// indentforge-ignore - keep the coordinates together
var origin = new Point( 0, 0 );

// indentforge-ignore-start
var left  = new Point(-1, 0);
var right = new Point( 1, 0);
// indentforge-ignore-end
```

In `.razor` and `.cshtml` markup, use a Razor comment before the next element, component or Razor block. It preserves the contents too, including nested markup and expressions. [Razor comments](https://learn.microsoft.com/en-us/aspnet/core/mvc/views/razor#comments) stay out of rendered HTML.

```razor
@* indentforge-ignore - keep this row together *@
<tr><td>@item.Name</td><td>@item.Price</td></tr>

@* indentforge-ignore-start *@
<Cell Value="Min"     />
<Cell Value="Maximum" />
@* indentforge-ignore-end *@
```

Keep both range markers under the same parent. Indentforge also recognizes `@* @formatter:off *@` and `@* @formatter:on *@` as a pair in Razor markup.

In XML and MSBuild files, use XML comments around a range or above the element to preserve, including its children.

```xml
<!-- indentforge-ignore -->
<ItemGroup><Compile Include="Example.cs" /></ItemGroup>
```

All three markers also accept the [CSharpier spelling](https://csharpier.com/docs/Ignore), such as `// csharpier-ignore` and `<!-- csharpier-ignore-start -->`. Keep both ends of a range in the same block, initializer or XML parent. Unmatched range markers cause a formatting error. Ignored code must still parse. File-wide line ending settings still apply.

## Formatting

The preferred width is 100 columns. Long calls and component attributes break across lines. An indivisible token, comment, string or expression can exceed the target.

| Files | Behavior |
| --- | --- |
| C# and scripts | Four spaces, Allman braces, wrapping for calls, parameters, initializers, chains and expressions. Parsed C# is checked again after changes for syntax and token preservation. |
| Razor and CSHTML | Four spaces, HTML nesting and attribute wrapping, C# blocks, expressions, control flow and [inline JS, CSS and JSON](#inline-js-css-and-json). Mixed content and whitespace-sensitive regions receive conservative handling. |
| XML, MSBuild and resources | Two spaces. Preserves namespace declarations, values, mixed content, CDATA and `xml:space="preserve"`. |
| YAML and YML | Two spaces by default, even with a global tab preference. The formatter checks parsed values, tags, aliases and structure before writing. A final literal or folded block keeps the original trailing line breaks. |
| HTML, CSS, SCSS, JS, TS, JSON and JSONC | Two spaces and LF. JavaScript and TypeScript prefer double quotes, semicolons, parentheses on arrow parameters and trailing commas in multiline lists. Common .NET appsettings files allow JSON comments. |

A long chain breaks before each call. Properties before the first call stay with their object, and a lambda with a body in braces stays on the line of its call when it is the only argument.

```csharp
var names = _db.Orders
    .Where(order => order.IsOpen && order.Total > minimumTotal && order.Region == region)
    .Select(order => order.Customer.Name)
    .ToList();

builder.Services
    .AddControllers()
    .AddJsonOptions(options =>
    {
        options.JsonSerializerOptions.PropertyNamingPolicy = null;
    });
```

The defaults follow [CSharpier](https://csharpier.com/docs/Configuration) and [Oxfmt](https://oxc.rs/docs/guide/usage/formatter/config-file-reference). Output can differ. The C# and Razor printers use Tree-sitter, XML uses roxmltree, YAML uses pretty_yaml and saphyr-parser, and the web printers use dprint, Malva and markup_fmt. See the [extension list](src/lib.rs) and [editor setup](editors/README.md).

### Inline JS, CSS and JSON

In `.razor` and `.cshtml` files, Indentforge formats these like standalone files, at the depth of the markup around them:

- `<script>` with JavaScript, modules, JSON, JSON-LD, import maps and speculation rules
- `<style>`
- `style="..."` attributes, and events such as `onclick="..."`. Only their whitespace changes. A long `style` gets one declaration per line.

Razor inside them stays exactly as written: `@Model.Id`, `@(...)`, `@if` blocks, `@* *@` comments and escapes such as `@@media`. Strings that contain Razor keep their quotes. Razor can print anything, so Indentforge never adds a semicolon or comma next to it in JavaScript.

These stay as they are:

- Code with syntax errors, and code where Razor stands for something that no name could, such as half a statement
- The contents of `@if`, `@foreach` and `@{ }` blocks inside a script or style
- Scripts of other types, such as templates or TypeScript, and scripts with both `src` and a body
- `style` and event attributes with a `&` directly before a letter, a digit or `#`, as in `&quot;`, or with comments, template literals or C# over several lines
- Everything inside `<svg>`

## Presets and sorting

Run one command in a project without an existing `.editorconfig`. If you already have one, merge the relevant settings from the linked file. All editors and the CLI read the same file.

| Command | C# and Razor layout |
| --- | --- |
| `indentforge init` | [Default](editorconfig.example) · four spaces, Allman braces, width 100 |
| `indentforge init --preset google` | [Google-inspired](presets/google.editorconfig) · two spaces, same-line braces and `else`, width 100 |
| `indentforge init --preset microsoft` | [ASP.NET Core-inspired](presets/microsoft.editorconfig) · four spaces, Allman braces, explicit newline settings, inherited width |
| `indentforge init --preset openai` | [OpenAI .NET SDK](presets/openai.editorconfig) · Allman and explicit spacing from the SDK’s custom C# section, two spaces for XML |
| `indentforge init --preset anthropic` | [Anthropic C# SDK](presets/anthropic.editorconfig) · Four spaces, CRLF |
| `indentforge init --preset aws-lambda` | [AWS Lambda for .NET](presets/aws-lambda.editorconfig) · Four spaces, Allman, width 140, CRLF |
| `indentforge init --preset unity-graphics` | [Unity Graphics](presets/unity-graphics.editorconfig) · Four spaces, LF |
| `indentforge init --preset jetbrains-fsharp` | [JetBrains ReSharper F# plugin](presets/jetbrains-fsharp.editorconfig) · Two spaces, LF, applies the plugin’s C# settings |
| `indentforge init --preset maui` | [.NET MAUI](presets/maui.editorconfig) · Tabs, Allman |

These starting points cover a subset of [Google’s C# guide](https://google.github.io/styleguide/csharpguide.html) and [Microsoft’s ASP.NET Core settings](https://github.com/dotnet/aspnetcore/blob/main/.editorconfig). Each project preset links to its source in the first line. We extend selected C# layout settings to Razor. These are project examples, with no claim of company-wide rules, naming enforcement or exact vendor output. Check your diff before adopting a preset that changes line endings.

Import and export order is preserved by default. To alphabetize named JS and TS bindings inside braces, add this to `.editorconfig`.

```ini
[*.{js,mjs,cjs,ts,mts,cts}]
indentforge_sort_named_imports_exports = true
```

This changes `import { z, a }` to `import { a, z }` and sorts named exports the same way. Module declarations stay in place to preserve side effects. C# `using` and Razor `@using` directives retain their order.

## EditorConfig

No configuration is required. The nearest matching settings win, including nested sections and globs. A CLI width overrides `max_line_length`.

```ini
root = true

[*]
max_line_length = 100
indent_style = space
indent_size = 2
insert_final_newline = true

[*.{cs,csx,razor,cshtml}]
indent_size = 4
csharp_new_line_before_open_brace = all

[*.{razor,cshtml}]
indentforge_wrap_attributes = true
```

All languages read `indent_style`, `indent_size`, `tab_width`, `end_of_line`, `charset` (UTF-8 BOM handling), `insert_final_newline` and `max_line_length` (10–1000000, or `off` for a high limit). JS, TS, CSS and SCSS, also inside HTML and Razor, read `quote_type = single`.

C# and Razor follow these [.NET formatting options](https://learn.microsoft.com/en-us/dotnet/fundamentals/code-analysis/style-rules/csharp-formatting-options):

| Option | Values |
| --- | --- |
| `csharp_new_line_before_open_brace` | `all`, `none` or a list such as `types, methods` |
| `csharp_new_line_before_else`, `_catch`, `_finally` | `true`, `false` |
| `csharp_indent_switch_labels`, `csharp_indent_case_contents`, `csharp_indent_case_contents_when_block` | `true`, `false` |
| `csharp_indent_labels` | `one_less_than_current`, `flush_left`, `no_change` |
| `csharp_space_between_parentheses` | a list of `control_flow_statements`, `expressions`, `type_casts` |
| `csharp_space_around_binary_operators` | `before_and_after`, `none` |
| the other `csharp_space_*` options | `true`, `false` |
| `dotnet_style_operator_placement_when_wrapping` | `beginning_of_line`, `end_of_line` |

A severity (`none:silent`) or a comment (`none # why`) after the value is fine.

These have no effect:

- `csharp_preserve_single_line_statements`, `csharp_preserve_single_line_blocks`, `csharp_new_line_before_members_in_*` and `csharp_new_line_between_query_expression_clauses`. The line width decides where such code breaks.
- `csharp_indent_block_contents` and `csharp_indent_braces`. Block contents are always indented, braces never are.
- `ignore` for `csharp_space_around_declaration_statements` and `csharp_space_around_binary_operators`. Extra spaces are always removed.
- `dotnet_sort_system_directives_first`, `dotnet_separate_import_directive_groups` and all code style and naming rules. Indentforge never reorders or rewrites code. Use `dotnet format style` for these.

`case 1: {` on one line needs a brace list without `control_blocks` and `csharp_indent_case_contents_when_block = false`.

## Limits

Under a directory containing `.template.config/template.json`, Indentforge handles conditional JSON and retries failed Razor templates branch by branch. It supports up to six distinct conditions (64 combinations) and keeps shared lines when the layouts disagree. Double-escaped JSON template blocks stay intact. It does not evaluate arbitrary .NET template logic.

The CLI assumes no project-defined C# symbols. If parsing fails, it can preserve a simple `#if SYMBOL` block with no alternative branch or local `#define`. Compile with your actual build flags to validate that code.

Use `--verbose` to see which empty or command-argument `.config` files and `.Encoded.html` test snapshots with `HtmlEncode[[...]]` markers were preserved.

This is an early release. Unsupported or incomplete syntax can fail formatting. Interpolated strings and conditional compilation sections can retain their original layout. Razor files with `@preservewhitespace true` skip layout changes. Check rendered pages where whitespace matters. Editor buffers use UTF-8. Disk files can also use BOM-marked UTF-16 in either byte order. The CLI preserves that encoding on write. JSON files accept comments and trailing commas. Some mixed Razor constructs retain their internal formatting, such as `<text>` blocks whose content shares a line with the tags. See the [remaining project test failures](benchmarks/remaining.md). XML DTDs are unsupported. Atomic replacements preserve file permissions, but can change ownership and extended metadata.

## Versions and layout changes

A formatter update should never surprise you with a large diff. Indentforge follows these rules from 0.3.0 on.

- **Patch releases**, such as 0.3.1, never change the layout of files that are already formatted. The only exception is a fix for output that was broken.
- **Minor releases**, such as 0.4.0, may change the layout. The release notes show each change with an example.
- **From 1.0 on**, the layout changes at most once a year.

Pin the version in your project so that every developer, editor and pipeline gives the same result.

### 0.4.0 (not released yet)

**Razor:** long `@(...)` expressions and C# in attributes wrap like other C#. `@code` blocks with markup inside, such as templates and `RenderTreeBuilder` methods, are now formatted. Before, one `@<p>` left the whole block as it was. Elements inside loose text are indented from their own line.

```diff
-<Grid
-    Items="@(items.Where(x => x.IsOpen && x.Total > minimum).OrderByDescending(x => x.Total).Select(x => x.Name))" />
-@code {
-RenderFragment<Item> Row=item=>@<div>
-   <b>@item.Name</b></div>;
+<Grid
+    Items="@(items
+        .Where(x => x.IsOpen && x.Total > minimum)
+        .OrderByDescending(x => x.Total)
+        .Select(x => x.Name))" />
+@code
+{
+    RenderFragment<Item> Row = item => @<div>
+        <b>@item.Name</b>
+    </div>;
 }
```

**Ternaries:** a chain that is too long breaks at every step, and a condition on several lines no longer shares its last line with the results. Ternaries that fit stay on one line.

```diff
 var label = connection.IsLoading
     ? "Loading the data"
     : connection.HasError
         ? "Something failed"
-        : connection.IsReady ? "Ready to go" : "Idle";
+        : connection.IsReady
+            ? "Ready to go"
+            : "Idle";
```

**Braces:** patterns in `switch` arms and collection entries after a comment stay on one line if they fit.

```diff
-    {
-        Total: > 1000,
-        Customer.IsActive: true
-    } => 0.2m,
+    { Total: > 1000, Customer.IsActive: true } => 0.2m,
```

**Conditions:** operators in parentheses line up with the first operand. In call arguments they keep the extra level.

```diff
 if (
     order.Customer is { IsActive: true } customer
-        && customer.Orders.Count > 10
-        && !order.IsBlocked
+    && customer.Orders.Count > 10
+    && !order.IsBlocked
 )
```

**Inline JS and CSS:** scripts and styles that contain Razor are now formatted, and so are JSON scripts, `style` attributes and events such as `onclick`. See [what is covered](#inline-js-css-and-json).

```diff
 <script>
-  const cart={id:@Model.Id,name:'@Model.Name'};
-  @Html.Raw(Model.Setup)
+    const cart = { id: @Model.Id, name: '@Model.Name' };
+    @Html.Raw(Model.Setup)
 </script>
-<div style="color:red;width:@(width)%" onclick="open( 1,2 )"></div>
+<div style="color: red; width: @(width)%" onclick="open(1, 2)"></div>
```

**Blank lines:** one between two properties stays. Before, Indentforge removed it.

**Labels:** a `goto` label is one level left of the code around it, as in Visual Studio. Before, the statement after it moved one level to the right.

```diff
-    retry:
-        Connect();
+retry:
+    Connect();
```

**Comments in conditions:** operators and calls after a line that ends in `// …` are indented.

```diff
 var size = 1 // Version
-+ token.Length;
+    + token.Length;
```

Smaller fixes: `new int[2,3]` becomes `new int[2, 3]`. Parentheses around `var(...)` in CSS `calc()` stay, because the value can depend on them. A CSS comment before a semicolon stays before it, so tools such as RTLCSS still see it with the right value. SCSS with an unclosed parenthesis is reported as an error. Before, Indentforge could hang.

### 0.3.0

RazorForge is now called Indentforge. When you update from 0.2.0, install `indentforge`, replace `razorforge` with `indentforge` in scripts and editor settings, and rename these in your project. The old names no longer work:

| Old | New |
| --- | --- |
| `.razorforgeignore` | `.indentforgeignore` |
| `razorforge-ignore` comments, also `-start` and `-end` | `indentforge-ignore` |
| `razorforge_*` in `.editorconfig` | `indentforge_*` |

Method chains keep properties with their object and break before each call. A single lambda stays on the line of its call.

```diff
-var names = _db
-    .Orders
+var names = _db.Orders
     .Where(order => order.IsOpen && order.Total > minimumTotal)
     .Select(order => order.Customer.Name)
     .ToList();

-services.Configure(
-    options =>
-    {
-        options.Strict = true;
-    }
-);
+services.Configure(options =>
+{
+    options.Strict = true;
+});
```

Accessors go on their own lines once a property does not fit on one line.

```diff
 public string Name
 {
-    get; set => field = value ?? throw new ArgumentNullException();
+    get;
+    set => field = value ?? throw new ArgumentNullException();
 }
```

Smaller fixes: `new JsonObject { ["name"] = 1 }` gets its missing space, and C# 14 and 15 `extension<T>(` and `union Pet(` lose a stray one.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cargo build --release --locked
node --test editors/vscode/extension.test.js
```

The cache only notices a new version number, not a changed build. Pass `--no-cache` when you try out formatter changes on real files.

The [release workflow](.github/workflows/release.yml) builds the packages for all systems and tests them. [Build the editor extensions yourself](editors/README.md).
