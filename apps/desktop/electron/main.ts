import {
  app,
  BrowserWindow,
  dialog,
  ipcMain,
  Menu,
  MenuItem,
  net,
  protocol,
  session,
  shell,
  type IpcMainInvokeEvent,
  type OpenDialogOptions,
  type WebContents,
} from "electron";
import { execFile } from "node:child_process";
import { promisify } from "node:util";
import { appendFileSync, existsSync, mkdirSync, statSync } from "node:fs";
import path from "node:path";
import { pathToFileURL } from "node:url";
import {
  assertTrustedIpcSenderUrl,
  canvasPreviewPartition,
  castleContentSecurityPolicy,
  configureCanvasPreviewWebPreferences,
  isAllowedExternalUrl,
  isAllowedCanvasPreviewUrl,
  isTrustedRendererUrl,
  packagedAssetCacheControl,
  resolvePackagedFilePath,
} from "./security_policy";
import {
  libraryCacheKey,
  readDesktopSettings,
  rememberDesktopLibrary,
  repositoryRootForLibrary,
  resolveDesktopDataRoot,
  resolveSelectedLibraryRoot,
  writeDesktopSettings,
  type DesktopSettings,
} from "./library_location";
import {
  aiChatEventChannel,
  cancelAiChatChannel,
  chooseLibraryChannel,
  clearAiChatAuditChannel,
  contentDeltaChannel,
  contentServiceStatusChannel,
  desktopInfoChannel,
  fullScreenStateChannel,
  getAiChatAuditChannel,
  getFullScreenStateChannel,
  openLibraryChannel,
  loadUserPreferencesChannel,
  listManagedSheetsChannel,
  listManagedCanvasesChannel,
  saveUserPreferencesChannel,
  parseChatCancellation,
  parseChatRequest,
  parseOpenLibraryInput,
  parseManagedSheetPathInput,
  parseManagedCanvasPathInput,
  parseManagedCanvasWriteInput,
  parseUserPreferencesInput,
  restartAppChannel,
  retryContentServiceChannel,
  readManagedSheetChannel,
  saveManagedSheetChannel,
  readManagedCanvasChannel,
  createManagedCanvasChannel,
  saveManagedCanvasChannel,
  importCanvasMediaChannel,
  openCanvasMediaChannel,
  resolveVideoPosterChannel,
  parseCanvasMediaImportInput,
  parseCanvasMediaPathInput,
  sourceChangeChannel,
  startAiChatChannel,
} from "./ipc_contract";
import {
  parseVideoPosterInput,
  resolveVideoPoster,
} from "./video_poster";
import { listManagedSheets, readManagedSheet, saveManagedSheet } from "./sheet_library";
import {
  createManagedCanvas,
  listManagedCanvases,
  readManagedCanvas,
  saveManagedCanvas,
} from "./canvas_library";
import { importCanvasMedia, resolveCanvasMedia } from "./canvas_media_library";
import { readUserPreferences, writeUserPreferences } from "./user_preferences";
import type {
  CastleContentServiceStatus,
  CastleDesktopInfo,
  CastleDesktopLibrary,
  CastleLibrarySelectionResult,
} from "../src/platform/desktop_bridge";
import {
  CastleNativeService,
  resolveCastleNativeBinary,
} from "./native_service";
import { createCastleWindowChrome } from "./window_chrome";
import { CastleChatOrchestrator } from "./ai/chat_orchestrator";
import {
  CodexCliChatProvider,
  LocalRetrievalChatProvider,
  resolveCodexExecutable,
} from "./ai/chat_provider";
import {
  externalRequestAllowedByPolicy,
  type ExternalRequestPreview,
} from "./ai/privacy_policy";
import type { CastleChatEvent } from "../src/platform/ai_chat";
import { CastleChatAuditLog } from "./ai/chat_audit_log";
import {
  registerContentIpc,
  type DesktopServiceAccess,
} from "./content_ipc";
import {
  castleApplicationName,
  resolveCastleRuntimeIconPath,
} from "./app_identity";

const castleScheme = "castle";

protocol.registerSchemesAsPrivileged([
  {
    scheme: castleScheme,
    privileges: {
      standard: true,
      secure: true,
      supportFetchAPI: true,
      stream: true,
      codeCache: true,
    },
  },
]);
app.setName(castleApplicationName);
app.enableSandbox();

function castleRuntimeIconPath() {
  return resolveCastleRuntimeIconPath({
    isPackaged: app.isPackaged,
    mainBundleDirectory: __dirname,
    resourcesPath: process.resourcesPath,
  });
}

function isFile(filePath: string) {
  return existsSync(filePath) && statSync(filePath).isFile();
}

