using System;
using System.ComponentModel;
using System.ComponentModel.Design;
using System.Runtime.InteropServices;
using System.Threading;
using Microsoft.VisualStudio;
using Microsoft.VisualStudio.ComponentModelHost;
using Microsoft.VisualStudio.Editor;
using Microsoft.VisualStudio.Shell;
using Microsoft.VisualStudio.Shell.Interop;
using Microsoft.VisualStudio.Text;
using Microsoft.VisualStudio.Text.Differencing;
using Microsoft.VisualStudio.TextManager.Interop;
using Task = System.Threading.Tasks.Task;

namespace Indentforge;

/// <summary>Tools | Options | Indentforge.</summary>
[Guid("1f0774d5-1d95-49c7-9dfd-1a9c47a85ade")] // Otherwise it changes with every version.
public sealed class Options : DialogPage
{
    [Category("Formatting")]
    [DisplayName("Format on save")]
    [Description("Format supported files with Indentforge every time they are saved.")]
    public bool FormatOnSave { get; set; }
}

[Guid("b0a4c1f5-5f0e-4d3c-8a36-0f3c6b7f1d21")]
[PackageRegistration(UseManagedResourcesOnly = true, AllowsBackgroundLoading = true)]
[ProvideAutoLoad(VSConstants.UICONTEXT.SolutionExists_string, PackageAutoLoadFlags.BackgroundLoad)]
[ProvideAutoLoad(VSConstants.UICONTEXT.FolderOpened_string, PackageAutoLoadFlags.BackgroundLoad)]
[ProvideMenuResource("Menus.ctmenu", 1)]
[ProvideOptionPage(typeof(Options), "Indentforge", "General", 0, 0, supportsAutomation: true)]
public sealed class IndentforgePackage : AsyncPackage, IVsRunningDocTableEvents3
{
    private static readonly Guid Commands = new("7f1f3f0b-1f0b-4b6e-9f0e-2d2b9a3c5e84");
    private const int FormatCommand = 0x0100;

    private RunningDocumentTable? documents;
    private IVsEditorAdaptersFactoryService? editors;
    private uint events;

    protected override async Task InitializeAsync(
        CancellationToken cancellationToken,
        IProgress<ServiceProgressData> progress
    )
    {
        await JoinableTaskFactory.SwitchToMainThreadAsync(cancellationToken);
        var components = (IComponentModel)(await GetServiceAsync(typeof(SComponentModel)))!;
        editors = components.GetService<IVsEditorAdaptersFactoryService>();
        documents = new RunningDocumentTable(this);
        events = documents.Advise(this);

        var menu = (OleMenuCommandService)(await GetServiceAsync(typeof(IMenuCommandService)))!;
        var command = new OleMenuCommand(
            (_, _) =>
            {
                ThreadHelper.ThrowIfNotOnUIThread();
                try
                {
                    if (ActiveDocument() is var (path, buffer) && buffer != null)
                        Format(path, buffer);
                }
                catch (Exception e) when (!ErrorHandler.IsCriticalException(e))
                {
                    Report(e);
                }
            },
            new CommandID(Commands, FormatCommand)
        );
        command.BeforeQueryStatus += (_, _) =>
        {
            ThreadHelper.ThrowIfNotOnUIThread();
            command.Visible = command.Enabled = ActiveDocument().Buffer != null;
        };
        menu.AddCommand(command);
    }

    protected override void Dispose(bool disposing)
    {
        ThreadHelper.ThrowIfNotOnUIThread();
        if (disposing && events != 0)
        {
            documents?.Unadvise(events);
            events = 0;
        }
        base.Dispose(disposing);
    }

    public int OnBeforeSave(uint cookie)
    {
        ThreadHelper.ThrowIfNotOnUIThread();
        try
        {
            if (((Options)GetDialogPage(typeof(Options))).FormatOnSave)
            {
                var document = documents!.GetDocumentInfo(cookie);
                if (Buffer(document.Moniker, document.DocData) is { } buffer)
                    Format(document.Moniker, buffer);
            }
        }
        catch (Exception e) when (!ErrorHandler.IsCriticalException(e))
        {
            Report(e);
        }
        // Never stop a save, whatever went wrong.
        return VSConstants.S_OK;
    }

    private (string Path, ITextBuffer? Buffer) ActiveDocument()
    {
        ThreadHelper.ThrowIfNotOnUIThread();
        var selection = (IVsMonitorSelection?)GetService(typeof(SVsShellMonitorSelection));
        if (
            selection == null
            || ErrorHandler.Failed(
                selection.GetCurrentElementValue((uint)VSConstants.VSSELELEMID.SEID_DocumentFrame, out var element)
            )
            || element is not IVsWindowFrame frame
            || ErrorHandler.Failed(frame.GetProperty((int)__VSFPROPID.VSFPROPID_pszMkDocument, out var path))
            || ErrorHandler.Failed(frame.GetProperty((int)__VSFPROPID.VSFPROPID_DocData, out var data))
            || path is not string moniker
        )
            return ("", null);
        return (moniker, Buffer(moniker, data));
    }

    private ITextBuffer? Buffer(string path, object? data)
    {
        ThreadHelper.ThrowIfNotOnUIThread();
        if (!Formatter.Supports(path))
            return null;
        if (data is IVsTextBufferProvider provider && ErrorHandler.Succeeded(provider.GetTextBuffer(out var lines)))
            data = lines;
        return data is IVsTextBuffer text ? editors!.GetDocumentBuffer(text) : null;
    }

    private static void Format(string path, ITextBuffer buffer)
    {
        var text = buffer.CurrentSnapshot.GetText();
        var formatted = Formatter.Format(path, text);
        if (formatted == text)
            return;
        // Only touch lines that differ, so that the caret, breakpoints and folds stay in place.
        var minimal = new EditOptions(
            computeMinimalChange: true,
            new StringDifferenceOptions { DifferenceType = StringDifferenceTypes.Line }
        );
        using var edit = buffer.CreateEdit(minimal, reiteratedVersionNumber: null, editTag: null);
        edit.Replace(0, text.Length, formatted);
        edit.Apply();
    }

    private void Report(Exception e)
    {
        ThreadHelper.ThrowIfNotOnUIThread();
        ((IVsStatusbar?)GetService(typeof(SVsStatusbar)))?.SetText("Indentforge: " + e.Message);
    }

    public int OnAfterFirstDocumentLock(uint cookie, uint type, uint reads, uint edits) =>
        VSConstants.S_OK;

    public int OnBeforeLastDocumentUnlock(uint cookie, uint type, uint reads, uint edits) =>
        VSConstants.S_OK;

    public int OnAfterSave(uint cookie) => VSConstants.S_OK;

    public int OnAfterAttributeChange(uint cookie, uint attributes) => VSConstants.S_OK;

    public int OnBeforeDocumentWindowShow(uint cookie, int first, IVsWindowFrame frame) =>
        VSConstants.S_OK;

    public int OnAfterDocumentWindowHide(uint cookie, IVsWindowFrame frame) => VSConstants.S_OK;

    public int OnAfterAttributeChangeEx(
        uint cookie,
        uint attributes,
        IVsHierarchy oldHierarchy,
        uint oldItem,
        string oldPath,
        IVsHierarchy newHierarchy,
        uint newItem,
        string newPath
    ) => VSConstants.S_OK;
}
