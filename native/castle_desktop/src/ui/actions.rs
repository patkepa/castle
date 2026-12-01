use gpui::{App, KeyBinding, actions};

actions!(
    castle,
    [
        FocusSearch,
        ToggleSearchPalette,
        SearchPrevious,
        SearchNext,
        OpenSearchResult,
        FocusNext,
        FocusPrevious,
        FindNext,
        FindPrevious,
        LibraryUp,
        LibraryDown,
        LibraryLeft,
        LibraryRight,
        OpenSelected,
        SubmitLibraryEntry,
        SubmitStashCapture,
        ToggleEdit,
        SaveNote,
        Cancel
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-f", FocusSearch, None),
        KeyBinding::new("cmd-k", ToggleSearchPalette, None),
        KeyBinding::new("ctrl-k", ToggleSearchPalette, None),
        KeyBinding::new("cmd-enter", OpenSearchResult, Some("CastlePalette")),
        KeyBinding::new("ctrl-enter", OpenSearchResult, Some("CastlePalette")),
        KeyBinding::new("cmd-enter", SubmitStashCapture, Some("CastleStashComposer")),
        KeyBinding::new(
            "ctrl-enter",
            SubmitStashCapture,
            Some("CastleStashComposer"),
        ),
        KeyBinding::new("tab", FocusNext, Some("Castle")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("Castle")),
        KeyBinding::new("cmd-g", FindNext, None),
        KeyBinding::new("shift-cmd-g", FindPrevious, None),
        KeyBinding::new("up", LibraryUp, Some("Castle")),
        KeyBinding::new("down", LibraryDown, Some("Castle")),
        KeyBinding::new("left", LibraryLeft, Some("Castle")),
        KeyBinding::new("right", LibraryRight, Some("Castle")),
        KeyBinding::new("enter", OpenSelected, Some("Castle")),
        KeyBinding::new("cmd-e", ToggleEdit, None),
        KeyBinding::new("cmd-s", SaveNote, None),
        KeyBinding::new("ctrl-s", SaveNote, Some("CastlePersonEditor")),
        KeyBinding::new("escape", Cancel, None),
    ]);
}
