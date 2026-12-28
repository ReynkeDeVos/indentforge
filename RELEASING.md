# Releasing

## Every release

1. In a pull request, set the new version in `Cargo.toml`, `Cargo.lock`, `install.sh`, `editors/vscode/package.json`, `README.md` and `editors/README.md`. Add layout changes to [REFERENCE.md](REFERENCE.md#versions-and-layout-changes).
2. Merge it, then tag that commit: `git tag v0.3.0 && git push origin v0.3.0`.
3. The [release workflow](.github/workflows/release.yml) builds and tests everything and creates a draft release. Read the notes and publish it.
4. The [publish workflow](.github/workflows/publish.yml) sends it to the sites that are set up below. It skips prereleases.
5. Run `packaging/formula.sh 0.3.0` and merge the change to the Homebrew formula.

A version on NuGet or a marketplace can never be replaced, only hidden. If something is wrong, release a new version.

## Set up the sites once

Each site needs an account that only a person can create. After that, GitHub proves who it is by itself, and no password is stored. JetBrains is the exception and needs a token.

Open VSX and JetBrains want the first version by hand, with the files from the GitHub release. When a site is ready, add its name to the repository variable `PUBLISH`, separated by spaces:

```sh
gh variable set PUBLISH --body "nuget vscode open-vsx visual-studio jetbrains"
```

Where a site asks for the GitHub repository, enter owner `ReynkeDeVos`, repository `indentforge`, workflow `publish.yml` and no environment.

| Site | Name in `PUBLISH` | Setup |
| --- | --- | --- |
| [NuGet](https://www.nuget.org) | `nuget` | Sign in, open **Trusted Publishing** in the user menu and add the repository. Set `gh variable set NUGET_USER --body YOUR_PROFILE_NAME`. If NuGet refuses the first version, upload all `.nupkg` files by hand, `Indentforge.0.3.0.nupkg` last. |
| [VS Code Marketplace](https://marketplace.visualstudio.com/manage) | `vscode` | Create the publisher `indentforge` and add the repository under **Trusted Publishing**. The workflow sends the first version too, because the website cannot take one version for several systems. |
| [Visual Studio Marketplace](https://marketplace.visualstudio.com/manage) | `visual-studio` | Same publisher, same policy. If the workflow cannot create the first version, upload `indentforge-visualstudio-*.vsix` by hand, with the internal name `Indentforge` and the text from [README.md](editors/visualstudio/README.md). |
| [Open VSX](https://open-vsx.org) | `open-vsx` | [Create an Eclipse account and sign the agreement](https://github.com/eclipse-openvsx/openvsx/wiki/Publishing-Extensions). Create the namespace `indentforge` and publish the first version with a token. [Claim the namespace](https://github.com/eclipse-openvsx/openvsx/wiki/Namespace-Access), then add the repository under **Settings → Trusted Publishers** and delete the token. |
| [JetBrains Marketplace](https://plugins.jetbrains.com) | `jetbrains` | Create a vendor profile and upload `indentforge-jetbrains-*.zip`. JetBrains reviews it. Then create a token under **My Tokens** and run `gh secret set JETBRAINS_TOKEN`. |

If another publisher already owns the name `indentforge`, change `publisher` in `editors/vscode/package.json` and `editors/visualstudio/publish.json`, and `editor.defaultFormatter` in `editors/vscode/README.md`.

## Sign the Windows files

Without a signature, Windows SmartScreen can warn about a downloaded `indentforge.exe`, and some companies block it. [Azure Artifact Signing](https://learn.microsoft.com/azure/artifact-signing/) costs about $10 a month and checks your identity first.

1. Create the signing account and a **Public Trust** certificate profile.
2. Let GitHub sign in to Azure [without a password](https://learn.microsoft.com/azure/developer/github/connect-from-azure-openid-connect) and give that identity the role **Artifact Signing Certificate Profile Signer**.
3. Set the repository variables `SIGNING_ACCOUNT`, `SIGNING_PROFILE` and `SIGNING_ENDPOINT`, and the secrets `AZURE_CLIENT_ID`, `AZURE_TENANT_ID` and `AZURE_SUBSCRIPTION_ID`.

From then on the release workflow signs the files and stops if a signature is missing.
