//! Every action the shell answers, and the keys bound to them.
//!
//! The bindings are a plain table for now; a user keymap file would replace `bind_keys`.

use gpui::{actions, App, KeyBinding};

actions!(
    tyde,
    [
        Quit,
        ShowSource,
        ShowFlow,
        ShowPage,
        NextMode,
        ToggleLeftPanel,
        ToggleInspector,
        ShowDocumentTab,
        ShowComponentsTab,
        ShowFilesTab,
        GoToAnything,
        Save,
        ExportPdf,
        /// Undo and redo in the open file when no editor has the keyboard (Flow with no block
        /// open, Page): an editor's own Ctrl+Z, bound deeper, comes first.
        UndoInFile,
        RedoInFile,
        /// Look for files changed on disk by other programs (done on window activation; no
        /// key, but scripts can send it).
        CheckDisk,
    ]
);

/// The key context the shell's root element sets.
pub const SHELL_CONTEXT: &str = "Shell";

pub fn bind_keys(cx: &mut App) {
    let shell = Some(SHELL_CONTEXT);
    cx.bind_keys([
        KeyBinding::new("ctrl-q", Quit, None),
        KeyBinding::new("ctrl-1", ShowSource, shell),
        KeyBinding::new("ctrl-2", ShowFlow, shell),
        KeyBinding::new("ctrl-3", ShowPage, shell),
        KeyBinding::new("ctrl-tab", NextMode, shell),
        KeyBinding::new("ctrl-b", ToggleLeftPanel, shell),
        KeyBinding::new("ctrl-alt-b", ToggleInspector, shell),
        KeyBinding::new("ctrl-shift-d", ShowDocumentTab, shell),
        KeyBinding::new("ctrl-shift-c", ShowComponentsTab, shell),
        KeyBinding::new("ctrl-shift-e", ShowFilesTab, shell),
        KeyBinding::new("ctrl-p", GoToAnything, shell),
        KeyBinding::new("ctrl-s", Save, shell),
        KeyBinding::new("ctrl-e", ExportPdf, shell),
        KeyBinding::new("ctrl-z", UndoInFile, shell),
        KeyBinding::new("ctrl-shift-z", RedoInFile, shell),
        KeyBinding::new("ctrl-y", RedoInFile, shell),
    ]);
}
