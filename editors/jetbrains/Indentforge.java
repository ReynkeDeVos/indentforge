package dev.reynkedevos.indentforge;

import com.intellij.execution.ExecutionException;
import com.intellij.execution.process.CapturingProcessHandler;
import com.intellij.formatting.service.AsyncDocumentFormattingService;
import com.intellij.formatting.service.AsyncFormattingRequest;
import com.intellij.psi.PsiFile;
import java.io.IOException;
import java.util.Set;

public final class Indentforge extends AsyncDocumentFormattingService {
    public String getName() { return "Indentforge"; }
    protected String getNotificationGroupId() { return getName(); }
    public Set<Feature> getFeatures() { return Set.of(); }
    public boolean canFormat(PsiFile file) { return Formatter.supports(file.getVirtualFile()); }

    protected FormattingTask createFormattingTask(AsyncFormattingRequest request) {
        var file = request.getIOFile();
        if (file == null || request.canChangeWhitespaceOnly()) return null;
        return new FormattingTask() {
            private volatile CapturingProcessHandler process;
            private volatile boolean cancelled;

            public void run() {
                try {
                    var text = Formatter.format(file.getAbsolutePath(), request.getDocumentText(), started -> {
                        process = started;
                        if (cancelled) started.destroyProcess();
                    });
                    if (!cancelled) request.onTextReady(text);
                } catch (IOException | ExecutionException e) {
                    if (!cancelled) request.onError(getName(), e.getMessage());
                }
            }

            public boolean cancel() {
                cancelled = true;
                if (process != null) process.destroyProcess();
                return true;
            }
        };
    }
}
