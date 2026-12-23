# Castle 3D

Drop [Lounge Chair.glb](../../examples/3d/Lounge%20Chair.glb) onto a managed
Canvas, or press M and place a media card. Drag over the model to orbit.
Drag the bottom strip to move the card. Select the card to zoom with − and +.
Reset or double-click to return to the initial view. Resize the card with the
usual handles. Each card stores its own yaw, pitch and zoom in the optional
`castle3d` JSON Canvas property. The original attachment stays unchanged.

## Supported inputs

- Self-contained GLB 2.0 with a scene, static triangle primitives, node
  transforms and optional normals, base colors and embedded base-color
  textures using the first UV set. Use uncompressed geometry and PNG or JPEG.
- UTF-8 OBJ with vertices and triangle or convex polygon faces. External
  material libraries and textures are ignored.
- The Canvas media limit is 50 MiB per file. The loader also caps decoded
  geometry at 1.5 million vertices and 2 million triangles. It limits embedded
  textures to 4096 pixels per side and 32 megapixels in total.

This viewer renders static geometry with simple directional lighting.
Animation, skinning, compressed meshes, sparse accessors and full PBR
materials are outside the current feature set.

## Reusing the renderer

`Model::decode` consumes bytes without accessing the filesystem. It applies
the scene hierarchy to produce a static mesh. Keep one `Renderer` per device,
call `upload` once per model, and call `frame` with an `Orbit` and pixel size
when the view changes. Frames are tightly packed BGRA with transparent
backgrounds. Frame readback blocks, so render off the UI thread.
`Model::software_frame` provides a CPU path when Metal is unavailable.

The GPUI adapter lives in `castle_app/src/ui/model_preview.rs`. It owns the
visible frame and coalesces changes while a draw is in flight. Canvas owns
file resolution, selection, gestures and history. For a future editable scene,
retain node transforms separately and draw to a shared GPU target to avoid
per-frame readback.

From the workspace root, render a thumbnail without opening Castle.

```sh
cargo run -p castle-3d --example preview -- 'examples/3d/Lounge Chair.glb' /tmp/chair.png
```

Run `cargo test -p castle-3d` for the portable tests. On a Metal host with
shader compilation available, add `-- --include-ignored` for GPU readback.