async function servePackagedAsset(
  rendererRoot: string,
  contentRoot: string,
  request: Request,
  mediaBase?: string | null,
) {
  const requestUrl = rendererRoot
    ? request.url
    : "castle://app" + new URL(request.url).pathname;
  const filePath = resolvePackagedFilePath({
    contentRoot,
    fileExists: isFile,
    rendererRoot,
    requestUrl,
  });
  if (
    !filePath ||
    (!rendererRoot && !filePath.startsWith(contentRoot + path.sep))
  )
    return new Response("Not found", { status: 404 });

  const relative = path
    .relative(contentRoot, filePath)
    .split(path.sep)
    .join("/");
  const isMedia =
    /\.(?:mp4|m4v|mov|webm|mkv|ogv|mp3|m4a|aac|wav|flac|ogg|opus)$/i.test(
      relative,
    );
  if (
    mediaBase &&
    isMedia &&
    (relative.startsWith("assets/") || relative.startsWith("content-assets/"))
  ) {
    const route = relative
      .replace(/^content-assets\//, "")
      .split("/")
      .map(encodeURIComponent)
      .join("/");
    const range = request.headers.get("Range");
    return net.fetch(mediaBase + route, {
      method: request.method,
      headers: range ? { Range: range } : {},
      signal: request.signal,
      bypassCustomProtocolHandlers: true,
    });
  }
  const response = await net.fetch(pathToFileURL(filePath).toString());
  const headers = new Headers(response.headers);
  headers.set("x-content-type-options", "nosniff");
  headers.set(
    "cache-control",
    packagedAssetCacheControl({ contentRoot, filePath, rendererRoot }),
  );
  if (path.extname(filePath).toLowerCase() === ".html") {
    headers.set("content-security-policy", castleContentSecurityPolicy);
  }

  return new Response(response.body, {
    headers,
    status: response.status,
    statusText: response.statusText,
  });
}

function registerPackagedProtocol(
  contentRoot: string,
  serviceAccess: DesktopServiceAccess | null,
) {
  const rendererRoot = path.join(
    __dirname,
    "../renderer",
    MAIN_WINDOW_VITE_NAME,
  );
  protocol.handle(castleScheme, (request) =>
    servePackagedAsset(
      rendererRoot,
      contentRoot,
      request,
      serviceAccess?.service?.mediaBase,
    ),
  );
}

function nativeBinaryPath() {
  return resolveCastleNativeBinary({
    appRoot: app.getAppPath(),
    repositoryRoot: path.resolve(app.getAppPath(), "../.."),
    isPackaged: app.isPackaged,
    resourcesPath: process.resourcesPath,
    platform: process.platform,
  });
}

function desktopDataRoot() {
  return resolveDesktopDataRoot(
    app.getPath("userData"),
    process.env.CASTLE_DESKTOP_DATA_ROOT,
  );
}

function logDesktopDiagnostic(message: string, details?: unknown) {
  if (process.env.CASTLE_DESKTOP_DIAGNOSTICS !== "1") return;
  console.log(`[castle:desktop] ${message}`, details ?? "");
  try {
    const dataRoot = desktopDataRoot();
    mkdirSync(dataRoot, { recursive: true });
    appendFileSync(
      path.join(dataRoot, "startup.log"),
      `${new Date().toISOString()} ${message} ${JSON.stringify(details ?? null)}\n`,
      "utf8",
    );
  } catch {
    // Diagnostics must never alter normal startup behavior.
  }
}

function desktopSettingsPath() {
  return path.join(desktopDataRoot(), "settings.json");
}

function readCurrentDesktopSettings() {
  return readDesktopSettings(desktopSettingsPath());
}

function selectedStartupLibraryRoot(settings: DesktopSettings) {
  const configuredRoot = process.env.CASTLE_LIBRARY_ROOT;
  if (configuredRoot) {
    const resolvedRoot = resolveSelectedLibraryRoot(configuredRoot);
    if (resolvedRoot) return resolvedRoot;
    logDesktopDiagnostic("configured library is unavailable", { configuredRoot });
  }
  return settings.activeLibraryRoot;
}

function describeLibrary(
  storedRoot: string,
  activeLibraryRoot: string | null,
): CastleDesktopLibrary {
  const resolvedRoot = resolveSelectedLibraryRoot(storedRoot);
  const libraryRoot = resolvedRoot ?? path.resolve(storedRoot);
  return {
    name: path.basename(libraryRoot, path.extname(libraryRoot)) || "Project",
    path: libraryRoot,
    available: Boolean(resolvedRoot),
    active: Boolean(
      resolvedRoot &&
      activeLibraryRoot &&
      libraryPathsEqual(resolvedRoot, activeLibraryRoot)
    ),
  };
}

function describeLibraries(
  settings: DesktopSettings,
  activeLibraryRoot: string | null,
) {
  const storedRoots = activeLibraryRoot
    ? [activeLibraryRoot, ...settings.recentLibraryRoots]
    : settings.recentLibraryRoots;
  const seen = new Set<string>();
  return storedRoots.flatMap((storedRoot) => {
    const library = describeLibrary(storedRoot, activeLibraryRoot);
    const key = process.platform === "win32"
      ? library.path.toLocaleLowerCase()
      : library.path;
    if (seen.has(key)) return [];
    seen.add(key);
    return [library];
  });
}

function libraryPathsEqual(left: string, right: string) {
  return process.platform === "win32"
    ? left.toLocaleLowerCase() === right.toLocaleLowerCase()
    : left === right;
}

function rememberSelectedLibrary(
  selection: string,
): CastleLibrarySelectionResult {
  const libraryRoot = resolveSelectedLibraryRoot(selection);
  if (!libraryRoot) {
    return {
      status: "invalid",
      message: "Choose a valid .castle project file.",
    };
  }

  const settings = rememberDesktopLibrary(readCurrentDesktopSettings(), libraryRoot);
  writeDesktopSettings(desktopSettingsPath(), settings);
  return {
    status: "selected",
    library: describeLibrary(libraryRoot, libraryRoot),
  };
}

function openAllowedExternalUrl(url: string) {
  if (isAllowedExternalUrl(url)) void shell.openExternal(url);
}

function publishContentServiceStatus(status: CastleContentServiceStatus) {
  for (const window of BrowserWindow.getAllWindows()) {
    if (!window.isDestroyed()) {
      window.webContents.send(contentServiceStatusChannel, status);
    }
  }
}

function contentServiceCapabilities(access: DesktopServiceAccess | null) {
  const available = Boolean(
    access?.service && access.status.state === "ready",
  );
  return {
    editContent: available,
    createContent: available,
    moveContent: available,
    deleteContent: available,
  };
}

function requireContentService(access: DesktopServiceAccess | null) {
  if (!access?.service || access.status.state !== "ready") {
    throw new Error("Castle source access is unavailable for this window.");
  }
  return access.service;
}

function requireRunningContentService(access: DesktopServiceAccess | null) {
  if (!access?.service) {
    throw new Error("Castle source access is unavailable for this window.");
  }
  return access.service;
}

function secureWebContents(contents: WebContents) {
  contents.on("will-attach-webview", (event, webPreferences, params) => {
    if (!configureCanvasPreviewWebPreferences(webPreferences, params)) {
      event.preventDefault();
    }
  });
  contents.on("did-attach-webview", (_event, guestContents) => {
    secureCanvasPreviewContents(guestContents);
  });
  contents.on("will-navigate", (event, url) => {
    if (isTrustedRendererUrl(url, MAIN_WINDOW_VITE_DEV_SERVER_URL)) return;
    event.preventDefault();
    openAllowedExternalUrl(url);
  });
  contents.setWindowOpenHandler(({ url }) => {
    openAllowedExternalUrl(url);
    return { action: "deny" };
  });
}

function secureCanvasPreviewContents(contents: WebContents) {
  const preventUnsafeNavigation = (
    event: Electron.Event,
    url: string,
  ) => {
    if (!isAllowedCanvasPreviewUrl(url)) event.preventDefault();
  };
  contents.on("will-navigate", preventUnsafeNavigation);
  contents.on("will-redirect", preventUnsafeNavigation);
  contents.setWindowOpenHandler(({ url }) => {
    openAllowedExternalUrl(url);
    return { action: "deny" };
  });
}

function registerDesktopIpc(
  libraryRoot: string | null,
  serviceAccess: DesktopServiceAccess | null,
) {
  function workingRoot() {
  if (!libraryRoot) throw new Error("Choose a Castle project first.");
    if (!projectFile) return libraryRoot;
    const root = requireContentService(serviceAccess).workspace;
    if (!root) throw new Error("The project is still opening.");
    return root;
  }
  const projectFile =
    libraryRoot &&
    path.extname(libraryRoot).toLowerCase() === ".castle" &&
    isFile(libraryRoot);
  async function persist<T>(result: Promise<T> | T): Promise<T> {
    const value = await result;
    if (projectFile)
      await requireContentService(serviceAccess).request("commitProject", {});
    return value;
  }
  const videoPosterRequests = new Map<string, Promise<string | null>>();
  const chatOwners = new Map<string, WebContents>();
  const observedChatOwners = new WeakSet<WebContents>();
  const chatAudit = new CastleChatAuditLog();
  const codexExecutable = resolveCodexExecutable();
  const codexWorkingDirectory = path.join(desktopDataRoot(), "codex-chat-workspace");
  if (codexExecutable) mkdirSync(codexWorkingDirectory, { recursive: true });
  const chat = new CastleChatOrchestrator(
    {
      search: (request) =>
        requireContentService(serviceAccess).request(
          "searchKnowledge",
          request,
        ),
      readNote: (request) =>
        requireContentService(serviceAccess).request(
          "readNoteContext",
          request,
        ),
    },
    codexExecutable
      ? new CodexCliChatProvider({
          executable: codexExecutable,
          workingDirectory: codexWorkingDirectory,
        })
      : new LocalRetrievalChatProvider(),
    codexExecutable
      ? (preview) => confirmCodexRequest(preview, chatOwners)
      : undefined,
    codexExecutable ? { providerChunkTimeoutMilliseconds: 120_000 } : undefined,
  );
  app.once("before-quit", () => chat.cancelAll());

  ipcMain.handle(getFullScreenStateChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    return BrowserWindow.fromWebContents(event.sender)?.isFullScreen() ?? false;
  });

  ipcMain.handle(
    resolveVideoPosterChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      const { url } = parseVideoPosterInput(rawInput);
      let request = videoPosterRequests.get(url);
      if (!request) {
        request = resolveVideoPoster(url).catch(() => null);
        videoPosterRequests.set(url, request);
      }
      return request;
    },
  );

  ipcMain.handle(chooseLibraryChannel, async (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    const options: OpenDialogOptions = {
      title: "Open a Castle project",
      message: "Choose a .castle project file.",
      buttonLabel: "Open project",
      properties: ["openFile"],
      filters: [{name:"Castle projects", extensions:["castle"]}],
    };
    const owner = BrowserWindow.fromWebContents(event.sender);
    const result = owner && !owner.isDestroyed()
      ? await dialog.showOpenDialog(owner, options)
      : await dialog.showOpenDialog(options);
    if (result.canceled || !result.filePaths[0]) {
      return { status: "cancelled" } satisfies CastleLibrarySelectionResult;
    }
    return rememberSelectedLibrary(result.filePaths[0]);
  });

  ipcMain.handle("castle:cloud", async (event, input: unknown) => {
    assertTrustedIpcSenderUrl(event.senderFrame?.url, MAIN_WINDOW_VITE_DEV_SERVER_URL);
    if (!input || typeof input !== "object" || !("action" in input)) throw new Error("Invalid cloud action");
    if (input.action === "recover") {
      const selection=await dialog.showSaveDialog({title:"Export pending edits",defaultPath:"Recovered edits.castle",filters:[{name:"Castle project",extensions:["castle"]}]});
      if (selection.canceled || !selection.filePath) return false;
      await requireContentService(serviceAccess).request("cloudRecover",{destination:selection.filePath});
      return true;
    }
    if (input.action === "attachments") return requireContentService(serviceAccess).request("cloudAttachments",{});
    if (input.action === "pin" && "path" in input && typeof input.path === "string") return requireContentService(serviceAccess).request("cloudPin",{path:input.path});
    if (input.action === "status") return requireContentService(serviceAccess).request("cloudStatus",{});
    if (!("endpoint" in input) || typeof input.endpoint !== "string") throw new Error("Missing server URL");
    if (input.action === "enable") return requireContentService(serviceAccess).request("enableCloud",{endpoint:input.endpoint});
    if (!["open","connect","conflicts","resolve"].includes(String(input.action))) throw new Error("Unknown cloud action");
    const result = await new Promise<unknown>((resolve, reject) => {
      const process = execFile(nativeBinaryPath(), ["cloud"], {timeout: 300000, maxBuffer:256*1024*1024}, (error, stdout, stderr) => {
        if (error) return reject(new Error(stderr.trim() || "Cloud request failed"));
        try {resolve(JSON.parse(stdout))} catch (reason) {reject(reason)}
      });
      process.stdin?.on("error", reject);
      process.stdin?.end(JSON.stringify(input));
    });
    if (input.action === "open") {
      if (typeof result !== "string") throw new Error("Invalid cloud replica");
      const selection=rememberSelectedLibrary(result);
      if (selection.status !== "selected") throw new Error("Could not open downloaded project");
      return true;
    }
    return result;
  });

  ipcMain.handle(
    openLibraryChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      const input = parseOpenLibraryInput(rawInput);
      const settings = readCurrentDesktopSettings();
      const requestedPath = path.resolve(input.path);
      const storedRoot = settings.recentLibraryRoots.find((candidate) =>
        libraryPathsEqual(path.resolve(candidate), requestedPath),
      );
      if (!storedRoot) {
        return {
          status: "invalid",
          message: "That folder is not one of Castle's remembered libraries.",
        } satisfies CastleLibrarySelectionResult;
      }
      return rememberSelectedLibrary(storedRoot);
    },
  );

  ipcMain.handle(desktopInfoChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );

    const libraries = describeLibraries(
      readCurrentDesktopSettings(),
      libraryRoot,
    );
    return {
      runtime: "desktop",
      operatingSystem: process.platform,
      library:
        libraries.find((library) => library.active) ??
        (libraryRoot ? describeLibrary(libraryRoot, libraryRoot) : null),
      libraries,
      capabilities: {
        ...contentServiceCapabilities(libraryRoot ? serviceAccess : null),
      },
      contentServiceStatus: serviceAccess?.status ?? {
        state: "unavailable",
        message: libraryRoot
          ? "Castle content service is unavailable."
          : "Choose a library to start Castle.",
        generatedAt: "",
      },
    } satisfies CastleDesktopInfo;
  });

  ipcMain.handle(loadUserPreferencesChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    return libraryRoot ? readUserPreferences(workingRoot()) : null;
  });

  ipcMain.handle(listManagedSheetsChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    if (!libraryRoot) return [];
    return listManagedSheets(workingRoot());
  });

  ipcMain.handle(
    readManagedSheetChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before opening sheets.");
      const input = parseManagedSheetPathInput(rawInput);
      return readManagedSheet(workingRoot(), input.relativePath);
    },
  );

  ipcMain.handle(
    saveManagedSheetChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before saving sheets.");
      if (!rawInput || typeof rawInput !== "object" || Array.isArray(rawInput)) {
        throw new Error("Castle rejected an invalid sheet save.");
      }
      const input = rawInput as Record<string, unknown>;
      const { relativePath } = parseManagedSheetPathInput({ relativePath: input.relativePath });
      if (!(input.archive instanceof ArrayBuffer)) {
        throw new Error("Castle rejected invalid spreadsheet bytes.");
      }
      return persist(saveManagedSheet(workingRoot(), relativePath, input.archive));
    },
  );

  ipcMain.handle(listManagedCanvasesChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    if (!libraryRoot) return [];
    return listManagedCanvases(workingRoot());
  });

  ipcMain.handle(
    readManagedCanvasChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before opening canvases.");
      const input = parseManagedCanvasPathInput(rawInput);
      return readManagedCanvas(workingRoot(), input.relativePath);
    },
  );

  ipcMain.handle(
    createManagedCanvasChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before creating canvases.");
      const input = parseManagedCanvasWriteInput(rawInput);
      return persist(createManagedCanvas(workingRoot(), input.relativePath, input.source));
    },
  );

  ipcMain.handle(
    saveManagedCanvasChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before saving canvases.");
      const input = parseManagedCanvasWriteInput(rawInput);
      return persist(saveManagedCanvas(workingRoot(), input.relativePath, input.source));
    },
  );

  ipcMain.handle(
    importCanvasMediaChannel,
    async (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before adding canvas media.");
      return persist(importCanvasMedia(workingRoot(), parseCanvasMediaImportInput(rawInput)));
    },
  );

  ipcMain.handle(
    openCanvasMediaChannel,
    async (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before opening canvas media.");
      const { relativePath } = parseCanvasMediaPathInput(rawInput);
      const openError = await shell.openPath(await resolveCanvasMedia(workingRoot(), relativePath));
      if (openError) throw new Error(`Castle could not open this media file: ${openError}`);
    },
  );

  ipcMain.handle(
    saveUserPreferencesChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) throw new Error("Choose a library before saving preferences.");
      const preferences = parseUserPreferencesInput(rawInput);
      writeUserPreferences(workingRoot(), preferences);
      return persist(preferences);
    },
  );

  registerContentIpc({
    developmentServerUrl: MAIN_WINDOW_VITE_DEV_SERVER_URL,
    libraryRoot,
    serviceAccess,
  });
  ipcMain.handle(
    startAiChatChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      if (!libraryRoot) {
        throw new Error("Castle chat is unavailable for this window.");
      }
      const request = parseChatRequest(rawInput);
      if (chatOwners.has(request.requestId)) {
        throw new Error("Castle rejected a duplicate chat request ID.");
      }
      const owner = event.sender;
      chatOwners.set(request.requestId, owner);
      chatAudit.begin(request.requestId);
      if (!observedChatOwners.has(owner)) {
        observedChatOwners.add(owner);
        owner.once("destroyed", () => {
          for (const [requestId, candidate] of chatOwners) {
            if (candidate !== owner) continue;
            chat.cancel(requestId);
            chatOwners.delete(requestId);
          }
        });
      }
      try {
        chat.start(request, (chatEvent: CastleChatEvent) => {
          chatAudit.observe(chatEvent);
          if (
            chatEvent.type === "complete" ||
            chatEvent.type === "error" ||
            (chatEvent.type === "status" && chatEvent.status === "cancelled")
          ) {
            chatOwners.delete(request.requestId);
          }
          if (!owner.isDestroyed()) owner.send(aiChatEventChannel, chatEvent);
        });
      } catch (reason) {
        chatOwners.delete(request.requestId);
        chatAudit.failStart(request.requestId);
        throw reason;
      }
      return { requestId: request.requestId };
    },
  );

  ipcMain.handle(
    cancelAiChatChannel,
    (event: IpcMainInvokeEvent, rawInput: unknown) => {
      assertTrustedIpcSenderUrl(
        event.senderFrame?.url,
        MAIN_WINDOW_VITE_DEV_SERVER_URL,
      );
      const { requestId } = parseChatCancellation(rawInput);
      if (chatOwners.get(requestId) !== event.sender) {
        throw new Error("Castle cannot cancel that chat request.");
      }
      chat.cancel(requestId);
    },
  );

  ipcMain.handle(getAiChatAuditChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    return chatAudit.snapshot();
  });

  ipcMain.handle(clearAiChatAuditChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    return chatAudit.clear();
  });

  ipcMain.handle(retryContentServiceChannel, async (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    const service = requireRunningContentService(serviceAccess);
    try {
      const state = await service.request("refresh", {});
      if (!serviceAccess) throw new Error("Castle content service is unavailable.");
      serviceAccess.status = {
        state: "ready",
        message: "Castle content is current.",
        generatedAt: state.generatedAt,
      };
      publishContentServiceStatus(serviceAccess.status);
      return serviceAccess.status;
    } catch (reason) {
      if (serviceAccess) {
        serviceAccess.status = {
          state: "stale",
          message: reason instanceof Error ? reason.message : String(reason),
          generatedAt: serviceAccess.status.generatedAt,
        };
        publishContentServiceStatus(serviceAccess.status);
      }
      throw reason;
    }
  });

  ipcMain.handle(restartAppChannel, (event: IpcMainInvokeEvent) => {
    assertTrustedIpcSenderUrl(
      event.senderFrame?.url,
      MAIN_WINDOW_VITE_DEV_SERVER_URL,
    );
    app.relaunch();
    app.exit(0);
  });
}

