---
title: Markdown help
tags:
  - castle
  - help
  - markdown
---

Castle stores your notes as Markdown. Click or tap a note to start typing. Castle saves your changes automatically. Press ⌘S to save immediately.

Select text to format it. Type `/` at the start of a line or after a space to insert a block, image or link. Type `[[` to look up another note. On the onscreen keyboard, use **Aa** for formatting and **+** to insert.

You can use the same formatting in Canvas text cards, profile notes, task descriptions and event descriptions. Double-click a text card to edit it in place. When editing in **Card properties**, choose **Apply** to keep your changes.

## Text and headings

Use `##` through `####` for sections below a document title. Add **bold**, *italic*, or `inline code` wherever it helps.

```md
## A section

Write ordinary paragraphs here.
```

Type a hyphen followed by a space to start a bulleted list. Press Enter twice to end the list.

Type `---` on an empty line to insert a horizontal rule and continue writing below it. Undo once to keep the three hyphens as text.

---

## Links

Standard Markdown links work for the web and for Castle routes.

```md
[Tasks](/tasks)
[A website](https://example.com)
```

You can also use Obsidian links such as `[[wiki/my_note]]` in library files. Castle resolves them when it generates the catalog.

## Checklists

```md
- [ ] Something to do
- [x] Something finished
```

- [ ] Something to do
- [x] Something finished

## Quotes, tables, and code

> A blockquote is useful for a thought worth setting apart.

| Element | Markdown |
| --- | --- |
| Heading | `## Heading` |
| Link | `[Label](destination)` |
| Image | `![Description](path)` |

Fenced code blocks keep formatting and are horizontally scrollable when needed.

## Built-in documents and overrides

Castle ships this help page with the application. It is always available, even in a new library. Choose **Customize** to make an editable copy in your library. Castle opens that copy the next time you visit this page.

This guide overrides to `notes/castle_help.md`.

Deleting an override reveals the built-in document again.
