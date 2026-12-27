# Attrea

Attrea keeps the keys to Castle. All but one.

[Play Encounters](index.html?scene=encounters) · [Watch the eight encounters](encounters.mp4) · [Preview the portrait](index.html) · [Watch the portrait reel](showreel.mp4) · [Watch the three new entrances](peeks.mp4) · [Open the model manifest](runtime/Attrea.model3.json)

The white zigzag between her eyes, the castle pin and the key on the viewer’s right identify Attrea even when she is peeking over a window. The eyes move first, then the head. The key lags behind each turn. The two small squares below her left eye stay with her cheek while the pixels on her hair drift.

## In Castle

[Watch Attrea in the native app](castle.mp4) as she follows the pointer through the library, a note, Canvas, Agents and chat.

Select Attrea’s portrait beside search, or open Castle chat on iPhone. Tap the portrait in an empty conversation to alternate between a wink and a knock on the glass. During a response she looks around as the app retrieves information and speaks as text streams in. Her animation follows the chat state locally. It adds nothing to prompts, permissions or conversation history.

Open the library and watch her pull herself up over the bottom edge. She stays for about a minute, breathing, blinking and turning to follow the cursor. Open a note for the right edge, enter Canvas for the left edge, open a board for the ceiling or visit Agents for the screen breach. These visits last 18–20 seconds. After a 55-second break she can return, sometimes for another long stay.

Typing, scrolling and approaching her leave her in place. A click on her silhouette fades her out and passes through to the page. She steps aside for editing, board tools and dialogs. Hide her with **Settings → Interface → Show Attrea**. Reduce Motion keeps her still in chat and turns off visits.

[Library](../../docs/screenshots/attrea-library.png) · [Note](../../docs/screenshots/attrea-note.png) · [Canvas](../../docs/screenshots/attrea-canvas.png) · [Agents](../../docs/screenshots/attrea-agents.png) · [Chat](../../docs/screenshots/attrea-chat.png) · [iPhone layout](../../docs/screenshots/attrea-phone.png)

## Preview

Open `index.html` directly for the SVG version. The local Cubism build at `target/portrait-exports/Attrea-browser/index.html` contains everything needed to play offline, including Merwath’s local Web SDK. Keep that generated file local. With a WebGL 2 context it plays the compiled model, and it falls back to the SVG rig on context loss. Append `?svg` to compare the drawings.

- Move the pointer to direct her gaze. Click or tap her to wink.
- Keys 1 through 5 choose Idle, Smile, Pensive, Stern and Talk. Key 6 runs the showreel. Space pauses playback when the stage has focus outside a control. F toggles full screen. Reduced motion starts paused.
- `?scene=peek` cycles through all four entrances. Choose **Sill**, **Left**, **Right** or **Ceiling** to loop a single take. The arrow keys choose the corresponding edge, with Down for the sill. **Peek again** replays the take. **Cycle all** resumes the sequence.
- `?scene=chat` plays a local, scripted conversation. Try asking about the key or the west tower. Replies animate her mouth silently. Messages stay in memory until you close or reload the page.
- `?transparent&mode=idle` hides the backdrop and controls. Other modes are `smirk`, `sad`, `mad`, `talk` and `showreel`.

The website demonstrates placements for the Castle app. It has no connection to a library, chat service or native app window. The slider adds slow displaced strips at the edges in the browser. The runtime model itself carries the moving pixels, bob, fringe and key. The preview uses no audio.

## Encounters

Open [Encounters](index.html?scene=encounters) to cycle through all eight takes. Select a symbol or use keys 1 through 8 to loop one. Left and Right change the take. R replays it, the two arrows beside the title toggle cycling, and Escape returns to Portrait. A paused selection holds a representative frame.

