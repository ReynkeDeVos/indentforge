"""Turn release binaries into archives, NuGet packages and checksums.

Usage: python3 packaging/package.py DIR

DIR/bin/<platform>/ holds one indentforge executable per platform, DIR/indentforge-NOTICES.txt the
licenses of its dependencies and DIR/indentforge.cdx.json the list of components. Everything to
publish is written to DIR/release.
"""

import gzip
import hashlib
import io
import os
import subprocess
import sys
import tarfile
import time
import tomllib
import zipfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from xml.sax.saxutils import escape

ROOT = Path(__file__).resolve().parent.parent
# Release name -> .NET runtime identifier.
PLATFORMS = {
    "linux-x64": "linux-x64",
    "linux-arm64": "linux-arm64",
    "macos-x64": "osx-x64",
    "macos-arm64": "osx-arm64",
    "windows-x64": "win-x64",
    "windows-arm64": "win-arm64",
}


def git(*args):
    return subprocess.check_output(["git", "-C", ROOT, *args], text=True).strip()


# The commit date keeps repeated builds identical.
TIME = int(git("log", "-1", "--format=%ct"))
COMMIT = git("rev-parse", "HEAD")
CARGO = tomllib.loads((ROOT / "Cargo.toml").read_text())["package"]
VERSION = CARGO["version"]


def write_zip(path, files):
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data, mode in files:
            info = zipfile.ZipInfo(name, time.gmtime(TIME)[:6])
            info.compress_type = zipfile.ZIP_DEFLATED
            info.create_system = 3
            info.external_attr = (0o100000 | mode) << 16
            archive.writestr(info, data)


def write_tar(path, files):
    # tarfile's own "w:gz" would write the current time into the file.
    with (
        open(path, "wb") as file,
        gzip.GzipFile("", "wb", 9, file, TIME) as compressed,
        tarfile.open(fileobj=compressed, mode="w") as archive,
    ):
        for name, data, mode in files:
            info = tarfile.TarInfo(name)
            info.size, info.mode, info.mtime = len(data), mode, TIME
            archive.addfile(info, io.BytesIO(data))


def write_nuget(path, identifier, kind, settings, files):
    """The layout `dotnet pack` produces for a tool with one native executable per platform.

    `dotnet pack` itself can only pack .NET projects.
    """
    nuspec = f"""<?xml version="1.0" encoding="utf-8"?>
<package xmlns="http://schemas.microsoft.com/packaging/2012/06/nuspec.xsd">
  <metadata>
    <id>{identifier}</id>
    <version>{VERSION}</version>
    <authors>ReynkeDeVos</authors>
    <license type="expression">{CARGO["license"]}</license>
    <licenseUrl>https://licenses.nuget.org/{CARGO["license"]}</licenseUrl>
    <icon>icon.png</icon>
    <readme>README.md</readme>
    <projectUrl>{CARGO["repository"]}</projectUrl>
    <description>{escape(CARGO["description"])}</description>
    <releaseNotes>{CARGO["repository"]}/releases/tag/v{VERSION}</releaseNotes>
    <tags>csharp razor blazor formatter format dotnet-tool</tags>
    <packageTypes>
      <packageType name="{kind}" />
    </packageTypes>
    <repository type="git" url="{CARGO["repository"]}" commit="{COMMIT}" />
  </metadata>
</package>
"""
    relationships = f"""<?xml version="1.0" encoding="utf-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Type="http://schemas.microsoft.com/packaging/2010/07/manifest" Target="/{identifier}.nuspec" Id="R1" />
</Relationships>
"""
    files = [
        (f"{identifier}.nuspec", nuspec.encode(), 0o644),
        ("icon.png", (ROOT / "docs/icon.png").read_bytes(), 0o644),
        ("README.md", (ROOT / "packaging/nuget.md").read_bytes(), 0o644),
        (f"{settings[0]}/DotnetToolSettings.xml", settings[1].encode(), 0o644),
        *files,
    ]
    extensions = sorted({Path(name).suffix[1:] for name, _, _ in files} - {""})
    parts = [name for name, _, _ in files if not Path(name).suffix]
    types = "".join(
        [f'  <Default Extension="{e}" ContentType="application/octet" />\n' for e in extensions]
        + [f'  <Override PartName="/{p}" ContentType="application/octet" />\n' for p in parts]
    )
    content_types = f"""<?xml version="1.0" encoding="utf-8"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">
  <Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml" />
{types}</Types>
"""
    write_zip(
        path,
        [
            ("_rels/.rels", relationships.encode(), 0o644),
            ("[Content_Types].xml", content_types.encode(), 0o644),
            *files,
        ],
    )


def tool_settings(body):
    return f"""<?xml version="1.0" encoding="utf-8"?>
<DotNetCliTool Version="2">
{body}
</DotNetCliTool>
"""


def main():
    directory = Path(sys.argv[1]).resolve()
    out = directory / "release"
    out.mkdir(exist_ok=True)
    notices = ("indentforge-NOTICES.txt", (directory / "indentforge-NOTICES.txt").read_bytes(), 0o644)
    legal = [notices, ("LICENSE", (ROOT / "LICENSE").read_bytes(), 0o644)]
    editors = [
        (name, (ROOT / name).read_bytes(), 0o755 if os.access(ROOT / name, os.X_OK) else 0o644)
        for name in git(
            "ls-files", "editors/helix", "editors/lazyvim", "editors/neovim", "editors/zed"
        ).splitlines()
    ]

    def package(platform, rid):
        windows = platform.startswith("windows")
        binary = "indentforge.exe" if windows else "indentforge"
        data = (directory / "bin" / platform / binary).read_bytes()
        name = f"indentforge-{VERSION}-{platform}"
        files = [(binary, data, 0o755), *legal, *editors]
        if windows:
            write_zip(out / f"{name}.zip", files)
        else:
            write_tar(out / f"{name}.tar.gz", files)
        # `dotnet pack` uses "any" here, but then the SDK insists on an x64 launcher on Arm64.
        tools = f"tools/net10.0/{rid}"
        command = f'<Command Name="indentforge" EntryPoint="{binary}" Runner="executable" />'
        write_nuget(
            out / f"Indentforge.{rid}.{VERSION}.nupkg",
            f"Indentforge.{rid}",
            "DotnetToolRidPackage",
            (tools, tool_settings(f"  <Commands>\n    {command}\n  </Commands>")),
            [(f"{tools}/{binary}", data, 0o755), *legal],
        )

    with ThreadPoolExecutor() as pool:
        list(pool.map(package, PLATFORMS.keys(), PLATFORMS.values()))

    packages = "\n".join(
        f'    <RuntimeIdentifierPackage RuntimeIdentifier="{rid}" Id="Indentforge.{rid}" />'
        for rid in PLATFORMS.values()
    )
    write_nuget(
        out / f"Indentforge.{VERSION}.nupkg",
        "Indentforge",
        "DotnetTool",
        (
            "tools/any/any",
            tool_settings(
                '  <Commands>\n    <Command Name="indentforge" />\n  </Commands>\n'
                f"  <RuntimeIdentifierPackages>\n{packages}\n  </RuntimeIdentifierPackages>"
            ),
        ),
        legal,
    )

    sbom = "indentforge.cdx.json"
    (out / sbom).write_bytes((directory / sbom).read_bytes())
    sums = "".join(
        f"{hashlib.sha256(path.read_bytes()).hexdigest()}  {path.name}\n"
        for path in sorted(out.iterdir())
        if path.name != "SHA256SUMS"
    )
    (out / "SHA256SUMS").write_text(sums)


if __name__ == "__main__":
    main()
