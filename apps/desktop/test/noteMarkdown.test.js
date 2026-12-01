import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MarkdownRenderer } from "../src/components/MarkdownRenderer.tsx";
import {
  resolveAssetPath,
  resolveNoteLink,
} from "../src/components/NoteMarkdown.tsx";

const note = {
  sourceFile: "notes/folder/source.md",
};

test("resolves relative note and asset paths consistently", () => {
  const target = { route: "/note/wiki/target" };
  const lookup = new Map([["notes/target.md", target]]);

  assert.equal(
    resolveNoteLink(note, "../target.md#Details", lookup),
    "/note/wiki/target#details",
  );
  assert.equal(
    resolveAssetPath(note, "../image.png"),
    "/content-assets/notes/image.png",
  );
  assert.equal(resolveAssetPath(note, "/assets/avatar.png"), "/assets/avatar.png");
  assert.equal(resolveAssetPath(note, "assets/avatar.png"), "/assets/avatar.png");
});

test("renders the shared reader parity fixture", () => {
  const content = readFileSync(
    new URL("../../../fixtures/markdown/reader-parity.md", import.meta.url),
    "utf8",
  );
  const html = renderToStaticMarkup(createElement(MarkdownRenderer, {
    content,
    document: note,
  }));
  assert.match(html, /<th style="text-align:left">Left<\/th><th style="text-align:center">Center<\/th><th style="text-align:right">Right<\/th>/);
  assert.match(html, /<td style="text-align:left">Short row<\/td><td style="text-align:center"><\/td><td style="text-align:right"><\/td>/);
  assert.match(html, /<td style="text-align:center"><code>a\|b<\/code><\/td><td style="text-align:right">🚀<\/td>/);
  assert.doesNotMatch(html, /Ignored/);
  assert.match(html, /<\/table><\/div>\s*<h1>After the table<\/h1>/);
  assert.match(html, /<p>\| Wrong \| Width \|<br\/>\s*\| - \| - \| - \|<\/p>/);
  assert.match(html, /Named ©, decimal ©, unknown &amp;invalid;, escaped &amp;copy;, code <code>&amp;copy;<\/code>/);
  assert.match(html, /<img[^>]+src="https:\/\/example\.com\/map\.png\?a=1&amp;b=2"[^>]+alt="Research &amp; maps"/);
  assert.equal((html.match(/href="https:\/\/example\.com\/guide\?a=1&amp;b=2"/g) ?? []).length, 2);
  assert.match(html, /<p>Before the inline image<br\/>\s*<img[^>]+alt="Trail map"[^>]*\/><br\/>\s*After the inline image<\/p>/);
  assert.match(html, /<blockquote>\s*<p>First line of the quote<br\/>\s*Lazy continuation<\/p>\s*<\/blockquote>/);
  assert.match(html, /&lt;div&gt;\s*\*\*Literal HTML block\*\*\s*&lt;\/div&gt;/);
});
