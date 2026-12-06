import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const blueprint = process.argv[2] ?? path.join(root, "node_modules/@blueprintjs/icons");
const assets = path.join(root, "native/castle_app/assets");
const viewerLoader = await readFile(
  path.join(root, "apps/viewer/src/generated/blueprint_icon_paths.ts"),
  "utf8",
);
const imports = viewerLoader.matchAll(/generated\/16px\/paths\/([a-z0-9-]+)\.js/g);
// The native library chooser also uses the database icon.
const names = [...new Set(["database", ...Array.from(imports, (match) => match[1])])].sort();
const { version } = JSON.parse(await readFile(path.join(blueprint, "package.json"), "utf8"));
const entries = [];

for (const size of [16, 20]) {
  for (const name of names) {
    const source = await readFile(
      path.join(blueprint, `lib/esm/generated/${size}px/paths/${name}.js`),
      "utf8",
    );
    const data = source.match(/^export default (\[.*\]);$/m)?.[1];
    if (!data) throw new Error(`Missing Blueprint paths for ${size}/${name}`);
    const paths = JSON.parse(data)
      .map((d) => `<path d="${d}" fill-rule="evenodd"/>`)
      .join("");
    const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}" viewBox="0 0 ${size} ${size}">${paths}</svg>`;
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
