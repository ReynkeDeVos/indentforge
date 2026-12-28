package dev.reynkedevos.indentforge;

import com.intellij.execution.ExecutionException;
import com.intellij.execution.configurations.GeneralCommandLine;
import com.intellij.execution.process.CapturingProcessHandler;
import com.intellij.openapi.application.PathManager;
import com.intellij.openapi.util.SystemInfo;
import com.intellij.openapi.vfs.VirtualFile;
import com.intellij.util.concurrency.AppExecutorUtil;
import com.intellij.util.system.CpuArch;
import java.io.IOException;
import java.util.Locale;
import java.util.Set;
import java.util.concurrent.CompletableFuture;
import java.util.function.Consumer;
import static java.nio.charset.StandardCharsets.UTF_8;

/** Runs the bundled executable on one unsaved buffer. */
final class Formatter {
    private static final Set<String> EXTENSIONS = Set.of(
        "cs", "csx", "razor", "cshtml", "xml", "csproj", "props", "targets",
        "slnx", "proj", "resx", "nuspec", "runsettings", "pubxml", "config",
        "ruleset", "dcproj", "html", "htm", "js", "mjs", "cjs", "ts", "mts", "cts",
        "slnf", "webmanifest", "json", "jsonc", "yaml", "yml", "css", "scss"
    );

    private Formatter() {}

    static boolean supports(VirtualFile file) {
        return file != null && file.isInLocalFileSystem() && file.getExtension() != null
            && EXTENSIONS.contains(file.getExtension().toLowerCase(Locale.ROOT));
    }

    static String format(String path, String input, Consumer<CapturingProcessHandler> started)
        throws IOException, ExecutionException {
        var os = SystemInfo.isWindows ? "windows" : SystemInfo.isMac ? "macos" : "linux";
        var binary = "bin/" + os + (CpuArch.isArm64() ? "-arm64" : "-x64")
            + (SystemInfo.isWindows ? "/indentforge.exe" : "/indentforge");
        var plugin = PathManager.getJarForClass(Formatter.class).getParent().getParent();
        var exe = plugin.resolve(binary).toFile();
        if (!exe.canExecute() && !exe.setExecutable(true, true)) throw new IOException("Cannot execute " + exe);
        var process = new CapturingProcessHandler(
            new GeneralCommandLine(exe.getPath(), "--stdin-filepath", path).withCharset(UTF_8)
        );
        try {
            started.accept(process);
            // Writing while the output is read keeps large files from filling a pipe.
            var write = CompletableFuture.supplyAsync(() -> {
                try (var stdin = process.getProcessInput()) {
                    stdin.write(input.getBytes(UTF_8));
                    return null;
                } catch (IOException e) {
                    return e;
                }
            }, AppExecutorUtil.getAppExecutorService());
            var result = process.runProcess(15000);
            if (result.isTimeout()) throw new IOException("Formatting timed out");
            if (result.getExitCode() != 0) {
                var message = result.getStderr().strip();
                throw new IOException(message.isEmpty() ? "Exit code " + result.getExitCode() : message);
            }
            var failure = write.join();
            if (failure != null) throw failure;
            // Documents hold neither a byte order mark nor other line endings.
            var text = result.getStdout().replace("\r\n", "\n").replace('\r', '\n');
            if (text.startsWith("\uFEFF")) text = text.substring(1);
            if (!input.isBlank() && text.isBlank()) throw new IOException("Empty output");
            return text;
        } finally {
            if (!process.isProcessTerminated()) process.destroyProcess();
        }
    }
}
