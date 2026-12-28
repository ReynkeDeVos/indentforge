package dev.reynkedevos.razorforge.test;

import com.intellij.ide.util.PropertiesComponent;
import com.intellij.openapi.application.ApplicationManager;
import com.intellij.openapi.application.ApplicationStarter;
import com.intellij.openapi.command.WriteCommandAction;
import com.intellij.openapi.fileEditor.FileDocumentManager;
import com.intellij.openapi.util.Computable;
import com.intellij.openapi.vfs.LocalFileSystem;
import com.intellij.ide.impl.OpenProjectTask;
import com.intellij.ide.impl.ProjectUtil;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

/** Opens a project in a headless IDE, types into files, saves and looks at the result on disk. */
public final class Starter implements ApplicationStarter {
    public int getRequiredModality() { return NOT_IN_EDT; }
    public boolean isHeadless() { return true; }

    public void main(List<String> args) {
        var code = 1;
        try {
            run(Path.of(args.get(1)));
            System.out.println("RAZORFORGE TEST PASSED");
            code = 0;
        } catch (Throwable e) {
            System.out.println("RAZORFORGE TEST FAILED");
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
        PropertiesComponent.getInstance(project).setValue("razorforge.format.on.save", true);
        save(project, directory.resolve("On.cs"), messy);
        expect(directory.resolve("On.cs"), clean);
        save(project, directory.resolve("On.razor"), "<p  class=\"a\" >\n@(1+2)</p>\n");
        expect(directory.resolve("On.razor"), "<p class=\"a\">\n@(1 + 2)</p>\n");
        expect(directory.resolve("Off.cs"), messy);

        save(project, directory.resolve("Broken.cs"), "class A{\n");
        Thread.sleep(2000);
        expect(directory.resolve("Broken.cs"), "class A{\n");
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
