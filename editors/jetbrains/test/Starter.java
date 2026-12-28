package dev.reynkedevos.indentforge.test;

import com.intellij.ide.actionsOnSave.ActionOnSaveContext;
import com.intellij.ide.actionsOnSave.ActionOnSaveInfo;
import com.intellij.ide.actionsOnSave.ActionOnSaveInfoProvider;
import com.intellij.openapi.application.ApplicationManager;
import com.intellij.openapi.application.ApplicationStarter;
import com.intellij.openapi.command.WriteCommandAction;
import com.intellij.openapi.fileEditor.FileDocumentManager;
import com.intellij.openapi.options.Configurable;
import com.intellij.openapi.options.ex.Settings;
import com.intellij.openapi.util.Computable;
import com.intellij.openapi.vfs.LocalFileSystem;
import com.intellij.ide.impl.OpenProjectTask;
import com.intellij.ide.impl.ProjectUtil;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.Collection;
import java.util.List;
import org.jetbrains.concurrency.Promise;
import org.jetbrains.concurrency.Promises;

/** Opens a project in a headless IDE, types into files, saves and looks at the result on disk. */
public final class Starter implements ApplicationStarter {
    public int getRequiredModality() { return NOT_IN_EDT; }
    public boolean isHeadless() { return true; }

    public void main(List<String> args) {
        var code = 1;
        try {
            run(Path.of(args.get(1)));
            System.out.println("INDENTFORGE TEST PASSED");
            code = 0;
        } catch (Throwable e) {
            System.out.println("INDENTFORGE TEST FAILED");
            e.printStackTrace(System.out);
        }
        System.out.flush();
        Runtime.getRuntime().halt(code);
    }

    private static void run(Path directory) throws Exception {
        var project = ProjectUtil.openOrImport(directory, OpenProjectTask.build());
        var messy = "class A{int x;}\n";
        var clean = "class A\n{\n    int x;\n}\n";

        save(project, directory.resolve("Off.cs"), messy);
        turnOn(project);
        save(project, directory.resolve("On.cs"), messy);
        expect(directory.resolve("On.cs"), clean);
        save(project, directory.resolve("On.razor"), "<p  class=\"a\" >\n@(1+2)</p>\n");
        expect(directory.resolve("On.razor"), "<p class=\"a\">\n@(1 + 2)</p>\n");
        expect(directory.resolve("Off.cs"), messy);

        Files.writeString(directory.resolve(".editorconfig"), "[Old.cs]\nend_of_line = cr\ncharset = utf-8-bom\n");
        save(project, directory.resolve("Old.cs"), messy);
        expect(directory.resolve("Old.cs"), clean);

        var many = "int x;".repeat(100_000);
        save(project, directory.resolve("Large.cs"), "class A{" + many + "}\n");
        expect(directory.resolve("Large.cs"), "class A\n{\n" + "    int x;\n".repeat(100_000) + "}\n");

        save(project, directory.resolve("Broken.cs"), "class A{\n");
        Thread.sleep(2000);
        expect(directory.resolve("Broken.cs"), "class A{\n");
    }

    /** Ticks the box under Actions on Save, leaves the page, comes back and applies. */
    private static void turnOn(com.intellij.openapi.project.Project project) throws Exception {
        var constructor = ActionOnSaveContext.class.getDeclaredConstructors()[0];
        constructor.setAccessible(true);
        var context = (ActionOnSaveContext) constructor.newInstance(project, new Dialog(), project);
        setting(context).setActionOnSaveEnabled(true);
        var setting = setting(context);
        if (!setting.isActionOnSaveEnabled()) throw new AssertionError("The box forgot its tick");
        var apply = ActionOnSaveInfo.class.getDeclaredMethod("apply");
        apply.setAccessible(true);
        apply.invoke(setting);
    }

    private static final class Dialog extends Settings {
        Dialog() { super(List.of()); }
        protected Promise<? super Object> selectImpl(Configurable page) { return Promises.resolvedPromise(); }
        protected Configurable getConfigurableWithInitializedUiComponentImpl(Configurable page, boolean create) {
            return page;
        }
        protected void checkModifiedImpl(Configurable page) {}
        protected void setSearchText(String text) {}
    }

    private static ActionOnSaveInfo setting(ActionOnSaveContext context) throws Exception {
        var all = ActionOnSaveInfoProvider.class.getDeclaredMethod("getActionOnSaveInfos", ActionOnSaveContext.class);
        all.setAccessible(true);
        for (var provider : ActionOnSaveInfoProvider.EP_NAME.getExtensionList())
            if (provider.getClass().getName().startsWith("dev.reynkedevos.indentforge."))
                return (ActionOnSaveInfo) ((Collection<?>) all.invoke(provider, context)).iterator().next();
        throw new AssertionError("No setting");
    }

    private static void save(com.intellij.openapi.project.Project project, Path path, String text) throws Exception {
        Files.writeString(path, "\n");
        var app = ApplicationManager.getApplication();
        app.invokeAndWait(() -> {
            var file = app.runWriteAction((Computable<com.intellij.openapi.vfs.VirtualFile>) () ->
                LocalFileSystem.getInstance().refreshAndFindFileByNioFile(path));
            var document = FileDocumentManager.getInstance().getDocument(file);
            WriteCommandAction.runWriteCommandAction(project, () -> document.setText(text));
            FileDocumentManager.getInstance().saveAllDocuments();
        });
    }

    private static void expect(Path path, String text) throws Exception {
        for (var i = 0; i < 100 && !Files.readString(path).equals(text); i++) Thread.sleep(100);
        var actual = Files.readString(path);
        if (!actual.equals(text)) throw new AssertionError(path.getFileName() + " is\n" + actual + "\ninstead of\n" + text);
    }
}
