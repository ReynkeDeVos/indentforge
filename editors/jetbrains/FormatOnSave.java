package dev.reynkedevos.indentforge;

import com.intellij.execution.ExecutionException;
import com.intellij.ide.actionsOnSave.ActionOnSaveContext;
import com.intellij.ide.actionsOnSave.ActionOnSaveInfo;
import com.intellij.ide.actionsOnSave.ActionOnSaveInfoProvider;
import com.intellij.ide.actionsOnSave.impl.ActionsOnSaveFileDocumentManagerListener.DocumentUpdatingActionOnSave;
import com.intellij.ide.util.PropertiesComponent;
import com.intellij.openapi.application.ApplicationManager;
import com.intellij.openapi.command.WriteCommandAction;
import com.intellij.openapi.editor.Document;
import com.intellij.openapi.fileEditor.FileDocumentManager;
import com.intellij.openapi.project.Project;
import com.intellij.openapi.util.Computable;
import com.intellij.openapi.util.Key;
import com.intellij.openapi.wm.StatusBar;
import java.io.IOException;
import java.util.Collection;
import java.util.List;
import kotlin.Unit;
import kotlin.coroutines.Continuation;

/** The platform calls this in the background after a save and saves the changed text again. */
public final class FormatOnSave extends DocumentUpdatingActionOnSave {
    static final String KEY = "indentforge.format.on.save";

    private static boolean enabled(Project project) {
        return PropertiesComponent.getInstance(project).getBoolean(KEY);
    }

    public String getPresentableName() { return "Indentforge"; }
    public boolean isEnabledForProject(Project project) { return enabled(project); }

    public Object updateDocument(Project project, Document document, Continuation<? super Unit> continuation) {
        var file = FileDocumentManager.getInstance().getFile(document);
        if (!Formatter.supports(file)) return Unit.INSTANCE;
        record Snapshot(String text, long stamp) {}
        var snapshot = ApplicationManager.getApplication().runReadAction((Computable<Snapshot>) () ->
            new Snapshot(document.getText(), document.getModificationStamp()));
        var input = snapshot.text();
        try {
            var text = Formatter.format(file.toNioPath().toString(), input, process -> {});
            if (text.equals(input)) return Unit.INSTANCE;
            ApplicationManager.getApplication().invokeAndWait(() -> {
                // Keep what somebody typed in the meantime. The next save formats it.
                if (project.isDisposed() || document.getModificationStamp() != snapshot.stamp()
                    || !document.isWritable()) return;
                WriteCommandAction.runWriteCommandAction(project, "Format with Indentforge", null, () ->
                    document.setText(text));
            });
        } catch (IOException | ExecutionException e) {
            // A balloon for every save of unfinished code would be in the way.
            StatusBar.Info.set("Indentforge: " + e.getMessage(), project);
        }
        return Unit.INSTANCE;
    }

    /** The checkbox under Settings | Tools | Actions on Save. */
    public static final class Setting extends ActionOnSaveInfoProvider {
        // The dialog makes new infos whenever its page opens again, so the context keeps the open change.
        private static final Key<Boolean> CHANGE = Key.create(KEY);

        protected Collection<? extends ActionOnSaveInfo> getActionOnSaveInfos(ActionOnSaveContext context) {
            return List.of(new ActionOnSaveInfo(context) {
                public String getActionOnSaveName() { return "Format with Indentforge"; }
                public boolean isActionOnSaveEnabled() {
                    var change = getContext().getUserData(CHANGE);
                    return change == null ? enabled(getProject()) : change;
                }
                public void setActionOnSaveEnabled(boolean value) { getContext().putUserData(CHANGE, value); }
                protected boolean isModified() { return isActionOnSaveEnabled() != enabled(getProject()); }
                protected void apply() {
                    PropertiesComponent.getInstance(getProject()).setValue(KEY, isActionOnSaveEnabled());
                }
            });
        }

        public Collection<String> getSearchableOptions() { return List.of("Format with Indentforge"); }
    }
}
