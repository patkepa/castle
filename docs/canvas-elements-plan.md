# Extending Canvas with interactive elements

**Proposal · 23 December 2026**

Keep the current board and JSON Canvas format. Give each kind of content a
small definition that Castle registers once. Prove the design with the
existing 3D model card, then add a native map with named pins. A second,
much smaller element should show how a plugin could use the same controls
and edit history.

**Success means a developer can add a new widget in its own module, register
it, and write its tests.** Moving, resizing, connecting, grouping, duplicating,
finding, saving and undoing should already work. Adding that widget should
require no new branches in the board's gesture handlers or menus.

## Delivery order

Each step can land separately. The first three keep the file format unchanged.

| Step | Work | Ready when |
| --- | --- | --- |
| 1. Centralize resolution | Add `elements/registry.rs` and `resolve.rs`. Replace repeated classification in `card_view.rs`, `find.rs` and task lookup. | A fixture for each existing card resolves consistently across rendering, Find, activation and the inspector. A changed snapshot can turn a missing file into a note or task. |
| 2. Extract the frame and input routing | Split the frame out of `card_view.rs`. Move the model-specific part of `gestures.rs` into the model definition. Route wheel, native gestures and keyboard focus through the host. | Orbit, reset and footer drag work as today. Cancel leaves no edit. An orbit undoes in one step. |
| 3. Consolidate insertion and edits | Wire `view.rs`, `context_menu.rs`, `surface.rs` and `cards.rs` to insertion specs. Adapt existing editors incrementally, starting with the model and preserving Markdown typing history. | Every entry point applies the same availability checks. Creating a connected card undoes in one step. Existing task relations and browser sessions still work. |
| 4. Add portable widget data | Add the property helpers, unavailable card, compatibility fixtures and sync rule below. Exercise a test-only widget through the registry. | Disabled and newer widgets survive edits on another device. Conflict review keeps the chosen version intact. |
| 5. Ship Map | Add `elements/map/`, adapt the shared map surface and expose **Add element**. | The Atlas workflow below passes with a mouse, keyboard and touch, including offline use and standalone export. |
| 6. Evaluate plugins | Build the field tally described below as a test package. | Its author needs no changes to board code. Disabling it and reopening the file preserves the tally. |

## What this looks like on a board

On the Neighborhood Atlas board, drag a connector from the research plan
into empty space, choose **Add element → Map**, and name it *Field visits*.
Add two locations, Market and Park. Find the map by typing “Park”. Place it
inside the research group and move them together. Duplicate it to plan a second
visit, change a pin on the copy, then undo that change. The original stays
intact throughout.

When browsing the board, dragging the card moves it and scrolling zooms the
board. Choose **Interact** to pan inside the map. Its header still moves the
card. **Done** or Escape returns control to the board. Exploring the map
creates no edits. A device without the map renderer can still show the
caption and preserve the pins.

## Keep storage and presentation separate

[Canvas in castle_core](../crates/castle_core/src/canvas.rs) accepts four
node types. It already round-trips extra properties on documents, nodes and
edges. Castle gets several different cards from a single file node today.
Keep that distinction explicit.

| Stored node | What Castle resolves | Behavior to preserve |
| --- | --- | --- |
| `text` | Markdown | Inline editing, grouped typing undo, layout at fractional zoom |
| `file` pointing to a note | Note, task or unresolved file | Heading navigation, live task controls, missing-file fallback |
| `file` pointing to media | Image, PDF or 3D model | Image panning, opening assets, model orbit and its existing `castle3d` property |
| `link` | Web preview or browser | Temporary navigation, platform fallback, existing preview and browser limits |
| `group` | Spatial frame | Background, paint order, membership fixed at drag start |
| Proposed `text` with `castleElement` | Map, other registered widget or unavailable widget | Caption in ordinary readers, structured state in Castle |

Use the simplest representation that fits. A future person card could resolve
from a note. A new media format belongs in the existing import and validation
path. A map with several independently editable pins needs its own data.
Leave today's nodes and `castleRelation` edges in their current format.

### A proposed map file

