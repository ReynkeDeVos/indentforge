# Indentforge

One formatter for C#, Razor, Blazor, MSBuild and web files. Long calls, LINQ chains and component attributes wrap the same way in `.cs` and `.razor` files. The formatter is included, so there is nothing else to install.

## Format on save

Add this to your user settings, or to `.vscode/settings.json` to share it with your team.

```json
{
  "[csharp][razor][aspnetcorerazor]": {
    "editor.defaultFormatter": "indentforge.indentforge",
    "editor.formatOnSave": true
  }
}
```

To format one file, run **Format Document With… → Indentforge**.

If a file has a syntax error, it stays as it is and the status bar shows the reason.

## Same result everywhere

[Visual Studio, Rider, Neovim](https://github.com/ReynkeDeVos/indentforge#set-up-your-editor) and [CI](https://github.com/ReynkeDeVos/indentforge#cli-and-ci) run the same program and read the same `.editorconfig`. Use the same version in all of them.

## Good to know

- It formats C#, Razor, .NET project files, XML, HTML, CSS, SCSS, JavaScript, TypeScript, JSON and YAML.
- It works with or without Microsoft's C# extension.
- Untitled files need a name first.
- It runs on your machine and sends nothing anywhere.

[Documentation](https://github.com/ReynkeDeVos/indentforge#readme) · [Report a problem](https://github.com/ReynkeDeVos/indentforge/issues)
