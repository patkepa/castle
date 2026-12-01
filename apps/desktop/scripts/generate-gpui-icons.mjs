import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const blueprint = process.argv[2] ?? path.join(root, "node_modules/@blueprintjs/icons");
const assets = path.join(root, "native/castle_desktop/assets");
const electronLoader = await readFile(
  path.join(root, "apps/desktop/src/generated/blueprint_icon_paths.ts"),
  "utf8",
);
const names = [...new Set(
  Array.from(electronLoader.matchAll(/generated\/16px\/paths\/([a-z0-9-]+)\.js/g), (match) => match[1]),
)].sort();
const { version } = JSON.parse(await readFile(path.join(blueprint, "package.json"), "utf8"));
const entries = [];

for (const size of [16, 20]) {
  for (const name of names) {
    const source = await readFile(
      path.join(blueprint, `lib/esm/generated/${size}px/paths/${name}.js`),
      "utf8",
    );
    const paths = JSON.parse(source.match(/^export default (\[.*\]);$/m)[1]);
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">${paths.map((d) => `<path d="${d}"/>`).join("")}</svg>`;
    entries.push(`    ("${size}/${name}", br#"${svg}"#),`);
  }
}

await mkdir(assets, { recursive: true });
await writeFile(
  path.join(assets, "blueprint_icons.rs"),
  `// Generated from @blueprintjs/icons ${version} by generate-gpui-icons.mjs. See blueprint-icons-LICENSE.\n&[\n${entries.join("\n")}\n]\n`,
);
await writeFile(
  path.join(assets, "blueprint-icons-LICENSE"),
  await readFile(path.join(blueprint, "LICENSE")),
);