```json
{
  "nodes": [
    {
      "id": "sites", "type": "text",
      "x": 80, "y": 40, "width": 480, "height": 320,
      "text": "Field visits",
      "castleElement": {
        "kind": "castle.map",
        "version": 1,
        "data": {
          "pins": [
            {"id": "p1", "label": "Market", "latitude": 52.23, "longitude": 21.01},
            {"id": "p2", "label": "Park", "latitude": 52.21, "longitude": 21.03}
          ]
        }
      }
    }
  ],
  "edges": []
}
```

- `text` is the user-owned caption and the portable fallback. Use it as the
  widget title. Preserve edits to it made in another reader. Pin labels are
  searchable in Castle without duplicating them in the caption.
- `kind` is a stable identifier. Reserve `castle.*` for built-ins and use
  publisher-qualified IDs for plugins. `version` describes this kind's data.
  Any future plugin API version belongs to the installed package.
- Keep the original JSON as the source for writes. Decode into a typed view,
  patch only the fields an edit owns, and preserve unknown fields even inside
  pins. Read supported older versions in memory. Persist an upgrade only on
  an explicit edit of that widget, in the same undo step. Opening, moving and
  exporting a card never migrate it.
- If the definition is missing, disabled, too new or has invalid data, show
  the caption and a reason. Disable content actions, keep ordinary board
  operations available and preserve the original property. Never interpret
  that card as editable Markdown by accident. The existing base document
  checks, including positive bounds, valid edges, 8 MiB and 10,000 combined
  nodes and edges, still apply.
- A reader that drops custom properties can retain only the caption. Castle
  preserves JSON values. Formatting and key order may change.

## One place to define an element

Start with a static registry in a new `elements/` module under
[`ui/canvas`](../crates/castle_app/src/ui/canvas/). Keep definitions
immutable. A card's mutable state belongs to the open board.
Use ordinary Rust functions and small typed structs for built-ins. Keep the
internal GPUI interface private while it evolves.

| Part | Responsibility |
| --- | --- |
| `ElementDefinition` | Stable ID, supported data versions, label, icon, input behavior, validation, search terms, body, optional inspector and activation |
| `InsertSpec` | Creation flow, availability, shortcut, default size, placement hint and eligible menus. One media picker can create several element kinds. |
| `resolve(node, snapshot)` | Pure lookup shared by rendering, inspector, activation, Find and connection rules. Returns the definition and its read-only content or a fallback reason. |
| Card frame | Board position, clipping, zoom, selection, color, handles, ports, common inspector actions and accessibility focus |
| Element instance | Optional live view, subscriptions, temporary gesture state and cached previews. Allocate only when needed. |
| Board edit handler | Validates proposed changes, owns history and persistence, and delegates approved library actions to the runtime |

### Resolving a card

On a text node, check for the reserved property before using Markdown.
For files, resolve supported media, then a task note, another note, or
an unresolved file. Keep links and groups
on their existing paths. A plugin cannot claim an existing built-in type.
Reject duplicate registrations. Dispatch new widgets by ID so each new kind
doesn't expand `CanvasNodeKind`, `PlacementTool` or `CardPurpose`. Cache
decoded widget data by node ID and content revision. Invalidate library
lookups when the snapshot changes. Find should use the same search terms
for an offscreen card without mounting a view.

### Inserting a card

Keep frequently used tools and shortcuts. Use a searchable
**Add element** menu for the longer list. The toolbar, keyboard, context menu
and connector drop menu should all query the same insertion rules. Check
availability again at execution. For example, the toolbar hides task creation
on standalone files, but the `K` shortcut currently selects the task tool
directly. Route both through the managed-board check. Keep task-specific wire
choices when the source is a task. Canceling a picker creates neither a node
nor a dangling edge.

### Crate boundaries

Put access to `castleElement` and safe property updates in
`castle_core/src/canvas/element.rs`, re-exported through `castle_runtime`.
Keep widget-specific decoding and validation next to its definition in a
GPUI-free module. The app supplies a read-only view of relevant data and
receives proposed actions. The project still stores one `.canvas` file. This
needs no database migration, new transport types or separate widget files.

### Adding the next widget

1. Define its data, version reader, validation and edits in one module.
   Each edit takes the current data and returns a candidate update or an
   error. Use typed operations such as `MovePin(id, coordinate)`.
2. Provide a preview, search terms and optional inspector or interactive
   view. The host supplies bounds, zoom, focus and a way to emit actions.
   A static card needs no permanent view or gesture handler.