async function confirmCodexRequest(
  preview: ExternalRequestPreview,
  chatOwners: ReadonlyMap<string, WebContents>,
) {
  const permitted = externalRequestAllowedByPolicy(
    {
      schemaVersion: 1,
      externalTransmission: "confirm_each_request",
      excludedSections: [],
      excludedNoteIds: [],
    },
  );
  if (!permitted) return false;

  const selectedNotes = preview.request.attachedNoteIds.length;
  const scope = [
    selectedNotes === 0
      ? "• No notes explicitly attached"
      : `• ${selectedNotes} explicitly attached note${selectedNotes === 1 ? "" : "s"}`,
    preview.request.searchLibrary
      ? `• Search Castle for up to ${preview.maximumSources} relevant note excerpts`
      : "• Library-wide search is off",
  ].join("\n");
  const question = preview.request.question.length > 420
    ? `${preview.request.question.slice(0, 419)}…`
    : preview.request.question;
  const options = {
    type: "question" as const,
    title: "Send message to OpenAI?",
    message: `Send this message to ${preview.provider.name}?`,
    detail: `“${question}”\n\nScope\n${scope}\n\nCastle will send only the approved message and selected context (up to ${preview.maximumContextCharacters.toLocaleString()} characters).`,
    buttons: ["Send", "Cancel"],
    defaultId: 1,
    cancelId: 1,
    noLink: true,
  };
  const owner = chatOwners.get(preview.request.requestId);
  const parentWindow = owner && !owner.isDestroyed()
    ? BrowserWindow.fromWebContents(owner)
    : null;
  const result = parentWindow && !parentWindow.isDestroyed()
    ? await dialog.showMessageBox(parentWindow, options)
    : await dialog.showMessageBox(options);
  return result.response === 0;
}

