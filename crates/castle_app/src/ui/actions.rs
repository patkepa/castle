use gpui::{App, KeyBinding, actions};
use gpui_kit::component::menu::ShowContextMenu;

use super::text_input::{Copy, Cut, Paste, Redo, SelectAll, Undo};

const PLAYLIST_FULLSCREEN_CONTEXT: &str = "CastlePlaylistView && !CastleTextInput";
const FOCUS_REGION_CONTEXT: &str = "Castle && !CastleTextInput";
const TASK_BROWSE_CONTEXT: &str =
    "CastleTasks && !CastleTextInput && !Input && !PopupMenu && !PopoverContent";
const AGENT_THREAD_CONTEXT: &str =
    "(CastleAgents && !CastleTextInput && !Input) || (CastleAgentDraft > Input)";

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = castle, no_json)]
pub(super) struct CanvasNudge(pub i64, pub i64);

#[derive(Clone, PartialEq, gpui::Action)]
#[action(namespace = castle, no_json)]
pub(super) struct CycleAgentThread {
    pub forward: bool,
}

#[derive(Clone, Copy, PartialEq, gpui::Action)]
#[action(namespace = castle, no_json)]
pub(super) enum BrowsePeople {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
}

#[derive(Clone, Copy, PartialEq, gpui::Action)]
#[action(namespace = castle, no_json)]
pub(super) enum BrowseTask {
    Row(isize),
    Column(isize),
    First,
    Last,
    Previous,
    Next,
}

actions!(
    castle,
    [
        FocusSearch,
        ToggleSearchPalette,
        ToggleSidebar,
        ToggleAgentChanges,
        FocusSidebar,
        FocusRegionLeft,
        FocusRegionRight,
        PreviousDocument,
        NextDocument,
        PreviousAppTab,
        NextAppTab,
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
        OpenLibraryContext,
        CreateTask,
        OpenTask,
        EditTask,
        SetTaskStatus,
        ToggleTaskDone,
        PreviousTask,
        NextTask,
        ReorderTaskUp,
        ReorderTaskDown,
        ReorderTaskLeft,
        ReorderTaskRight,
        NavigateBack,
        NavigateForward,
        TogglePlaylistFullscreen,
        PlaylistQueueFirst,
        PlaylistQueueLast,
        SubmitLibraryEntry,
        TogglePeopleSimulation,
        FitPeopleGraph,
        ZoomInPeopleGraph,
        ZoomOutPeopleGraph,
        CanvasDuplicate,
        CanvasDelete,
        CanvasFitAll,
        CanvasFitSelection,
        ApplySheetCell,
        ClearSheetCell,
        ToggleEdit,
        SaveNote,
        Cancel
    ]
);