3. Register the definition and its insertion spec together. Run the same
   tests for every definition covering creation, duplicate, Find, undo,
   round-trip, missing dependencies and unsupported versions.

## How interaction works

The board currently captures wheel events in
[`surface.rs`](../crates/castle_app/src/ui/canvas/surface.rs). Native pan and
pinch also enter through [`magnify.rs`](../crates/castle_app/src/ui/canvas/magnify.rs).
Choose an input owner before dispatching to a card. Keep that owner until
release or cancellation, even when the pointer leaves the card.

| Where the gesture starts | Who handles it |
| --- | --- |
| Dialog, inspector, text field or floating control | The foreground control, including its keyboard shortcuts |
| Placement, wire, resize handle, card header, space-drag or middle mouse | The board, even over interactive content |
| Inactive widget body | The board selects or moves it. Double-click, keyboard activation or **Interact** enters the widget. |
| Active widget body | The widget receives local coordinates and the gestures it declares, including wheel and pinch for a map. The board ignores those events. |
| Elsewhere on the board | Finish or cancel the active interaction, then use ordinary board behavior |

Keep one keyboard focus owner. Exclude focused widget controls from board
delete, nudge and tool shortcuts. Escape cancels a draft or gesture first,
then exits interaction and restores board focus. Provide visible touch
controls and a keyboard path for each action. Cancel capture on focus loss,
deletion, history navigation and board changes. Preserve existing direct
actions such as task checkboxes, model orbit with a draggable footer, and
several open browsers. Only the focused surface owns a given input.

### Separate an edit from a view update

| Change | Owner and effect |
| --- | --- |
| Hover, tile arrival, map pan, marker selection, temporary browser URL | Local view state. Redraw only. |
| Drag in progress, inspector form | Temporary preview or draft. Participate in the board's apply, revert and leave checks. |
| Move a pin, resize a card, finish an orbit, insert a node with a wire | One board edit and one undo step. Keep the existing typing batches for Markdown. |
| Complete a task or change a task relation | Existing runtime task command. Task records remain authoritative. Board undo cannot reverse a separate library write. |

For example, dragging a pin previews its location locally. On release the
map proposes a move by pin ID. The host checks the open board and node,
validates both coordinates together, and prepares the changed property.
Reject stale, invalid, oversized and unchanged edits before recording history.
Use [`OpenCanvas::remember` and `change_canvas`](../crates/castle_app/src/ui/canvas.rs)
once for a successful edit. Reuse revision-checked autosave for managed
boards and explicit export or discard for standalone files. Undo and redo
reconcile the live view against the restored data.

Replace the assumption in `field_for` that every selected node has a single
editable string. Give the inspector a common draft interface for checking
changes, applying, reverting and focusing. Wrap the existing text input,
let a map use a multi-field form, and allow unavailable cards to omit an
editor. A failed validation keeps the draft visible and blocks navigation.

Keep graph references in standard edges. The board assigns new node IDs on
duplicate and remaps internal edges. Pin IDs are local to the node, so a
duplicate can keep those IDs while receiving independent data and view state.
Keep managed task-relation reconciliation separate from ordinary connectors.

### Bound the lifetime of live views

Use the [spatial index](../crates/castle_app/src/ui/canvas/spatial.rs) and
exact clipping before starting work. A candidate can still be offscreen.
At small sizes show a title and summary. For visible inactive widgets use a
lightweight preview. Mount a live map only on activation and suspend it
when it leaves the viewport. Keep drafts with the board so a preview can
be evicted without losing work.

Key asynchronous work by library epoch, board instance, node ID and content
generation. Cancel subscriptions and pending work on replacement, removal
or board exit. Ignore late replies, including those for an ID restored by
undo. Keep resource budgets per board so a hundred map cards cannot start a
hundred tile queues. Retain the current browser and preview limits.

## Protect concurrent edits

A local check with `JsonCanvas`, `CanvasLibrary` and `CanvasDocument` confirmed
that the sample survived a move, managed save, reopen and standalone export.
Changing the node's `type` to `map` failed to parse. The parser also preserved
an unknown widget and invalid pin data as opaque JSON, so the widget needs
to validate its own fields before use.

