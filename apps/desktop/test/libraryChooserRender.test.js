import assert from "node:assert/strict";
import test from "node:test";
import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { LibraryChooser } from "../src/components/LibraryChooser.tsx";
import { DesktopLibrarySettings } from "../src/components/ViewSettingsMenu.tsx";

const bridge = {
  chooseLibrary: async () => ({ status: "cancelled" }),
  openLibrary: async () => ({ status: "cancelled" }),
  restartApp: async () => {},
};

test("renders the first-run project workflow and remembered projects", () => {
  const markup = renderToStaticMarkup(
    createElement(LibraryChooser, {
      bridge,
      libraries: [
        {
          name: "Personal wiki",
          path: "/Users/example/Documents/wiki/library",
          available: true,
          active: false,
        },
        {
          name: "Archive",
          path: "/Volumes/Archive/library",
          available: false,
          active: false,
        },
      ],
    }),
  );

  assert.match(markup, /Open a project/);
  assert.match(markup, /Recent projects/);
  assert.match(markup, /Personal wiki/);
  assert.match(markup, /Archive/);
  assert.match(markup, /Open project…/);
  assert.match(markup, /<code>\.castle<\/code> project file/);
  assert.equal(markup.match(/class="library-choice"/g)?.length, 2);
});

test("keeps the empty first launch focused on choosing a project file", () => {
  const markup = renderToStaticMarkup(
    createElement(LibraryChooser, { bridge, libraries: [] }),
  );

  assert.doesNotMatch(markup, /Recent projects/);
  assert.match(markup, /Open project…/);
});

test("renders the current and alternate libraries in View settings", () => {
  const currentLibrary = {
    name: "Personal wiki",
    path: "/Users/example/Documents/wiki/library",
    available: true,
    active: true,
  };
  const alternateLibrary = {
    name: "Work notes",
    path: "/Users/example/Documents/work/library",
    available: true,
    active: false,
  };
  const markup = renderToStaticMarkup(
    createElement(DesktopLibrarySettings, {
      currentLibrary,
      error: "",
      libraries: [currentLibrary, alternateLibrary],
      working: "",
      onChooseLibrary: () => {},
      onOpenLibrary: () => {},
    }),
  );

  assert.match(markup, /id="view-settings-library">Project/);
  assert.match(markup, /Personal wiki/);
  assert.match(markup, /Current/);
  assert.match(markup, /Work notes/);
  assert.match(markup, /Switch/);
  assert.match(markup, /Open another project…/);
});
