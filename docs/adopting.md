# Switch a project to Indentforge

This guide is for teams that already have code, open branches and a pipeline. It needs version 0.3.0 or later.

1. [Try it](#1-try-it)
2. [Pin one version](#2-pin-one-version)
3. [Turn off rules that disagree](#3-turn-off-rules-that-disagree)
4. [Reformat everything once](#4-reformat-everything-once)
5. [Bring open branches along](#5-bring-open-branches-along)
6. [Check pull requests](#6-check-pull-requests)
7. [Format before each commit](#7-format-before-each-commit)
8. [Set up the editors](#8-set-up-the-editors)

At the end there are [answers for a security review](#for-a-security-review).

## 1. Try it

This only shows what would change. It writes nothing.

```sh
dnx Indentforge diff .
```

`dnx` comes with the .NET 10 SDK. [Other ways to install](../README.md#cli-and-ci) work without .NET.

If some files should stay as they are, such as snapshots or generated clients, list them in [`.indentforgeignore`](../REFERENCE.md#ignoring-files).

## 2. Pin one version

Formatters only help if everybody gets the same result. A tool manifest in the repository takes care of that. Skip the first command if you already have one.

```sh
dotnet new tool-manifest
dotnet tool install Indentforge
```

From now on, `dotnet tool restore` installs this exact version on every machine. It needs the .NET 10 SDK or later, also for projects that target an older .NET. Patch updates never change the layout, except for 0.4.2. [The release notes show every change](../REFERENCE.md#versions-and-layout-changes).

## 3. Turn off rules that disagree

A linter that checks whitespace will argue with any formatter that wraps lines. Let Indentforge own the layout and keep your linter for everything else. Add this to `.editorconfig`.

```ini
[*.cs]
# Whitespace, checked by dotnet format and the compiler
dotnet_diagnostic.IDE0055.severity = none

# StyleCop rules about line breaks and spaces
dotnet_diagnostic.SA1009.severity = none
dotnet_diagnostic.SA1111.severity = none
dotnet_diagnostic.SA1118.severity = none
dotnet_diagnostic.SA1127.severity = none
dotnet_diagnostic.SA1128.severity = none
dotnet_diagnostic.SA1413.severity = none
dotnet_diagnostic.SA1513.severity = none
dotnet_diagnostic.SA1516.severity = none
```

These are the StyleCop rules that gave new warnings when we formatted 880 files from Orchard Core and a project that had none before. Indentforge fixes most violations of SA1000, SA1110, SA1116, SA1117, SA1502, SA1505, SA1507, SA1508, SA1509, SA1517 and SA1518 by itself.

Remove `dotnet format whitespace` from scripts and pipelines. `dotnet format style` and `dotnet format analyzers` still work. Run Indentforge after them.

Commit all of this before you go on: the tool manifest, `.editorconfig`, `.indentforgeignore` and the changed scripts. The next step needs a commit that contains nothing but the new layout.

## 4. Reformat everything once

Put the new layout into a commit of its own. `git status` should show no changes before you start.

```sh
dotnet indentforge format .
git commit -am "Format the code with Indentforge"
```

`git blame` would now show this commit on most lines. Tell Git to look past it.

```sh
echo "# Format the code with Indentforge" >> .git-blame-ignore-revs
git rev-parse HEAD >> .git-blame-ignore-revs
git add .git-blame-ignore-revs && git commit -m "Hide the reformatting in git blame"
```

GitHub reads that file by itself. In GitLab, choose **Ignore specific revisions** in the blame view. Azure Repos does not support it on its website. On your own machine, turn it on once per clone.

```sh
git config blame.ignoreRevsFile .git-blame-ignore-revs
```

If you check out a commit from before the file existed, `git blame` stops with an error. `git blame --ignore-revs-file= FILE` still works there.

**Merge this pull request without squashing or rebasing.** Both create a new commit, and the file would point at one that no longer exists. If your team has to squash, use three pull requests: the setup from steps 2 and 3, then only the new layout, then `.git-blame-ignore-revs` with the hash of the squashed layout commit.

## 5. Bring open branches along

Merging the reformatting into an older branch would give conflicts almost everywhere. These steps avoid that. `FORMAT` is the hash of the layout commit. You find it in `.git-blame-ignore-revs` on the main branch.

First take over everything from before the reformatting. If there are conflicts, solve and commit them before you go on.

```sh
git fetch
FORMAT=put-the-hash-here
git merge $FORMAT~1
```

Then make the same layout change on your branch, tell Git that you already have it, and take over the rest.

```sh
dotnet tool restore
dotnet indentforge format .
git commit -a --allow-empty -m "Format the code with Indentforge"
git merge -s ours $FORMAT
git merge origin/main
```

Only the first and the last merge can have conflicts, and only where two people really changed the same code. Do not rebase the branch afterwards, because that brings the conflicts back.

## 6. Check pull requests

`indentforge check` exits with 0 if everything is formatted, 1 if files need formatting and 2 on errors. With `--output-format` it also marks the files in the pull request. It needs no build. MudBlazor, with about 3,600 files, takes around one second on a developer machine.

### GitHub Actions

```yaml
name: Format
on: pull_request
jobs:
  format:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: actions/setup-dotnet@v6
        with:
          dotnet-version: 10.0.x
      - run: dotnet tool restore
      - run: dotnet indentforge check . --output-format github
```

### Azure Pipelines

```yaml
trigger: none
pool:
  vmImage: ubuntu-latest
steps:
  - task: UseDotNet@2
    inputs:
      version: 10.0.x
  - script: dotnet tool restore
    displayName: Install Indentforge
  - script: dotnet indentforge check . --output-format azure
    displayName: Check formatting
```

For repositories in Azure Repos, add the pipeline as a [build validation](https://learn.microsoft.com/en-us/azure/devops/repos/git/branch-policies#build-validation) policy on the main branch.

### GitLab

```yaml
format:
  image: mcr.microsoft.com/dotnet/sdk:10.0
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
    - if: $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH # GitLab compares with this report
  script:
    - dotnet tool restore
    - dotnet indentforge check . --output-format gitlab > format.json
  artifacts:
    when: always
    reports:
      codequality: format.json
```

GitLab lists the files in the merge request as a [Code Quality](https://docs.gitlab.com/ci/testing/code_quality/) report.

### Any other system

Use the exit code. The default output is one path per line.

## 7. Format before each commit

This is optional. [Husky.Net](https://alirezanet.github.io/Husky.Net/) formats the staged files when somebody commits.

```sh
dotnet tool install Husky
dotnet husky install
dotnet husky add pre-commit -c "dotnet husky run --group pre-commit"
```

Replace `.husky/task-runner.json` with this.

```json
{
  "tasks": [
    {
      "name": "Indentforge",
      "group": "pre-commit",
      "command": "dotnet",
      "args": ["indentforge", "format", "${staged}"],
      "include": ["**/*.cs", "**/*.razor", "**/*.cshtml", "**/*.csproj"]
    }
  ]
}
```

Add other file types that you edit, such as `**/*.json` or `**/*.css`. The pipeline checks all [supported files](../README.md#why-indentforge). Commit `.husky/` and the tool manifest. Everybody else runs `dotnet tool restore` and `dotnet husky install` once.

## 8. Set up the editors

There are [setups for Visual Studio, Rider, VS Code, Neovim and others](../editors/README.md). They read the same `.editorconfig`. Use the same version as in the tool manifest.

## For a security review

- **License:** [MIT](../LICENSE). Each package contains the licenses of the libraries inside it.
- **What it does on a machine, and how to report a problem:** [SECURITY.md](../SECURITY.md). In short, no network access, no telemetry and no build.
- **Component list:** each release has an SBOM in CycloneDX format, `indentforge.cdx.json`.
- **Origin:** GitHub builds every file in public and signs a record of it. Check a download with the [GitHub CLI](https://cli.github.com/).

  ```sh
  gh attestation verify indentforge-0.3.0-windows-x64.zip --repo ReynkeDeVos/indentforge
  ```

- **Without internet access:** copy the `Indentforge` packages from NuGet to your own feed. You need the package named `Indentforge` and the one for each platform, such as `Indentforge.win-x64`.
