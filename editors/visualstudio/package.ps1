# Usage: package.ps1 BINARIES OUTPUT_DIRECTORY. Needs Visual Studio with the extension workload.
# BINARIES holds windows-x64/indentforge.exe and windows-arm64/indentforge.exe.
param([Parameter(Mandatory)][string]$Binaries, [Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
$version = (Select-String -Path "$PSScriptRoot/../../Cargo.toml" -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$manifest = "$PSScriptRoot/source.extension.vsixmanifest"
$original = [IO.File]::ReadAllText($manifest)
$file = Join-Path (Resolve-Path $Output) "indentforge-visualstudio-$version.vsix"
$msbuild = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -find 'MSBuild\**\Bin\MSBuild.exe' |
    Select-Object -First 1
try {
    [IO.File]::WriteAllText($manifest, $original.Replace('@version@', $version))
    & $msbuild "$PSScriptRoot/Indentforge.csproj" -restore -verbosity:minimal -p:Configuration=Release `
        "-p:Version=$version" "-p:Binaries=$(Resolve-Path $Binaries)" "-p:VsixPath=$file"
    if ($LASTEXITCODE -ne 0) { throw "MSBuild failed with $LASTEXITCODE" }
    if (-not (Test-Path $file)) { throw "MSBuild made no $file" }
} finally {
    [IO.File]::WriteAllText($manifest, $original)
}
Write-Host $file
