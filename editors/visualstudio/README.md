# Indentforge

One formatter for C#, Razor, Blazor, MSBuild and web files. Long calls, LINQ chains and component attributes wrap the same way in `.cs` and `.razor` files. The formatter is included, so there is nothing else to install.

## Format on save

Turn on **Tools → Options → Indentforge → General → Format on save**. It applies to all your solutions.

To format one file, run **Edit → Format with Indentforge** or right-click in the editor. For a shortcut, search for `Edit.FormatWithIndentforge` under **Tools → Options → Environment → Keyboard**.

If a file has a syntax error, it is saved as it is and the status bar shows the reason.

## Same result everywhere

[Rider, VS Code, Neovim](https://github.com/ReynkeDeVos/indentforge#set-up-your-editor) and [CI](https://github.com/ReynkeDeVos/indentforge#cli-and-ci) run the same program and read the same `.editorconfig`. Use the same version in all of them.

## Good to know

- It formats C#, Razor, .NET project files, XML, HTML, CSS, SCSS, JavaScript, TypeScript, JSON and YAML.
- It needs Visual Studio 18.11 or newer, on x64 or Arm64.
- Turn off a code cleanup profile that runs on save, otherwise both change the file.
- It runs on your machine and sends nothing anywhere.

[Documentation](https://github.com/ReynkeDeVos/indentforge#readme) · [Report a problem](https://github.com/ReynkeDeVos/indentforge/issues)
