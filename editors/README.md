# Indentforge in your editor

The [quick installs](../README.md#set-up-your-editor) include the formatter. Use the instructions below for custom paths, existing configs or local builds.

Save-time fixes cover formatting, including spacing, indentation and wrapping. Use your language server for semantic code actions. Since 0.1.6, editor buffers and file watchers respect `.indentforgeignore`.

## Visual Studio

Needs Visual Studio 18.11 (the latest LTS) or newer, on x64 or Arm64. Close Visual Studio and open the VSIX to install it. It contains the formatter.

- **Format on save:** turn on **Tools → Options → Indentforge → General → Format on save**. It is off at first and applies to all your solutions.
- **Format now:** **Edit → Format with Indentforge**, or right-click in the editor. Assign a shortcut to `Edit.FormatWithIndentforge` under **Tools → Options → Environment → Keyboard**.

Only lines that differ are replaced, so the caret and breakpoints stay where they are. If a file has a syntax error, it is saved as it is and the status bar shows the reason. Turn off a code cleanup profile that formats on save, otherwise both change the file.

To build the extension on Windows, install the **Visual Studio extension development** workload. `BINARIES` is a folder with `windows-x64/indentforge.exe` and `windows-arm64/indentforge.exe`.

```powershell
editors/visualstudio/package.ps1 BINARIES OUTPUT_DIRECTORY
```

## VS Code

Install the VSIX for the workspace host via **Extensions → … → Install from VSIX…**. It includes the native executable. No CLI installation or path setting is needed. In a saved file, choose **Format Document With… → Indentforge**. The extension sends the current buffer, including unsaved edits, to the bundled executable. It leaves the document alone on failure, cancellation or concurrent edits.

See the [format-on-save example](vscode/README.md). VS Code chooses a default formatter by language, so enable it only for languages you want. The extension itself matches [file paths](https://code.visualstudio.com/api/references/document-selector). The built-in Razor mode uses `razor`. Microsoft’s [C# extension](https://github.com/dotnet/vscode-csharp/blob/main/package.json) calls both Razor extensions `aspnetcorerazor`. VS Code's [XML language](https://github.com/microsoft/vscode/blob/main/extensions/xml/package.json) covers most MSBuild files. For files classified as plain text, add a specific file association such as `"files.associations": { "*.resx": "xml" }`. Avoid assigning a default formatter for all plain text.

To build a [platform-specific VSIX](https://code.visualstudio.com/api/working-with-extensions/publishing-extension#platformspecific-extensions), use Node.js. This makes the one for Linux x64. Other platforms work the same way, with the folder names from [package.js](vscode/package.js).

```sh
cargo build --release --locked
mkdir -p target/bin/linux-x64
cp target/release/indentforge target/bin/linux-x64/
node --test editors/vscode/extension.test.js
node editors/vscode/package.js target/bin target
```

The last command runs VSCE locally and writes a file such as `target/indentforge-0.4.2-linux-x64.vsix`. It never publishes the package.

## Manual CLI installation

From the repository root on Linux or macOS, with `~/.local/bin` on your PATH, run the following. Omit the build if you already have the matching release binary.

```sh
cargo build --locked --release
mkdir -p ~/.local/bin
install -m 755 target/release/indentforge editors/helix/indentforge-helix ~/.local/bin/
indentforge --version
```

On Windows use `cargo install --locked --path .` for the CLI. If your GUI editor doesn't inherit the terminal PATH, use an absolute path for the executable. The VS Code extension always uses its bundled version.

## LazyVim

Copy [indentforge.lua](lazyvim/indentforge.lua) into `~/.config/nvim/lua/plugins/` and restart. Use `<leader>cf` or save with autoformat enabled. The [LazyVim integration](https://www.lazyvim.org/plugins/formatting) lets LazyVim control formatting and selects Indentforge for matching files, including web files. Remove language names in the snippet if you already use another formatter for those languages. Use this file alone, without the standalone Neovim setup.

If you disabled automatic formatting globally, use `:lua vim.b.autoformat = true` in the current buffer, then save. For all buffers, set `vim.g.autoformat = true` in `lua/config/options.lua`. This also enables other formatters registered with LazyVim.

## Zed

Zed includes [YAML support](https://zed.dev/docs/languages/yaml). Enable the C#, HTML and XML language extensions you use. Merge [settings.json](zed/settings.json) into the project's `.zed/settings.json` or your user settings. Zed runs the [external formatter](https://zed.dev/docs/configuring-languages) on save with the real buffer path. The example uses the language names from Zed's [C# extension](https://github.com/zed-extensions/csharp) and associates Razor files with HTML for highlighting. Indentforge selects the Razor parser by extension. If you have a separate Razor language, move the HTML formatter entry to that language and remove the HTML association for Razor files.

## Neovim

For Neovim 0.10+, copy [indentforge.lua](neovim/indentforge.lua) into `~/.config/nvim/plugin/` and restart. It formats on save and adds `:Indentforge`. Use only one setup per editor.

### Conform alternative

Install [conform.nvim](https://github.com/stevearc/conform.nvim) and load [conform.lua](neovim/conform.lua) after the plugin loads. For example, copy it to `~/.config/nvim/lua/indentforge.lua` and call `require("indentforge")`. If you already call `conform.setup`, merge the options into that call and avoid running two formatters on the same files.

The [custom formatter](https://github.com/stevearc/conform.nvim/blob/master/doc/conform.txt) passes `$FILENAME` as one argument and formats on save. It checks extensions so it also works for files without a recognized [Neovim filetype](https://github.com/neovim/neovim/blob/master/runtime/lua/vim/filetype.lua). Use `:ConformInfo` to check availability.

## Helix

[Helix still describes its plugin system as unavailable](https://helix-editor.com/). Its [built-in external formatter](https://docs.helix-editor.com/languages.html) supports stdin, `:format` and format on save. Tested with Helix 25.07.1 on Linux.

1. Put the executable [indentforge-helix](helix/indentforge-helix) on PATH alongside `indentforge`. This helper needs a POSIX shell.
2. Merge the desired entries from [languages.toml](helix/languages.toml) into `~/.config/helix/languages.toml` or the project's `.helix/languages.toml`. Merge existing entries by name.
3. Restart Helix and run `hx --health razor` to check the helper.

The [built-in language list](https://github.com/helix-editor/helix/blob/25.07.1/languages.toml) uses `c-sharp` for C#. The sample adds Razor and .NET XML associations. The helper combines the basename of [`%{buffer_name}`](https://docs.helix-editor.com/command-line.html) with the [formatter's working directory](https://github.com/helix-editor/helix/blob/25.07.1/helix-view/src/document.rs#L826-L840) so nested paths work. A configured formatter takes precedence over LSP formatting for the whole language. Unsupported suffixes such as `.svg` pass through unchanged.

## IntelliJ IDEA and Rider

The plugin needs a 2026.3 IDE or newer and contains the formatter for Windows, macOS and Linux, on x64 and Arm64. Install the ZIP with **Settings → Plugins → ⚙ → Install Plugin from Disk…**.

- **Format on save:** turn on **Settings → Tools → Actions on Save → Format with Indentforge**. The setting applies to the current project.
- **Format now:** **Tools → Format with Indentforge**. In IntelliJ IDEA, **Reformat Code** uses Indentforge too.

Turn off **Reformat and Cleanup Code** (Rider) or **Reformat code** (IntelliJ IDEA) in the same list, otherwise both change the file.

To build the plugin, use JDK 25 and an installed IDE. `BINARIES` is a folder such as `target/bin` from the VS Code section.

```sh
editors/jetbrains/package.sh /path/to/ide BINARIES OUTPUT_DIRECTORY
editors/jetbrains/test/run.sh /path/to/intellij-idea OUTPUT_DIRECTORY/indentforge-jetbrains-0.4.2.zip
```

The second command saves real files in an IntelliJ IDEA without a window. Rider needs a license for that.

### File Watchers alternative

If you cannot install plugins from disk, use the standalone CLI. With it on PATH, enable the File Watchers plugin. Open **Settings → Tools → File Watchers → [Import](https://www.jetbrains.com/help/rider/Settings_Tools_File_Watchers.html)** and select [indentforge.xml](jetbrains/indentforge.xml). It includes project watchers for C#, Razor and CSHTML. Enable the watchers you need. If the IDE groups both Razor extensions into the same file type, keep only one Razor watcher. Turn off overlapping cleanup or reformat-on-save actions. The watchers use the saved file on disk and ignore externally triggered changes.

### Manual formatting for any supported file

Use an [IntelliJ IDEA external tool](https://www.jetbrains.com/help/idea/configuring-third-party-tools.html) or a [Rider external tool](https://www.jetbrains.com/help/rider/Configuring_Third-Party_Tools.html). In **Settings → Tools → External Tools**, add a local tool with these values.

| Field | Value |
| --- | --- |
| Name | Indentforge |
| Program | Absolute path to the release executable |
| Arguments | `--write "$FilePath$"` |
| Working directory | `$FileDir$` |
| [Synchronize files after execution](https://www.jetbrains.com/help/idea/settings-tools-external-tools.html) | Enabled |

Save the current file first. Run **Tools → External Tools → Indentforge** or assign the action a shortcut under **Settings → Keymap → External Tools**. This action rewrites the saved file on disk.

## Other editors

For a buffer formatter, run `indentforge --stdin-filepath <absolute-file-path>` with the full document on stdin. Pass the filename as one argument. Apply stdout only on exit code zero and display stderr on failure. Use `indentforge --write <path>` only for saved files.
