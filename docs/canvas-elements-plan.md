# Extending Canvas with interactive elements

Castle separates the JSON Canvas node, its resolved content and its frame.
The board owns geometry, selection, grouping, connectors, color, focus,
history and persistence. A widget supplies content and may own an interactive
view. The [app guide](../crates/castle_app/README.md#canvas) covers controls.

To try the map and field tally together, include the
[Field visits board](../examples/canvas/field_visits.canvas) in the `canvas/`
directory of a [project import](../README.md#portable-project-files). In Canvas, choose
**Field visits** and select **Interact** on the tally to count conversations
while the map shows a preview of the three stops.

![Field visits with an active tally and a map preview](images/canvas-field-visits.png)

## Choose a representation

| Stored node | Castle presentation |
| --- | --- |
| `text` | Markdown with inline editing and grouped typing undo |
| `file` | Image, PDF, 3D model, task, note or unresolved file |
| `link` | Web preview with an optional temporary browser |
| `group` | Spatial frame with membership determined at drag start |
| `text` with `castleElement` | Registered widget or a read-only placeholder |

Use a file node for a reference to a library record or an asset. For example,
a future person card could resolve from a note. Introduce a widget when
a card owns structured data such as a set of named locations. The existing
`castle3d` property and `castleRelation` edges stay in their original format.

[Resolution](../crates/castle_app/src/ui/canvas/elements/resolve.rs) checks
the reserved property before falling back to Markdown. Media takes precedence
over a library lookup. A fresh snapshot can resolve a missing file as a task
or a note. Find uses the same lookup, including for offscreen nodes.

## Add a native widget

1. Create a module under [elements](../crates/castle_app/src/ui/canvas/elements/).
   Define a stable, namespaced identifier and a positive data version. Implement
   `Widget` with a default object, validation, an `InsertSpec`, optional search
   terms, a lightweight preview and a constructor for an `Instance`. The
   [map](../crates/castle_app/src/ui/canvas/elements/map.rs) separates
   [pin operations](../crates/castle_app/src/ui/canvas/elements/map/pins.rs)
   from the map surface.
2. Register the immutable definition in
   [`registry::widgets`](../crates/castle_app/src/ui/canvas/elements/registry.rs).
   The picker reads its title, icon and size from the spec. A wire label opts
   into insertion from a connector. Check the registry test for duplicate IDs
   and shortcuts.
3. Draw the body inside the common [frame](../crates/castle_app/src/ui/canvas/frame.rs).
   Keep previews local and cheap. Mount entities and subscriptions only on
   activation. Keep them with the instance so switching widgets, undoing or
   closing a board releases them. A fully offscreen widget is released after
   a drag or draft finishes. There is at most one live widget per board.
4. Send content changes through [`edit_widget`](../crates/castle_app/src/ui/canvas/elements.rs).
   Supply the target node ID and patch the current JSON. The host checks the
   live selection, kind, version, widget data and serialized document before
   recording history. Failed edits leave the board unchanged. Use
   [`widget_form`](../crates/castle_app/src/ui/canvas/elements/form.rs) for
   multi-field drafts. Invalid input stays visible and blocks navigation.
5. Test creation, wired creation, search, cancellation, duplicate, undo,
   round-trip, bad data and unsupported versions. See the [interaction
   tests](../crates/castle_app/src/ui/canvas/interaction_tests/widgets.rs).
   Run `cargo xtask check` and check touch and trackpad behavior on device.

## Portable data

```json
{
  "nodes": [{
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
  }],
  "edges": []
}
```

The [core helpers](../crates/castle_core/src/canvas/element.rs) expose a
borrowed envelope and patch only the data object. Keep unknown fields even
inside nested objects. The caption stays in `text` for ordinary readers.
A reader that drops custom properties can retain only the caption.
Opening, moving and exporting a card never migrate its contents. An unknown
ID, unsupported version, malformed envelope or invalid payload displays a
reason and the caption. Board operations still preserve the original JSON
value. Whitespace and key order can change.

Map version 1 accepts up to 512 pins with distinct local IDs, nonempty
labels, finite latitudes within ±90° and longitudes within ±180°. A copy
can keep its internal pin IDs because each edit targets a specific node.
Coordinates are included in exports. Board limits still apply, including
8 MiB and 10,000 combined nodes and edges.

The [Pinned location card](../crates/castle_app/src/ui/canvas/map_card.rs)
uses the same version with one pin and a saved `zoom` level. The optional
`zoomFraction` preserves intermediate zoom levels. Panning moves the pin,
and the saved view keeps drawings aligned with the map. A **Map** widget
keeps its camera local even when it contains just one pin.

## Input and history

- An inactive widget moves with the board. Activating it transfers focus.
  The title, handles and connectors stay under board control. Escape cancels
  any drag, exits the widget and clears the selection. An open form handles
  Escape first and returns focus to the widget.
- A live instance can identify its input surface and handle native gestures.
  The map claims wheel and pinch over its body. The shared
  [MapView](../crates/castle_app/src/ui/map.rs) supplies projection,
  camera, tile cache, attribution and marker selection. Pin editing is
  opt-in so the People map keeps its existing behavior.
- Widget camera changes, marker selection and tile arrival are transient. Pin
  drag previews remain local until release. A completed edit, including
  creating a card together with a connector, takes one undo step.
  [Model orbit](../crates/castle_app/src/ui/canvas/model.rs) uses the
  `BodyDrag` interface and the same validated card commit.
- Boards use revision-checked saves in the open project. Task commands
  still write to the library separately.

## Sync rollout

Upgrade the [server](../crates/castle_server/src/store.rs) before enabling
synced projects to edit widgets. Older servers can splice independent pin
coordinates through line-based merging. The [sync rules](../crates/castle_sync/src/lib.rs)
check the base and both descendants for a Canvas path and widget metadata.
Equal and one-sided changes still merge. Different simultaneous content
edits require review of the entire board, even for unrelated cards. Manual
resolution retains the chosen version intact. A future merge by stable node
and edge IDs could reduce conflicts while preserving each widget as a unit.

## Declarative packages

The bundled [Field tally](../crates/castle_app/src/ui/canvas/elements/field-tally.json)
exercises the [package adapter](../crates/castle_app/src/ui/canvas/elements/package.rs).
API version 1 declares a bounded integer, initial value and up to four step
buttons. Castle draws the controls, checks the range and arithmetic, limits
action frequency and accepts up to 4 KiB each for manifest and data. A
package can update only its declared field. Package IDs must be publisher
qualified. Castle reserves `castle.*` for built-ins.

Registration is build-time only. A document carries data and a reference
to a definition. It cannot register a package, run scripts or grant access
to files, the library or the network. External installation, permissions and
a public plugin SDK remain future work.