The project stores `.canvas` as text. `JsonCanvas::serialize` writes each pin
field on a separate line. In a test starting from Market at
`(52.23, 21.01)`, one edit changed latitude to `52.25`, another changed
longitude to `21.07`. The current line merge produced `(52.25, 21.07)`,
a point neither side chose. With competing renames added, choosing one
version during conflict review still combined the coordinates.

Before shipping structured widgets on synced projects, handle both
[`reconcile` and `resolve_overlap`](../crates/castle_sync/src/lib.rs).
Keep equal and one-sided changes automatic. When both sides change content
differently and any version of the canvas contains `castleElement`, send
the file to conflict review and keep the chosen content intact. Inspect
base and both descendants to cover deletion and renames. Use a small JSON
check in `castle_sync` to avoid a dependency cycle with `castle_core`.

This conservative first rule also sends edits to unrelated cards on that
board to review. Leave ordinary boards on their current path. A later
merge by stable node and edge IDs can reduce conflicts while keeping each
widget's state together. The [server](../crates/castle_server/src/store.rs)
runs both paths, so the server update needs to precede synced rollout.

## First new element — Map

Reuse [`MapView`](../crates/castle_app/src/ui/map.rs) and its projection,
camera, tile cache, attribution, fit controls and marker selection. Follow
the [People map](../crates/castle_app/src/ui/people/map.rs) example of
supplying stable markers and listening for selection. Give each active map
its own camera. Keep the People view independent.

- Start with a caption and a list of named coordinates. Add, rename, move
  and remove pins. Support coordinate entry and map placement by adding
  screen-to-coordinate conversion to `ui/map/model.rs`. Validate unique
  IDs, finite latitude within ±90° and longitude within ±180°. Keep a
  keyboard-accessible location list with **Focus pin** and **Fit all**.
- Fit the pins initially. Keep pan, zoom and selection temporary. A passive
  preview can plot markers against a neutral background and list labels
  without requesting tiles. Fetch basemap tiles only for the active map.
  Keep pins and the list usable if tiles fail. Use the same behavior on
  managed and standalone boards.
- Make clear that exporting the card includes exact coordinates. A later
  managed-board feature could reference People or notes by stable ID.
  Resolve those references locally, show missing sources and require an
  explicit choice to copy private coordinates into the exported document.
  Defer geocoding, routes and connections to individual pins.

## A path to plugins

After the native map, add one adapter that turns declarative packages into
registered definitions. Try a **Field tally** package for the Atlas board.
It declares an ID, API and data versions, an integer field, a label and two
buttons. Pressing **+** requests an increment of that card's count.
Castle validates the request, updates
the display and records one undo step. A test registers the package without
adding a special counter case to the host.

Install and enable packages separately from documents. A canvas carries only
an ID, version, data and caption. Opening, syncing or previewing a file
cannot install or execute plugin code. Castle renders the allowed controls,
limits payload size and action frequency, and permits changes only to the
instance's declared fields. Keep project access, file paths, network access,
native views and arbitrary scripts outside this first API. If later widgets
need custom code, evaluate an isolated runtime, permissions, resource limits
and platform support against concrete use cases before publishing an SDK.

## Verification before release

- Run `cargo xtask test native` for JSON round trips, migration, managed save
  and retry, standalone export, stale revisions and two-replica conflicts.
  Include unknown nested properties, malformed payloads, future versions
  and edits that would exceed the document limits.
- Extend the [GPUI interaction tests](../crates/castle_app/src/ui/canvas/interaction_tests.rs)
  and run `cargo xtask check-gpui`. Test focus, cancellation mid-drag,
  resize and wire priority, undo during pending work, switching boards and
  deleting a widget while tiles load. Use a fake tile loader.
- Compare the existing `canvas_zoom_draw_times` release probe before and
  after the refactor. Add a scene with 100 maps. Require zero tile requests
  during passive board navigation and at most one live Canvas map. Verify
  no new work per offscreen card while panning.
- Check Mac, iPad and iPhone with a copy of the Atlas fixture. Use GPUI Kit
  for ordinary controls, `metrics()` and `policy()` for shared layout and
  behavior, and the existing phone shell for phone-specific navigation.
  Verify physical trackpad and touch input separately. Finish with
  `cargo xtask check`.