| Take | What to try | Motion group |
| --- | --- | --- |
| [Screen breach](index.html?scene=encounters&act=breach) | Watch the two hands pull the seam apart. Move the pointer as her eyes turn back to you. | Breach |
| [Caught watching](index.html?scene=encounters&act=caught) | Approach her on the right, or tap. She vanishes and comes back for one more look. | Caught |
| [Knocking on glass](index.html?scene=encounters&act=knock) | Tap anywhere in the scene after two knocks. Try staying silent on the next pass. | Knock |
| [Cursor thief](index.html?scene=encounters&act=thief) | Move the pointer as she arrives, then move it again before she throws the copy. The system pointer stays under your control. | Thief |
| [Gravity failure](index.html?scene=encounters&act=gravity) | Watch her hands let go one at a time. | Gravity |
| [Sleeping on the toolbar](index.html?scene=encounters&act=sleep) | Tap after her first nod to wake her. | Sleep |
| [The duplicate](index.html?scene=encounters&act=duplicate) | Watch both edges as the two Attreas notice each other. | Duplicate |
| [The missing key](index.html?scene=encounters&act=key) | Follow the key from her barrette to the door. | Key |

[Quiet visits](index.html?scene=encounters&ambient) is a separate, opt-in preview. The first visit is Caught watching. After each visit Attrea waits for 90 seconds of visible, unpaused inactivity. The next visit is Sleep. Moving the pointer, pressing a key, tapping or scrolling resets that wait. Turn cycling on to skip the waits. All eight takes are available manually from the start.

This mode alone stores a local counter, `castle.attrea.familiarity`, capped at six. Approaching, knocking back or waking her counts once per visit. From Stranger she becomes an Acquaintance at one response, Companion at three and Keeper at six. Each stage adds more encounters to her quiet rotation. If storage is unavailable, the count lasts for the current page. No content or pointer positions are saved.

### Playing the animation in a host

Add `&transparent` to an encounter link to hide the scene controls and backdrop. Use a click-through layer in the embedding host. The transparent player keeps the screen effects, skips the input target and plays the scripted timing. The [motion files](runtime/Attrea.model3.json) contain the primary actor's performance. They play once at 60 fps. Reset the placement, key and hand controls to their defaults when interrupting a take.

The model owns the forearm, sleeve, wrist, three hand drawings, widening eyes and detachable key. [The shared choreography](encounters.js) drives both the exported keys and the interactive takes. [The browser](theater.js) handles early reactions and [draws scenery](effects.js) in the actor's 1254-unit coordinate system. The slit, overlapping fingertips, ripple rings, pointer copy, ledge, toolbar and door live in those layers. The second Attrea is an independent SVG instance with its own gaze, eyelids and masks. The browser also moves the canvas during the fall and the exit through the door.

## Window animations

Each entrance lasts eight seconds. Attrea looks around the left side in two steps, ducks back on the right, and hangs upside down from the ceiling. Her key swings toward the floor. The stage inverts the placement transform for pointer tracking.

| Clip | Preview | Align the square canvas | Static fallback |
| --- | --- | --- | --- |
| PeekSill | [Sill](index.html?scene=peek&edge=sill) | Bottom edge on the sill | [Row 790](art/peek.png) |
| PeekLeft | [Left](index.html?scene=peek&edge=left) | Right edge against the window’s left side | [Column 838](art/peek-left.png) |
| PeekRight | [Right](index.html?scene=peek&edge=right) | Left edge against the window’s right side | [Column 56](art/peek-right.png) |
| PeekCeiling | [Ceiling](index.html?scene=peek&edge=ceiling) | Top edge under the ceiling | [Row 56](art/peek-ceiling.png) |

Add `&transparent` to an entrance URL for a square overlay. The model animates the whole entrance with `ParamPeekX`, `ParamPeekY` and `ParamPeekAngle`. Clip at the canvas bounds and reset these three parameters to zero when returning to portrait mode. The full preview places [fingertips](grip.svg) over the edge separately so they can overlap the window. The static fallbacks include the fingers and the transparent player omits them.

## Assets

| File | Use |
| --- | --- |
| [art/attrea.png](art/attrea.png) | Transparent neutral bust at 1254 × 1254 |
| [art/avatar.png](art/avatar.png) | 96 × 96 avatar. The five 224 × 224 expression images use a tighter face crop. |
| [art/peek.png](art/peek.png) | Transparent 1254 × 846 peek. Align row 790 with the sill. The fingers extend below it. |
| [attrea.psd](attrea.psd) | Clipped master with 24 visible layers, four hidden facial alternates and five hidden arm and key layers |
| [source/attrea-import.psd](source/attrea-import.psd) | Import copy with the full irises. In a new editor project, clip each iris to the sclera with the matching Near or Far prefix. Near is on the viewer’s right. |
| [model.js](model.js) | Vector artwork, transforms, eye masks and alternate poses in Merwath’s drawing interface |
| [hands.js](hands.js) | Sleeve, hand shapes, loose key and elbow placement shared by the SVG and Cubism exports |
| [source/rig.cjs](source/rig.cjs) | Cubism mesh grids, warp hierarchy, parameter ranges and keyforms in PSD coordinates |
| [runtime](runtime/) | Keep the manifest, binary, texture, display information, physics, nineteen motions and three expressions together. |