async function createMainWindow() {
  const mainWindow = new BrowserWindow({
    width: 1440,
    height: 960,
    minWidth: 820,
    minHeight: 600,
    backgroundColor: "#060606",
    icon: castleRuntimeIconPath(),
    show: false,
    title: castleApplicationName,
    ...createCastleWindowChrome(process.platform),
    webPreferences: {
      preload: path.join(__dirname, "preload.cjs"),
      contextIsolation: true,
      devTools: !app.isPackaged,
      nodeIntegration: false,
      sandbox: true,
      webSecurity: true,
      webviewTag: true,
    },
  });

  secureWebContents(mainWindow.webContents);
  mainWindow.on("enter-full-screen", () => {
    mainWindow.webContents.send(fullScreenStateChannel, true);
  });
  mainWindow.on("leave-full-screen", () => {
    mainWindow.webContents.send(fullScreenStateChannel, false);
  });
  mainWindow.once("ready-to-show", () => mainWindow.show());

  if (MAIN_WINDOW_VITE_DEV_SERVER_URL) {
    await mainWindow.loadURL(MAIN_WINDOW_VITE_DEV_SERVER_URL);
  } else {
    await mainWindow.loadURL("castle://app/");
  }
  return mainWindow;
}

void app.whenReady().then(async () => {
  const appIconPath = castleRuntimeIconPath();
  if (process.platform === "darwin" && app.dock && isFile(appIconPath)) {
    app.dock.setIcon(appIconPath);
  }

  session.defaultSession.setPermissionCheckHandler(() => false);
  session.defaultSession.setPermissionRequestHandler(
    (_webContents, _permission, callback) => callback(false),
  );
  const canvasPreviewSession = session.fromPartition(canvasPreviewPartition);
  canvasPreviewSession.setPermissionCheckHandler(() => false);
  canvasPreviewSession.setPermissionRequestHandler(
    (_webContents, _permission, callback) => callback(false),
  );
  canvasPreviewSession.on("will-download", (event) => event.preventDefault());

  const settings = readCurrentDesktopSettings();
  const libraryRoot = selectedStartupLibraryRoot(settings);
  logDesktopDiagnostic("resolved startup settings", {
    dataRoot: desktopDataRoot(),
    hasSelectedLibrary: Boolean(libraryRoot),
    rememberedLibraryCount: settings.recentLibraryRoots.length,
  });

  const cacheRoot = libraryRoot
    ? path.join(
        desktopDataRoot(),
        "libraries",
        libraryCacheKey(libraryRoot),
        "snapshot",
      )
    : path.join(desktopDataRoot(), "no-library");
  const cachedPublicRoot = path.join(cacheRoot, "public");
  const hasCachedSnapshot = isFile(
    path.join(cachedPublicRoot, "generated", "catalog.json"),
  );
  const serviceAccess: DesktopServiceAccess | null = libraryRoot
    ? {
        service: null,
        status: {
          state: "starting",
          message: "Castle is checking the library for changes.",
          generatedAt: "",
        },
      }
    : null;
  registerDesktopIpc(libraryRoot, serviceAccess);
  const menu = Menu.getApplicationMenu() ?? new Menu();
  const projectFileAction = async (create: boolean) => {
    try {
      const result = await dialog.showSaveDialog({
        title: create ? "New Castle Project" : "Save Project Copy",
        defaultPath: "Untitled.castle",
        filters: [{ name: "Castle project", extensions: ["castle"] }],
      });
      if (result.canceled || !result.filePath) return;
      const destination = result.filePath.toLowerCase().endsWith(".castle")
        ? result.filePath
        : result.filePath + ".castle";
      if (create) {
        const binary = nativeBinaryPath();
        await promisify(execFile)(binary, ["project", "create", destination]);
      } else {
        await requireContentService(serviceAccess).request("saveProjectCopy", {
          destination,
        });
      }
      await dialog.showMessageBox({
        message: "Project saved",
        detail: destination,
      });
    } catch (reason) {
      dialog.showErrorBox("Castle could not save the project", String(reason));
    }
  };
  menu.append(
    new MenuItem({
      label: "Project",
      submenu: [
        {
          label: "Add Media…",
          enabled: Boolean(libraryRoot && isFile(libraryRoot)),
          click: async () => {
            try {
              const selected = await dialog.showOpenDialog({
                title: "Add project media",
                properties: ["openFile"],
              });
              if (selected.canceled || !selected.filePaths[0]) return;
              const service = requireContentService(serviceAccess);
              const relative = await service.request("addProjectMedia", {
                source: selected.filePaths[0],
              });
              await dialog.showMessageBox({
                message: "Media added",
                detail: relative,
              });
            } catch (reason) {
              dialog.showErrorBox("Castle could not add media", String(reason));
            }
          },
        },
        { label: "New Project…", click: () => void projectFileAction(true) },
        {
          label: "Save a Copy…",
          enabled: Boolean(libraryRoot),
          click: () => void projectFileAction(false),
        },
      ],
    }),
  );
  Menu.setApplicationMenu(menu);

  const projectFile = Boolean(libraryRoot && isFile(libraryRoot));
  if (MAIN_WINDOW_VITE_DEV_SERVER_URL && projectFile) {
    // Serve live project resources from the same origin as the Vite renderer.
    const dev = new URL(MAIN_WINDOW_VITE_DEV_SERVER_URL);
    protocol.handle(dev.protocol.slice(0, -1), (request) => {
      const url = new URL(request.url);
      if (
        url.origin === dev.origin &&
        /^\/(generated|assets|content-assets)\//.test(url.pathname)
      ) {
        return servePackagedAsset(
          "",
          cachedPublicRoot,
          request,
          serviceAccess?.service?.mediaBase,
        );
      }
      return net.fetch(request, { bypassCustomProtocolHandlers: true });
    });
  } else if (!MAIN_WINDOW_VITE_DEV_SERVER_URL) {
    registerPackagedProtocol(cachedPublicRoot, serviceAccess);
  }
  let mainWindowPromise =
    !libraryRoot ||
    (!projectFile && (MAIN_WINDOW_VITE_DEV_SERVER_URL || hasCachedSnapshot))
      ? createMainWindow()
      : null;
  let nativeService: CastleNativeService | null = null;

  app.on("activate", () => {
    if (BrowserWindow.getAllWindows().length === 0) void createMainWindow();
  });

  if (!libraryRoot || !serviceAccess) {
    await mainWindowPromise;
    return;
  }

  try {
    const binaryPath = nativeBinaryPath();
    logDesktopDiagnostic("starting native content service", {
      binaryPath,
      cacheRoot,
    });
    nativeService = await CastleNativeService.start({
      binaryPath,
      libraryRoot,
      repositoryRoot: repositoryRootForLibrary(libraryRoot),
      cacheRoot,
      readyTimeoutMilliseconds: projectFile ? 120_000 : undefined,
    });
    logDesktopDiagnostic("native snapshot is ready", {
      generatedAt: nativeService.state.generatedAt,
    });
  } catch (reason) {
    const message = reason instanceof Error ? reason.message : String(reason);
    logDesktopDiagnostic("local snapshot failed", { message });
    serviceAccess.status = {
      state: "unavailable",
      message,
      generatedAt: "",
    };
    if (mainWindowPromise) {
      await mainWindowPromise;
      publishContentServiceStatus(serviceAccess.status);
    } else {
      if (projectFile && settings.activeLibraryRoot === libraryRoot) {
        // Keep the failed project in Recents and reopen the chooser on the next launch.
        writeDesktopSettings(desktopSettingsPath(), {...settings, activeLibraryRoot: null});
      }
      dialog.showErrorBox("Castle could not open the library", message);
      app.quit();
    }
    return;
  }

  serviceAccess.service = nativeService;
  serviceAccess.status = {
    state: "ready",
    message: "Castle content is current.",
    generatedAt: nativeService.state.generatedAt,
  };
  nativeService.onSnapshotChanged((state) => {
    serviceAccess.status = {
      state: "ready",
      message: "Castle content is current.",
      generatedAt: state.generatedAt,
    };
    publishContentServiceStatus(serviceAccess.status);
  });
  nativeService.onSourceChanged((change) => {
    for (const window of BrowserWindow.getAllWindows()) {
      if (!window.isDestroyed()) {
        window.webContents.send(sourceChangeChannel, change);
      }
    }
  });
  nativeService.onContentDelta((delta) => {
    for (const window of BrowserWindow.getAllWindows()) {
      if (!window.isDestroyed()) {
        window.webContents.send(contentDeltaChannel, delta);
      }
    }
  });
  nativeService.onSnapshotError((reason) => {
    console.error("[castle] Library regeneration failed", reason);
    serviceAccess.status = {
      state: "stale",
      message: reason.message,
      generatedAt: serviceAccess.status.generatedAt,
    };
    publishContentServiceStatus(serviceAccess.status);
  });
  nativeService.onExit((reason) => {
    console.error("[castle] Native content service stopped", reason);
    serviceAccess.status = {
      state: "unavailable",
      message: reason.message,
      generatedAt: serviceAccess.status.generatedAt,
    };
    serviceAccess.service = null;
    publishContentServiceStatus(serviceAccess.status);
  });
  app.once("before-quit", () => nativeService.stop());
  mainWindowPromise ??= createMainWindow();
  await mainWindowPromise;
  publishContentServiceStatus(serviceAccess.status);
});

app.on("window-all-closed", () => {
  if (process.platform !== "darwin") app.quit();
});
