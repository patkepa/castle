# Brick

Brick is a proposed new look for Castle, worked out as a mockup you can click
through. None of it is in the app yet.

![The home screen: a white castle standing on a wall of notes](home.png)

## Open the mockup

```sh
open docs/design/brick/mockup.html
```

The mockup is one self-contained file. It has only been tested in Safari's
engine, so use Safari if something looks off.

The buttons along the top play key moments, such as finishing a task or losing
the connection. **Glitch** sets how strong the effects are, and it starts at Off
when the system asks for reduced motion.

- Move the pointer over the castle.
- Click a note, then press Esc to go back home.
- Use the arrow keys to move the white block, Enter to open what it is on, and
  1 to 6 to switch sections.
- Press **Finish a task** and watch the crack in the waiting task close.
- Switch to another app with the mockup still visible.

## The rules

1. **One solid white thing marks where you are.** On the home screen it is the
   castle. Everywhere else it is the selected row, event, person or card, or the
   text cursor. To move, it breaks into horizontal strips that close up again at
   the new place, with a thin green and magenta edge only on the way.
2. **The white is the only light.** Stones close to it are brighter and catch it
   on the edge that faces it. The rest sink into the dark.
3. **Stones instead of lines.** Dark blocks with black gaps between them replace
   borders and dividers.
4. **Sentences instead of forms.** Details read as gray sentences, and the white
   phrases in them can be clicked.
5. **Unsettled things look loose.** A late task's date sits crooked. A task that
   waits on another has a crack, which closes once the other is finished. Running
   work shows a small square with a cut moving through it. Offline, the light is
   weak and flickers. Behind another app, the white is only an outline.

![Tasks: the white row, a crooked late date and two cracked waiting tasks](tasks.png)

## Values

| What | Value |
| --- | --- |
| White block | `#ffffff`, with `#1fff95` and `#ff2d9b` edges while it moves |
| Text | `#ececec`, `#a8a8a8`, `#7a7a7a` and `#4a4a4a` |
| Gaps | 3 px, `#000000` |
| Corners | 4 px on stones, 10 px at the window's corners |
| Interface text | Hubot Sans, 13.5 px on 20 px lines |
| Note text | Hubot Sans, 16 px on 27 px lines |
| Note titles | Hubot Sans, wider and bolder, 34 px on 41 px lines |
| Code | Martian Mono |
| Moves | About 0.2 s to a neighbor, up to 0.4 s across the window |

A stone's gray, from 0 to 255, is `14 + base + 23 × light`, and never below 6.
`light` is `e^(−distance ÷ reach)`. `distance` is the gap between the stone and
the white block, and `reach` is `64 + 0.6 × √(area of the white block)`, both in
pixels. The formula is in `L` in [`src/engine.js`](src/engine.js). In
[`src/look.css`](src/look.css), `--up` is the `base` for each kind of stone, and
`--lk` is the share of the light it takes.

## Before building it

- The effects were chosen to fit what GPUI can draw, but none has been tried in
  the app.
- GPUI can't adjust letter spacing or use variable fonts, so the fonts here are
  fixed cuts with the spacing built in.
- There is no iPhone layout.
- Notes, tasks and people come from `examples/library`. The agent chats, the code
  and some calendar events are made up, and some buttons do nothing.

## Change the mockup

Edit the files in `src/`, then rebuild `mockup.html` with Node:

```sh
node docs/design/brick/src/build.mjs
```

| File | What it holds |
| --- | --- |
| `engine.js` | The castle, the white block, the light and how stones move |
| `views.js` | The six sections |
| `acts.js` | What happens when you click, type or search |
| `data.js` | Tasks, people, events and agent chats |
| `look.css` | Colors, sizes and layout |

Hubot Sans and Martian Mono are under the SIL Open Font License, and their
licenses are in `src/fonts/`. `src/fonts/cut.py` makes the cuts from the original
fonts.
