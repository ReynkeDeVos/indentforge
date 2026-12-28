# Usage: test.ps1 VSIX. Installs the extension into the newest Visual Studio, then edits and saves real files in it.
param([Parameter(Mandatory)][string]$Vsix)
$ErrorActionPreference = 'Stop'
$vs = & "${env:ProgramFiles(x86)}\Microsoft Visual Studio\Installer\vswhere.exe" -latest -format json | ConvertFrom-Json
$major = $vs.installationVersion.Split('.')[0]
Write-Host "$($vs.displayName) $($vs.installationVersion)"

$log = 'indentforge-vsix.log'
$installer = Join-Path $vs.installationPath 'Common7\IDE\VSIXInstaller.exe'
$process = Start-Process $installer "/quiet /logFile:$log /instanceIds:$($vs.instanceId) `"$(Resolve-Path $Vsix)`"" -PassThru -Wait
if ($process.ExitCode -ne 0) {
    Get-Content (Join-Path $env:TEMP $log) -Tail 60
    throw "VSIXInstaller failed with $($process.ExitCode)"
}

# Visual Studio rejects calls while it is busy, so repeat them.
function Retry([scriptblock]$action, [int]$seconds = 120) {
    $end = (Get-Date).AddSeconds($seconds)
    while ($true) {
        try { return & $action } catch { if ((Get-Date) -gt $end) { throw }; Start-Sleep -Milliseconds 500 }
    }
}

$directory = Join-Path ([IO.Path]::GetTempPath()) 'Indentforge test'
Remove-Item $directory -Recurse -Force -ErrorAction Ignore
New-Item $directory -ItemType Directory | Out-Null
$dte = New-Object -ComObject "VisualStudio.DTE.$major.0"
try {
    Retry { $dte.MainWindow.Visible = $true }
    Retry { $dte.Solution.Create($directory, 'Test') }

    function Save([string]$name, [string]$text, [string]$expected, [scriptblock]$before = {}) {
        $path = Join-Path $directory $name
        [IO.File]::WriteAllText($path, "`r`n")
        Retry { $dte.ItemOperations.OpenFile($path) | Out-Null }
        Retry {
            $document = $dte.ActiveDocument.Object('TextDocument')
            $start = $document.StartPoint.CreateEditPoint()
            $start.ReplaceText($document.EndPoint, $text, 0)
        }
        & $before
        Retry { $dte.ActiveDocument.Save() | Out-Null }
        $actual = [IO.File]::ReadAllText($path).Replace("`r`n", "`n")
        if ($actual -cne $expected) { throw "$name is`n$actual`ninstead of`n$expected" }
        Write-Host "ok: $name"
    }

    # Windows PowerShell misreads other characters in scripts, so write lambda as a number.
    $messy = "class A{string s=`"$([char]0x3BB)`";}`r`n"
    $clean = "class A`n{`n    string s = `"$([char]0x3BB)`";`n}`n"
    Save 'Off.cs' $messy $messy.Replace("`r`n", "`n")
    Save 'Command.cs' $messy $clean { Retry { $dte.ExecuteCommand('Edit.FormatWithIndentforge') } }
    Retry { $dte.Properties('Indentforge', 'General').Item('FormatOnSave').Value = $true }
    Save 'On.cs' $messy $clean
    Save 'On.razor' "<p  class=`"a`" >`r`n@(1+2)</p>`r`n" "<p class=`"a`">`n@(1 + 2)</p>`n"
    Save 'Broken.cs' "class A{`r`n" "class A{`n"
    Write-Host 'The Visual Studio extension works.'
} finally {
    Get-Content (Join-Path $env:APPDATA "Microsoft\VisualStudio\$major.0_$($vs.instanceId)\ActivityLog.xml") -ErrorAction Ignore |
        Select-String -Pattern 'Indentforge' -Context 2, 4 | Select-Object -First 20
    try { $dte.Quit() } catch {}
}
