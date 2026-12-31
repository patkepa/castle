use gpui_kit::{App, Context, KeyBinding, Menu, MenuItem, OsAction, PromptLevel, Window, actions};

use super::{
    CastleApp,
    actions::{
        FocusSearch, NavigateBack, NavigateForward, NextAppTab, NextDocument, PreviousAppTab,
        PreviousDocument, SaveNote, ToggleSearchPalette, ToggleSidebar,
    },
    note_editor::session::Leave,
    open_request::view_in_root,
    text_input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
    zoom::{UiScale, ZoomUi},
};
use crate::route::{MARKDOWN_HELP_ID, Route};

actions!(
    castle_menu,
    [
        NewItem,
        NewNote,
        NewProject,
        SaveProjectCopy,
        OpenSettings,
        OpenFile,
        SwitchLibrary,
        CloseWindow,
        Quit,
        Minimize,
        Zoom,
        MarkdownHelp
    ]
);

pub(crate) fn install(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-n", NewItem, None),
        KeyBinding::new("cmd-,", OpenSettings, None),
        KeyBinding::new("cmd-o", OpenFile, None),
        KeyBinding::new("cmd-shift-o", SwitchLibrary, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-m", Minimize, None),
    ]);
    cx.on_action(|_: &CloseWindow, cx| cx.defer(|cx| close_active_window(cx, false)));
    cx.on_action(|_: &Quit, cx| cx.defer(|cx| close_active_window(cx, true)));
    let mut edit = Menu::new("Edit").items([
        MenuItem::os_action("Undo", Undo, OsAction::Undo),
        MenuItem::os_action("Redo", Redo, OsAction::Redo),
        MenuItem::separator(),
        MenuItem::os_action("Cut", Cut, OsAction::Cut),
        MenuItem::os_action("Copy", Copy, OsAction::Copy),
        MenuItem::os_action("Paste", Paste, OsAction::Paste),
        MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        MenuItem::separator(),
        MenuItem::action("Find", FocusSearch),
    ]);
    if super::dictation::available() {
        edit.items.push(MenuItem::action(
            "Toggle Dictation",
            super::dictation::ToggleDictation,
        ));
    }
    let mut view = Menu::new("View").items([
        MenuItem::action("Search Castle", ToggleSearchPalette),
        MenuItem::action("Toggle Sidebar", ToggleSidebar),
    ]);
    if cx.has_global::<UiScale>() {
        view.items.extend([
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomUi::In),
            MenuItem::action("Zoom Out", ZoomUi::Out),
            MenuItem::action("Actual Size", ZoomUi::Reset),
        ]);
    }
    view.items.extend([
        MenuItem::separator(),
        MenuItem::action("Show Previous Tab", PreviousDocument),
        MenuItem::action("Show Next Tab", NextDocument),
        MenuItem::action("Show Previous App", PreviousAppTab),
        MenuItem::action("Show Next App", NextAppTab),
    ]);
    cx.set_menus([
        Menu::new("Castle").items([
            MenuItem::action("Settings…", OpenSettings),
            MenuItem::separator(),
            MenuItem::action("Quit Castle", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Note", NewNote),
            MenuItem::action("New Project…", NewProject),
            MenuItem::action("Open File…", OpenFile),
            MenuItem::action("Switch Project…", SwitchLibrary),
            MenuItem::action("Save", SaveNote),
            MenuItem::action("Save a Copy…", SaveProjectCopy),
            MenuItem::separator(),
            MenuItem::action("Close Tab or Window / Archive Thread", CloseWindow),
        ]),
        edit,
        view,
        Menu::new("History").items([
            MenuItem::action("Back", NavigateBack),
            MenuItem::action("Forward", NavigateForward),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
        ]),
        Menu::new("Help").items([MenuItem::action("Markdown Help", MarkdownHelp)]),
    ]);
}

impl CastleApp {
    pub(super) fn open_markdown_help(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.library_state.snapshot().is_some() && !self.library_chooser_visible {
            self.follow_reader_route(Route::Note(MARKDOWN_HELP_ID.into()), None, window, cx);
        }
    }

    pub(crate) fn prepare_window_close(
        &mut self,
        quit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.close_prompt_open || self.calendar.saving {
            return false;
        }
        if !self.confirm_code_close(quit, window, cx) {
            return false;
        }
        if self.flush_calendar_edits(super::calendar::AfterEdit::CloseWindow { quit }, cx) {
            return false;
        }
        if self.may_close(cx) {
            self.stop_playback(cx);
            self.ink_saves.finish();
            return true;
        }
        if self.save_then(Leave::Close { quit }, cx) {
            self.ask_to_discard(quit, window, cx);
        }
        false
    }

    /// Closes the window after all if the person gives up what is unsaved.
    pub(super) fn ask_to_discard(
        &mut self,
        quit: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.close_prompt_open {
            return;
        }
        self.close_prompt_open = true;
        let answer = window.prompt(
            PromptLevel::Warning,
            "Discard unsaved changes?",
            Some("Your changes have not been saved."),
            &["Discard Changes", "Cancel"],
            cx,
        );
        let app = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let discard = answer.await.ok() == Some(0);
                let view_alive = app
                    .update(cx, |view, cx| {
                        view.close_prompt_open = false;
                        if discard {
                            view.allow_close();
                            view.stop_playback(cx);
                        }
                    })
                    .is_ok();
                if discard && view_alive {
                    let _ = cx.update(|window, cx| close_window(window, cx, quit));
                }
            })
            .detach();
    }
}

fn close_active_window(cx: &mut App, quit: bool) {
    let Some(window) = cx
        .active_window()
        .or_else(|| cx.windows().into_iter().next())
    else {
        if quit {
            cx.quit();
        }
        return;
    };
    let _ = window.update(cx, |root, window, cx| {
        if let Some(view) = view_in_root(root, cx)
            && view.update(cx, |view, cx| {
                if !quit {
                    if view.route == Route::Code && view.archive_selected_thread(cx) {
                        return false;
                    }
                    if view.close_current_document(window, cx) {
                        return false;
                    }
                }
                view.prepare_window_close(quit, window, cx)
            })
        {
            close_window(window, cx, quit);
        }
    });
}

pub(super) fn close_window(window: &mut Window, cx: &mut App, quit: bool) {
    if quit {
        cx.quit();
    } else {
        window.remove_window();
    }
}
