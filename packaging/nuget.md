# Indentforge

One formatter for C#, Razor, Blazor, MSBuild and web files. It is a native program, so it starts in milliseconds and needs no solution or build.

```sh
dotnet tool install --global Indentforge
indentforge diff .     # preview changes
indentforge format .   # apply them
indentforge check .    # exits 0 if clean, 1 for changes, 2 on error
```

To pin one version for everybody on a team, add it to the repository's tool manifest.

```sh
dotnet new tool-manifest
dotnet tool install Indentforge
dotnet indentforge check .
```

Installing needs the .NET 10 SDK or later. Windows, Linux and macOS are supported on x64 and Arm64. On older SDKs, use the [downloads](https://github.com/ReynkeDeVos/indentforge/releases).

[Documentation](https://github.com/ReynkeDeVos/indentforge#readme) · [Editor setup](https://github.com/ReynkeDeVos/indentforge/blob/main/editors/README.md) · [Report a problem](https://github.com/ReynkeDeVos/indentforge/issues)
