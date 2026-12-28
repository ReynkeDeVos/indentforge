using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading.Tasks;

namespace RazorForge;

/// <summary>Runs the bundled executable on one unsaved buffer.</summary>
internal static class Formatter
{
    // A save waits for the formatter. It normally takes well below 100 ms.
    private const int TimeoutMilliseconds = 5000;

    private static readonly UTF8Encoding Utf8 = new(encoderShouldEmitUTF8Identifier: false);

    private static readonly HashSet<string> Extensions = new(
        (".cs .csx .razor .cshtml .xml .csproj .props .targets .slnx .proj .resx .nuspec .runsettings .pubxml "
            + ".config .ruleset .dcproj .html .htm .js .mjs .cjs .ts .mts .cts .slnf .webmanifest .json .jsonc "
            + ".yaml .yml .css .scss").Split(' '),
        StringComparer.OrdinalIgnoreCase
    );

    private static readonly string Executable = Path.Combine(
        Path.GetDirectoryName(typeof(Formatter).Assembly.Location)!,
        RuntimeInformation.OSArchitecture == Architecture.Arm64 ? "windows-arm64" : "windows-x64",
        "razorforge.exe"
    );

    public static bool Supports(string path)
    {
        try
        {
            return Path.IsPathRooted(path) && Extensions.Contains(Path.GetExtension(path));
        }
        catch (ArgumentException)
        {
            return false;
        }
    }

    /// <exception cref="InvalidOperationException">The text could not be formatted.</exception>
    public static string Format(string path, string text)
    {
        using var process = new Process
        {
            StartInfo = new ProcessStartInfo(Executable, $"--stdin-filepath \"{path}\"")
            {
                CreateNoWindow = true,
                UseShellExecute = false,
                RedirectStandardInput = true,
                RedirectStandardOutput = true,
                RedirectStandardError = true,
                StandardOutputEncoding = Utf8,
                StandardErrorEncoding = Utf8,
            },
        };
        process.Start();
        // Reading and writing at the same time keeps large files from filling a pipe.
        var output = Task.Run(() => process.StandardOutput.ReadToEnd());
        var error = Task.Run(() => process.StandardError.ReadToEnd());
        var input = Task.Run(() =>
        {
            var bytes = Utf8.GetBytes(text);
            using var stdin = process.StandardInput.BaseStream;
            stdin.Write(bytes, 0, bytes.Length);
        });
        if (!process.WaitForExit(TimeoutMilliseconds))
        {
            process.Kill();
            throw new InvalidOperationException("Formatting timed out");
        }
#pragma warning disable VSTHRD002 // The process has exited, so its pipes are closed.
        var result = output.GetAwaiter().GetResult();
        var message = error.GetAwaiter().GetResult().Trim();
        if (process.ExitCode != 0)
            throw new InvalidOperationException(message);
        input.GetAwaiter().GetResult();
#pragma warning restore VSTHRD002
        if (result.Trim().Length == 0 && text.Trim().Length != 0)
            throw new InvalidOperationException("Empty output");
        return result;
    }
}
