# Attrea

Attrea keeps the keys to Castle. All but one.

[Preview the portrait](index.html) · [Watch the portrait reel](showreel.mp4) · [Watch the three new entrances](peeks.mp4) · [Open the model manifest](runtime/Attrea.model3.json)

The white zigzag between her eyes, the castle pin and the key on the viewer’s right identify Attrea even when she is peeking over a window. The eyes move first, then the head. The key lags behind each turn. The two small squares below her left eye stay with her cheek while the pixels on her hair drift.

## Preview

Open `index.html` directly for the SVG version. The local Cubism build at `target/portrait-exports/Attrea-browser/index.html` contains everything needed to play offline, including Merwath’s local Web SDK. Keep that generated file local. With a WebGL 2 context it plays the compiled model, and it falls back to the SVG rig on context loss. Append `?svg` to compare the drawings.

- Move the pointer to direct her gaze. Click or tap her to wink.
- Keys 1 through 5 choose Idle, Smile, Pensive, Stern and Talk. Key 6 runs the showreel. Space pauses playback when the stage has focus outside a control. F toggles full screen. Reduced motion starts paused.
- `?scene=peek` cycles through all four entrances. Choose **Sill**, **Left**, **Right** or **Ceiling** to loop a single take. The arrow keys choose the corresponding edge, with Down for the sill. **Peek again** replays the take. **Cycle all** resumes the sequence.
- `?scene=chat` plays a local, scripted conversation. Try asking about the key or the west tower. Replies animate her mouth silently. Messages stay in memory until you close or reload the page.
- `?transparent&mode=idle` hides the backdrop and controls. Other modes are `smirk`, `sad`, `mad`, `talk` and `showreel`.

The website demonstrates placements for the Castle app. It has no connection to a library, chat service or native app window. The slider adds slow displaced strips at the edges in the browser. The runtime model itself carries the moving pixels, bob, fringe and key. The preview uses no audio.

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
| [attrea.psd](attrea.psd) | Clipped master with 24 visible layers and four hidden mouth and eyelash alternates |
| [source/attrea-import.psd](source/attrea-import.psd) | Import copy with the full irises. In a new editor project, clip each iris to the sclera with the matching Near or Far prefix. Near is on the viewer’s right. |
| [model.js](model.js) | Vector artwork, transforms, eye masks and alternate poses in Merwath’s drawing interface |
| [source/rig.cjs](source/rig.cjs) | Cubism mesh grids, warp hierarchy, parameter ranges and keyforms in PSD coordinates |
| [runtime](runtime/) | Keep the manifest, binary, texture, display information, physics, eleven motions and three expressions together. |

The Live2D build uses 26 ArtMeshes, seven warps and a 2048 × 2048 texture. Twelve controls drive the pose and face. Three control placement. Physics owns `ParamHairFront` for the fringe, `ParamHairSide` for the bob and detached pixels, and `ParamHairBack` for the key. The browser maps Merwath’s continuous pose to these controls. The runtime also includes six 12-second performances, a seventh review loop and the Pleased, Stern and Worried expression presets.

## Rebuild

The authoring scripts use the sibling Merwath checkout and its installed portrait dependencies. Pass another Merwath root as the first argument of each `source/*.cjs` command below if needed. Start in Castle’s root. Regenerating the PSD replaces it with the current vector drawing, so keep any hand-edited copy separately.

```sh
leaders=../merwath/assets/leaders
node resources/attrea/source/export.cjs
node resources/attrea/source/cubism.cjs
node resources/attrea/source/preview.cjs
```

The preview builder reads the local `apps/client/cubism/sdk.js` from Merwath. The SDK stays outside the tracked assets. To serve the offline build on this machine, run `python3 -m http.server 4318 --bind 127.0.0.1 --directory target/portrait-exports/Attrea-browser`. The SVG site can be served directly from `resources/attrea`.

To check the rebuild, use a fresh destination for each render. The movie and Core checks need FFmpeg and Playwright Chromium with WebGL 2.

```sh
npm test --prefix "$leaders"
node "$leaders/live/check.cjs" resources/attrea/model.js
node --test resources/attrea/source/peek.test.cjs
mkdir -p target/portrait-exports
review=$(mktemp -d target/portrait-exports/attrea.XXXXXX)
node "$leaders/live/render.cjs" "$review/art" --jobs=3 --movie resources/attrea/port.json
node "$leaders/studio/runtime.cjs" resources/attrea/runtime/Attrea.model3.json "$review/core" --movie
```

Inspect `art/attrea/proof.png`, `art/attrea/complete.json`, `core/controls.json` and `core/showreel.mp4` inside the new review directory. The import copy comes from `art/attrea/import.psd`. The portrait reel comes from the Core pass. The 24-second window reel shows the browser’s Live2D animations with the window and hands.

Merwath’s Extritto compiler writes the runtime model directly from the layered painting and scripted rig. There is no Cubism Editor `.cmo3` project. The Web SDK accepted the binary and both pupil masks, and all 18 parameters moved the expected parts. Headless Chromium exercised the scenes, pause, controls, offline playback, small views and WebGL fallback. Native Viewer, Editor import and GPUI integration were outside this browser review.

See [art notes](source/art-notes.md) for design references and prompts.