pub(crate) fn bind_keys(cx: &mut App) {
    let tasks = Some(TASK_BROWSE_CONTEXT);
    let people =
        Some("CastlePeople && !CastleTextInput && !Input && !PopupMenu && !PopoverContent");
    let sidebar_keys = Some(
        "Castle && !CastleTextInput && !Input && !CastleTerminal && !CastleWidget && !PopupMenu",
    );
    cx.bind_keys([
        KeyBinding::new("[", ToggleSidebar, sidebar_keys),
        KeyBinding::new("]", ToggleAgentChanges, sidebar_keys),
        KeyBinding::new("cmd-f", FocusSearch, None),
        KeyBinding::new("cmd-k", ToggleSearchPalette, None),
        KeyBinding::new("ctrl-k", ToggleSearchPalette, None),
        KeyBinding::new("ctrl-f", FocusSearch, Some("CastleCanvas")),
        KeyBinding::new("cmd-b", ToggleSidebar, Some("Castle && !CastleTextInput")),
        KeyBinding::new("ctrl-b", ToggleSidebar, Some("Castle && !CastleTextInput")),
        KeyBinding::new("f6", FocusSidebar, Some(FOCUS_REGION_CONTEXT)),
        // Agents opens with its message box focused.
        KeyBinding::new("f6", FocusSidebar, Some("CastleAgentDraft")),
        KeyBinding::new("shift-left", FocusRegionLeft, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("shift-right", FocusRegionRight, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new(
            "shift-up",
            CycleAgentThread { forward: false },
            Some(AGENT_THREAD_CONTEXT),
        ),
        KeyBinding::new(
            "shift-down",
            CycleAgentThread { forward: true },
            Some(AGENT_THREAD_CONTEXT),
        ),
        KeyBinding::new(
            "shift-right",
            CycleAgentThread { forward: true },
            Some(AGENT_THREAD_CONTEXT),
        ),
        KeyBinding::new(
            "shift-cmd-left",
            PreviousDocument,
            Some(FOCUS_REGION_CONTEXT),
        ),
        KeyBinding::new("shift-cmd-right", NextDocument, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("ctrl-tab", NextDocument, Some("Castle")),
        KeyBinding::new("ctrl-shift-tab", PreviousDocument, Some("Castle")),
        KeyBinding::new("alt-cmd-left", PreviousAppTab, Some("Castle")),
        KeyBinding::new("alt-cmd-right", NextAppTab, Some("Castle")),
        KeyBinding::new("cmd-enter", OpenSearchResult, Some("CastlePalette")),
        KeyBinding::new("ctrl-enter", OpenSearchResult, Some("CastlePalette")),
        KeyBinding::new("up", BrowsePeople::Up, people),
        KeyBinding::new("down", BrowsePeople::Down, people),
        KeyBinding::new("left", BrowsePeople::Left, people),
        KeyBinding::new("right", BrowsePeople::Right, people),
        KeyBinding::new("home", BrowsePeople::First, people),
        KeyBinding::new("end", BrowsePeople::Last, people),
        KeyBinding::new("space", TogglePeopleSimulation, Some("CastlePeopleGraph")),
        KeyBinding::new("0", FitPeopleGraph, Some("CastlePeopleGraph")),
        KeyBinding::new("=", ZoomInPeopleGraph, Some("CastlePeopleGraph")),
        KeyBinding::new("shift-=", ZoomInPeopleGraph, Some("CastlePeopleGraph")),
        KeyBinding::new("-", ZoomOutPeopleGraph, Some("CastlePeopleGraph")),
        KeyBinding::new(
            "cmd-a",
            SelectAll,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "cmd-v",
            Paste,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "ctrl-v",
            Paste,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "ctrl-a",
            SelectAll,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "cmd-d",
            CanvasDuplicate,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "ctrl-d",
            CanvasDuplicate,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "delete",
            CanvasDelete,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "backspace",
            CanvasDelete,
            Some("CastleCanvas && !CastleTextInput && !CastleWidget"),
        ),
        KeyBinding::new(
            "shift-1",
            CanvasFitAll,
            Some("CastleCanvas && !CastleTextInput"),
        ),
        KeyBinding::new(
            "shift-2",
            CanvasFitSelection,
            Some("CastleCanvas && !CastleTextInput"),
        ),
        KeyBinding::new("cmd-z", Undo, Some("CastleCanvas && !CastleTextInput")),
        KeyBinding::new(
            "shift-cmd-z",
            Redo,
            Some("CastleCanvas && !CastleTextInput"),
        ),
        KeyBinding::new("ctrl-z", Undo, Some("CastleCanvas && !CastleTextInput")),
        KeyBinding::new("ctrl-y", Redo, Some("CastleCanvas && !CastleTextInput")),
        KeyBinding::new("cmd-z", Undo, Some("CastleInk")),
        KeyBinding::new("shift-cmd-z", Redo, Some("CastleInk")),
        KeyBinding::new("ctrl-z", Undo, Some("CastleInk")),
        KeyBinding::new("ctrl-y", Redo, Some("CastleInk")),
        KeyBinding::new("f2", OpenSelected, Some("CastleSheetGrid")),
        KeyBinding::new("backspace", ClearSheetCell, Some("CastleSheetGrid")),
        KeyBinding::new("delete", ClearSheetCell, Some("CastleSheetGrid")),
        KeyBinding::new("cmd-c", Copy, Some("CastleSheetGrid")),
        KeyBinding::new("ctrl-c", Copy, Some("CastleSheetGrid")),
        KeyBinding::new("cmd-x", Cut, Some("CastleSheetGrid")),
        KeyBinding::new("ctrl-x", Cut, Some("CastleSheetGrid")),
        KeyBinding::new("cmd-v", Paste, Some("CastleSheetGrid")),
        KeyBinding::new("ctrl-v", Paste, Some("CastleSheetGrid")),
        KeyBinding::new("cmd-z", Undo, Some("CastleSheetGrid")),
        KeyBinding::new("ctrl-z", Undo, Some("CastleSheetGrid")),
        KeyBinding::new("shift-cmd-z", Redo, Some("CastleSheetGrid")),
        KeyBinding::new("shift-ctrl-z", Redo, Some("CastleSheetGrid")),
        KeyBinding::new("ctrl-y", Redo, Some("CastleSheetGrid")),
        KeyBinding::new("tab", FocusNext, Some("Castle")),
        KeyBinding::new("shift-tab", FocusPrevious, Some("Castle")),
        KeyBinding::new("cmd-g", FindNext, None),
        KeyBinding::new("shift-cmd-g", FindPrevious, None),
        KeyBinding::new("up", LibraryUp, Some("Castle")),
        KeyBinding::new("down", LibraryDown, Some("Castle")),
        KeyBinding::new("left", LibraryLeft, Some("Castle")),
        KeyBinding::new("right", LibraryRight, Some("Castle")),
        KeyBinding::new(
            "enter",
            OpenSelected,
            Some("Castle && !CastleAgentApproval && !CastleChatMessage"),
        ),
        KeyBinding::new("shift-f10", OpenLibraryContext, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("menu", OpenLibraryContext, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("shift-f10", ShowContextMenu, Some("CastleTaskBrowser")),
        KeyBinding::new("menu", ShowContextMenu, Some("CastleTaskBrowser")),
        KeyBinding::new(
            "shift-f10",
            ShowContextMenu,
            Some("CastleCalendarEntry || CastlePeopleItem"),
        ),
        KeyBinding::new(
            "menu",
            ShowContextMenu,
            Some("CastleCalendarEntry || CastlePeopleItem"),
        ),
        KeyBinding::new("cmd-[", NavigateBack, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("cmd-]", NavigateForward, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("alt-left", NavigateBack, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("alt-right", NavigateForward, Some(FOCUS_REGION_CONTEXT)),
        KeyBinding::new("home", PlaylistQueueFirst, Some("CastlePlaylistQueue")),
        KeyBinding::new("end", PlaylistQueueLast, Some("CastlePlaylistQueue")),
        KeyBinding::new("up", BrowseTask::Row(-1), tasks),
        KeyBinding::new("down", BrowseTask::Row(1), tasks),
        KeyBinding::new("left", BrowseTask::Column(-1), tasks),
        KeyBinding::new("right", BrowseTask::Column(1), tasks),
        KeyBinding::new("home", BrowseTask::First, tasks),
        KeyBinding::new("end", BrowseTask::Last, tasks),
        KeyBinding::new("shift-up", PreviousTask, tasks),
        KeyBinding::new("shift-down", NextTask, tasks),
        KeyBinding::new("shift-left", ReorderTaskLeft, tasks),
        KeyBinding::new("shift-right", ReorderTaskRight, tasks),
        KeyBinding::new("c", CreateTask, tasks),
        KeyBinding::new("enter", OpenTask, Some("CastleTasks > CastleTaskBrowser")),
        KeyBinding::new("e", EditTask, tasks),
        KeyBinding::new("s", SetTaskStatus, tasks),
        KeyBinding::new("x", ToggleTaskDone, tasks),
        KeyBinding::new("cmd-enter", SaveNote, Some("CastleTaskDialog")),
        KeyBinding::new("ctrl-enter", SaveNote, Some("CastleTaskDialog")),
        KeyBinding::new("alt-up", ReorderTaskUp, Some("CastleTaskBrowser")),
        KeyBinding::new("alt-down", ReorderTaskDown, Some("CastleTaskBrowser")),
        KeyBinding::new("alt-left", ReorderTaskLeft, Some("CastleTaskBrowser")),
        KeyBinding::new("alt-right", ReorderTaskRight, Some("CastleTaskBrowser")),
        KeyBinding::new(
            "f",
            TogglePlaylistFullscreen,
            Some(PLAYLIST_FULLSCREEN_CONTEXT),
        ),
        KeyBinding::new("cmd-shift-e", ToggleEdit, None),
        KeyBinding::new("cmd-s", SaveNote, None),
        KeyBinding::new("ctrl-s", SaveNote, Some("CastlePersonEditor")),
        KeyBinding::new("ctrl-s", SaveNote, Some("CastleSheets")),
        KeyBinding::new("ctrl-s", SaveNote, Some("CastleCanvas")),
        KeyBinding::new("escape", Cancel, Some("Castle")),
    ]);
    // Let the calendar move between days before a browser can move its selection.
    cx.bind_keys(
        ["up", "down", "left", "right"]
            .map(|key| KeyBinding::new(key, gpui::NoAction, Some("CastleDatePicker"))),
    );
    let selection = Some("CastleCanvasSelection && !CastleTextInput");
    for (key, large, x, y) in [
        ("left", "shift-left", -1, 0),
        ("right", "shift-right", 1, 0),
        ("up", "shift-up", 0, -1),
        ("down", "shift-down", 0, 1),
    ] {
        cx.bind_keys([
            KeyBinding::new(key, CanvasNudge(x, y), selection),
            KeyBinding::new(large, CanvasNudge(x * 10, y * 10), selection),
        ]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{KeyBindingContextPredicate, KeyContext};

    #[test]
    fn focus_region_bindings_preserve_editable_text_navigation() {
        let binding = KeyBindingContextPredicate::parse(FOCUS_REGION_CONTEXT).unwrap();
        let shell = KeyContext::parse("Castle").unwrap();
        let input = KeyContext::parse("CastleTextInput").unwrap();
        assert!(binding.depth_of(std::slice::from_ref(&shell)).is_some());
        assert!(binding.depth_of(&[shell, input]).is_none());
    }

    #[test]
    fn fullscreen_shortcut_applies_to_the_playlist_and_preserves_filter_typing() {
        let binding = KeyBindingContextPredicate::parse(PLAYLIST_FULLSCREEN_CONTEXT).unwrap();
        let playlist = KeyContext::parse("Castle CastlePlaylistView").unwrap();
        let input = KeyContext::parse("CastleTextInput").unwrap();
        let outside = KeyContext::parse("Castle").unwrap();
        assert!(binding.depth_of(std::slice::from_ref(&playlist)).is_some());
        assert!(binding.depth_of(&[playlist, input]).is_none());
        assert!(binding.depth_of(&[outside]).is_none());
    }
}
