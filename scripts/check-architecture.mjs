import { existsSync, readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const repositoryRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const rootPackage = JSON.parse(readFileSync(path.join(repositoryRoot, "package.json"), "utf8"));
const desktopRoot = path.join(repositoryRoot, "apps", "desktop");
const sourceRoot = path.join(desktopRoot, "src");
const featuresRoot = path.join(sourceRoot, "features");
const webSourceRoot = path.join(repositoryRoot, "apps", "web", "src");
const appsRoot = path.join(repositoryRoot, "apps");
const packagesRoot = path.join(repositoryRoot, "packages");
const electronRoot = path.join(desktopRoot, "electron");
const sharedFeatures = new Set(["context_menu", "records"]);
const desktopBridgePath = path.join(sourceRoot, "platform", "desktop_bridge.ts");
const desktopBridgeModulePath = desktopBridgePath.replace(/\.ts$/u, "");
const rawBridgeConsumers = new Set([
  path.join(sourceRoot, "main.tsx"),
  path.join(sourceRoot, "platform", "runtime_castle_platform.ts"),
]);
const sourceExtensions = new Set([".ts", ".tsx", ".js", ".jsx"]);
const violations = [];

for (const obsoletePath of [
  "test",
  "schemas",
  "wrangler.jsonc",
  "scripts/build-cloudflare.mjs",
  "scripts/check-private-deploy.mjs",
  "scripts/generate-blueprint-icon-loader.mjs",
  "scripts/generate-contracts.mjs",
  "scripts/register-desktop-tsx.mjs",
  "config/typescript/electron.json",
]) {
  if (existsSync(path.join(repositoryRoot, obsoletePath))) {
    violations.push(`${obsoletePath}: application-owned files must not live at repository root`);
  }
}

const rootDependencies = {
  ...rootPackage.dependencies,
  ...rootPackage.devDependencies,
};
const allowedRootScripts = new Map([
  ["build:cloudflare", "node apps/web/scripts/build-cloudflare.mjs"],
]);
for (const scriptName of Object.keys(rootPackage.scripts ?? {})) {
  if (!allowedRootScripts.has(scriptName)) {
    violations.push(
      `package.json: root script ${scriptName} must move to xtask or its owning workspace`,
    );
  }
}
for (const [scriptName, command] of allowedRootScripts) {
  if (rootPackage.scripts?.[scriptName] !== command) {
    violations.push(`package.json: ${scriptName} must remain the Node-first Rust bootstrap`);
  }
}
for (const applicationDependency of [
  "@astrojs/react",
  "@blueprintjs/icons",
  "@electron-forge/cli",
  "@electron/fuses",
  "@vitejs/plugin-react",
  "astro",
  "electron",
  "leaflet",
  "react",
  "react-dom",
  "react-router-dom",
  "vite",
]) {
  if (rootDependencies[applicationDependency]) {
    violations.push(
      `package.json: application dependency ${applicationDependency} belongs to its workspace`,
    );
  }
}

for (const filePath of sourceFiles(sourceRoot)) {
  const relativePath = path.relative(sourceRoot, filePath).replaceAll(path.sep, "/");
  const source = readFileSync(filePath, "utf8");
  const imports = importedPaths(source);
  const topLevelArea = relativePath.split("/")[0];

  if (
    source.includes("window.castleDesktop") &&
    filePath !== desktopBridgePath &&
    !rawBridgeConsumers.has(filePath)
  ) {
    violations.push(
      `${relativePath}: renderer features must use CastlePlatform instead of the preload bridge`,
    );
  }

  for (const importPath of imports) {
    if (!importPath.startsWith(".")) continue;
    const targetPath = path.resolve(path.dirname(filePath), importPath);
    if (
      sourceModulePath(targetPath) === desktopBridgeModulePath &&
      !rawBridgeConsumers.has(filePath)
    ) {
      violations.push(
        `${relativePath}: only the composition root and runtime adapter may import the preload bridge contract`,
      );
    }
    if (["app", "lib", "platform"].includes(topLevelArea)) {
      if (isWithin(targetPath, featuresRoot) || isWithin(targetPath, path.join(sourceRoot, "components"))) {
        violations.push(`${relativePath}: core layer cannot import UI/domain module ${importPath}`);
      }
    }

    if (!isWithin(filePath, featuresRoot) || !isWithin(targetPath, featuresRoot)) {
      continue;
    }
    const owner = path.relative(featuresRoot, filePath).split(path.sep)[0];
    const targetOwner = path.relative(featuresRoot, targetPath).split(path.sep)[0];
    if (
      owner !== targetOwner &&
      !sharedFeatures.has(owner) &&
      !sharedFeatures.has(targetOwner)
    ) {
      violations.push(
        `${relativePath}: feature ${owner} cannot reach into feature ${targetOwner} (${importPath})`,
      );
    }
  }
}

for (const filePath of sourceFiles(webSourceRoot)) {
  const relativePath = path.relative(repositoryRoot, filePath).replaceAll(path.sep, "/");
  const source = readFileSync(filePath, "utf8");
  const imports = importedPaths(source);

  if (source.includes("window.castleDesktop")) {
    violations.push(`${relativePath}: the static web app cannot access the desktop bridge`);
  }

  for (const importPath of imports) {
    if (importPath === "electron" || importPath.startsWith("electron/")) {
      violations.push(`${relativePath}: the static web app cannot import Electron`);
      continue;
    }
    if (!importPath.startsWith(".")) continue;
    const targetPath = path.resolve(path.dirname(filePath), importPath);
    if (isWithin(targetPath, electronRoot) || isWithin(targetPath, sourceRoot)) {
      violations.push(
        `${relativePath}: the static web app must depend on snapshot contracts or shared packages (${importPath})`,
      );
    }
  }
}

for (const filePath of sourceFiles(packagesRoot)) {
  const relativePath = path.relative(repositoryRoot, filePath).replaceAll(path.sep, "/");
  for (const importPath of importedPaths(readFileSync(filePath, "utf8"))) {
    if (importPath === "electron" || importPath.startsWith("electron/")) {
      violations.push(`${relativePath}: shared packages cannot import Electron`);
      continue;
    }
    if (!importPath.startsWith(".")) continue;
    const targetPath = path.resolve(path.dirname(filePath), importPath);
    if (
      isWithin(targetPath, appsRoot) ||
      isWithin(targetPath, electronRoot) ||
      isWithin(targetPath, sourceRoot)
    ) {
      violations.push(
        `${relativePath}: shared packages cannot depend on application source (${importPath})`,
      );
    }
  }
}

for (const obsoleteRoute of [
  "CalendarPage.tsx",
  "RelationshipGraph.tsx",
  "TasksPage.tsx",
]) {
  const obsoletePath = path.join(sourceRoot, "components", obsoleteRoute);
  if (existsSync(obsoletePath)) {
    violations.push(`components/${obsoleteRoute}: domain route pages belong under src/features`);
  }
}

const nativeCrateRules = [
  {
    crate: "castle_contracts",
    allowedCastleDependencies: [],
    allowGpui: false,
  },
  {
    crate: "castle_sync",
    allowedCastleDependencies: [],
    allowGpui: false,
  },
  {
    crate: "castle_server",
    allowedCastleDependencies: ["castle-sync", "castle-project"],
    allowGpui: false,
  },
  {
    crate: "castle_project",
    allowedCastleDependencies: ["castle-sync"],
    allowGpui: false,
  },
  {
    crate: "castle_core",
    allowedCastleDependencies: ["castle-contracts", "castle-project"],
    allowGpui: false,
  },
  {
    crate: "castle_index",
    allowedCastleDependencies: ["castle-contracts", "castle-core"],
    allowGpui: false,
  },
  {
    crate: "castle_runtime",
    allowedCastleDependencies: ["castle-contracts", "castle-core", "castle-index", "castle-project"],
    allowGpui: false,
  },
  {
    crate: "castle_desktop",
    allowedCastleDependencies: ["castle-runtime"],
    allowGpui: true,
  },
];

for (const rule of nativeCrateRules) {
  const manifestPath = path.join(repositoryRoot, "native", rule.crate, "Cargo.toml");
  if (!existsSync(manifestPath)) continue;
  const dependencies = manifestDependencies(readFileSync(manifestPath, "utf8"));
  const allowedCastleDependencies = new Set(rule.allowedCastleDependencies);
  for (const dependency of dependencies) {
    if (dependency.startsWith("castle-") && !allowedCastleDependencies.has(dependency)) {
      violations.push(
        `native/${rule.crate}: cannot depend on ${dependency}`,
      );
    }
    if ((dependency === "gpui" || dependency.startsWith("gpui-")) && !rule.allowGpui) {
      violations.push(`native/${rule.crate}: only castle_desktop may depend on GPUI`);
    }
  }
}

if (violations.length > 0) {
  console.error(`Castle architecture checks failed:\n${violations.map((item) => `- ${item}`).join("\n")}`);
  process.exitCode = 1;
} else {
  console.log("Castle architecture boundaries are valid.");
}

function sourceFiles(directory) {
  return readdirSync(directory, { withFileTypes: true }).flatMap((entry) => {
    const candidate = path.join(directory, entry.name);
    if (entry.isDirectory()) return sourceFiles(candidate);
    return sourceExtensions.has(path.extname(entry.name)) ? [candidate] : [];
  });
}

function sourceModulePath(filePath) {
  return filePath.replace(/\.(?:[cm]?[jt]sx?)$/u, "");
}

function importedPaths(source) {
  const imports = [];
  const pattern = /(?:\bfrom\s*|\bimport\s*\()\s*["']([^"']+)["']/g;
  for (const match of source.matchAll(pattern)) imports.push(match[1]);
  return imports;
}

function manifestDependencies(source) {
  const dependencies = [];
  let dependencySection = false;
  for (const line of source.split(/\r?\n/)) {
    const section = line.match(/^\s*\[([^\]]+)\]\s*$/)?.[1];
    if (section) {
      dependencySection = section.endsWith("dependencies");
      continue;
    }
    if (!dependencySection) continue;
    const dependency = line.match(/^\s*([A-Za-z0-9_-]+)\s*=/)?.[1];
    if (dependency) dependencies.push(dependency);
  }
  return dependencies;
}

function isWithin(candidate, directory) {
  const relative = path.relative(directory, candidate);
  return relative === "" || (!relative.startsWith(`..${path.sep}`) && relative !== "..");
}