The Live2D build uses 31 ArtMeshes, ten warps and a 2048 × 2048 texture. Twelve controls drive the pose and face. Three control placement and eleven control the new eye, hand and key gestures. Physics owns `ParamHairFront` for the fringe, `ParamHairSide` for the bob and detached pixels, and `ParamHairBack` for the key. The browser maps Merwath’s continuous pose to these controls. The runtime also includes six 12-second performances, a seventh review loop and the Pleased, Stern and Worried expression presets.

## Rebuild

The authoring scripts use the sibling Merwath checkout and its installed portrait dependencies. Pass another Merwath root as the first argument of each `source/*.cjs` command below if needed. Start in Castle’s root. Regenerating the PSD replaces it with the current vector drawing, so keep any hand-edited copy separately.

```sh
leaders=../merwath/assets/leaders
node resources/attrea/source/export.cjs
node resources/attrea/source/cubism.cjs
node resources/attrea/source/preview.cjs
```

Castle uses the standalone [live2d-portrait crate](../../crates/live2d_portrait/README.md) with its `attrea` feature. The crate embeds Attrea’s SVG layers and the linear parameter tracks in her Live2D motion files. The Rust player evaluates each pose, rotates the pointer into the local coordinates of the face, and draws the parts on a fresh transparent surface at display resolution. The pupils have separate eyelid masks. No browser, SDK or network connection is needed at runtime.

After changing the drawing, avatar or choreography, regenerate the native assets with Node. Rebuild the motion files with the Cubism exporter above first if the choreography changes. The native exporter writes the SVG layers and copies the runtime tracks and avatar to `crates/live2d_portrait/assets/attrea/`. Its `--check` mode verifies that the crate matches the authoring files without writing anything.

```sh
node resources/attrea/source/native.cjs
node resources/attrea/source/native.cjs --check
cargo test --locked -p live2d-portrait --all-features
cargo test --locked -p castle-app attrea
```

The preview builder reads the local `apps/client/cubism/sdk.js` from Merwath. The SDK stays outside the tracked assets. To serve the offline build on this machine, run `python3 -m http.server 4318 --bind 127.0.0.1 --directory target/portrait-exports/Attrea-browser`. The SVG site can be served directly from `resources/attrea`.

To check the rebuild, use a fresh destination for each render. The movie and Core checks need FFmpeg and Playwright Chromium with WebGL 2.

```sh
npm test --prefix "$leaders"
node "$leaders/live/check.cjs" resources/attrea/model.js
node --test resources/attrea/source/*.test.cjs
mkdir -p target/portrait-exports
review=$(mktemp -d target/portrait-exports/attrea.XXXXXX)
node "$leaders/live/render.cjs" "$review/art" --jobs=3 --movie resources/attrea/port.json
node "$leaders/studio/runtime.cjs" resources/attrea/runtime/Attrea.model3.json "$review/core" --movie
```

Inspect `art/attrea/proof.png`, `art/attrea/complete.json`, `core/controls.json` and `core/showreel.mp4` inside the new review directory. The import copy comes from `art/attrea/import.psd`. The portrait reel comes from the Core pass. The 24-second window reel shows the browser’s Live2D animations with the window and hands. The 65-second encounter reel was captured from the Live2D browser player with a response to Knock.

Merwath’s Extritto compiler writes the runtime model directly from the layered painting and scripted rig. There is no Cubism Editor `.cmo3` project. The Web SDK accepted the binary and both pupil masks, and all 29 parameters moved the expected parts. Headless Chromium exercised the scenes, pause, controls, offline playback, small views and WebGL fallback. The GPUI screenshots above were captured separately in Castle with a temporary project. Native Viewer and Editor import remain unverified.

See [art notes](source/art-notes.md) for design references and prompts.
