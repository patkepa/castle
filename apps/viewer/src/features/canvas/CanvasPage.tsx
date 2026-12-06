import { Icon } from "@patkepa/kantzen-ui/primitives";
import {
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import type { Note, Task } from "../../types";
import { CanvasEditor } from "./CanvasEditor";
import {
  readLastOpenedCanvasPath,
  writeLastOpenedCanvasPath,
} from "./canvasPreferences";
import { fetchGeneratedCanvasCatalog, type GeneratedCanvas } from "./generated_canvas_library";
import { parseJsonCanvas, type JsonCanvas } from "./jsonCanvas";

interface OpenCanvas {
  file: GeneratedCanvas;
  data: JsonCanvas;
}

export function CanvasPage({
  notes,
  tasks,
  onOpenNote,
}: {
  notes: readonly Note[];
  tasks: readonly Task[];
  onOpenNote: (note: Note) => void;
}) {
  const [canvases, setCanvases] = useState<GeneratedCanvas[]>([]);
  const [activeCanvas, setActiveCanvas] = useState<OpenCanvas | null>(null);
  const [loading, setLoading] = useState(true);
  const [openingPath, setOpeningPath] = useState("");
  const [error, setError] = useState("");
  const restoredCanvasRef = useRef(false);

  const refreshCanvases = useCallback(async () => {
    setLoading(true);
    setError("");
    try {
      setCanvases(await fetchGeneratedCanvasCatalog());
    } catch (reason) {
      setError(errorMessage(reason, "Castle could not read the canvas library."));
    } finally {
      setLoading(false);
    }
  }, []);

  useEffect(() => {
    void refreshCanvases();
  }, [refreshCanvases]);

  const openManagedCanvas = useCallback(
    async (file: GeneratedCanvas) => {
      setOpeningPath(file.relativePath);
      setError("");
      try {
        const data = parseJsonCanvas(await fetchCanvasSource(file.contentPath));
        setActiveCanvas({ file, data });
        writeLastOpenedCanvasPath(file.relativePath);
      } catch (reason) {
        setError(errorMessage(reason, "Castle could not open this canvas."));
      } finally {
        setOpeningPath("");
      }
    },
    [],
  );

  useEffect(() => {
    if (loading || activeCanvas || restoredCanvasRef.current) return;
    restoredCanvasRef.current = true;
    const lastOpenedPath = readLastOpenedCanvasPath();
    const lastOpenedCanvas = canvases.find(
      (canvas) => canvas.relativePath === lastOpenedPath,
    );
    if (lastOpenedCanvas) void openManagedCanvas(lastOpenedCanvas);
  }, [activeCanvas, canvases, loading, openManagedCanvas]);

  return (
    <main className="canvas-page" aria-label="Canvas">
      <CanvasLibraryRail
        activePath={activeCanvas?.file.relativePath ?? ""}
        canvases={canvases}
        loading={loading}
        openingPath={openingPath}
        onOpenCanvas={(file) => void openManagedCanvas(file)}
      />
      <section className="canvas-main">
        {error ? (
          <div className="canvas-error" role="alert">
            <Icon icon="error" aria-hidden="true" />
            <span>{error}</span>
            <button type="button" onClick={() => setError("")} aria-label="Dismiss error">
              <Icon icon="small-cross" aria-hidden="true" />
            </button>
          </div>
        ) : null}
        {activeCanvas ? (
          <CanvasEditor
            autoSave={false}
            data={activeCanvas.data}
            fileName={activeCanvas.file.name}
            key={activeCanvas.file.relativePath}
            notes={notes}
            tasks={tasks}
            readOnly
            onChange={() => {}}
            onSave={async () => {}}
            onOpenNote={onOpenNote}
            onDownload={() => downloadCanvasFromPath(activeCanvas.file.name, activeCanvas.file.contentPath)}
          />
        ) : (
          <CanvasWelcome loading={loading} />
        )}
      </section>
    </main>
  );
}

function CanvasLibraryRail({
  activePath,
  canvases,
  loading,
  openingPath,
  onOpenCanvas,
}: {
  activePath: string;
  canvases: GeneratedCanvas[];
  loading: boolean;
  openingPath: string;
  onOpenCanvas: (canvas: GeneratedCanvas) => void;
}) {
  return (
    <aside className="canvas-library" aria-label="Canvas files">
      <div className="canvas-library-heading">
        <span>Canvases</span>
      </div>
      <div className="canvas-file-list">
        {canvases.map((canvas) => (
          <button
            className={canvas.relativePath === activePath ? "is-active" : ""}
            disabled={Boolean(openingPath)}
            key={canvas.relativePath}
            type="button"
            onClick={() => onOpenCanvas(canvas)}
          >
            <Icon
              icon={openingPath === canvas.relativePath ? "refresh" : "grid-view"}
              aria-hidden="true"
            />
            <span>
              <strong>{displayCanvasName(canvas.name)}</strong>
              <small title={canvas.relativePath}>
                {displayCanvasLocation(canvas.relativePath, canvas.modifiedAt)}
              </small>
            </span>
          </button>
        ))}
        {!loading && canvases.length === 0 ? (
          <p className="canvas-library-empty">
            This Cloudflare build does not contain any published library canvases.
          </p>
        ) : null}
      </div>
    </aside>
  );
}

function CanvasWelcome({
  loading,
}: {
  loading: boolean;
}) {
  return (
    <div className="canvas-welcome">
      <div className="canvas-welcome-mark" aria-hidden="true">
        <Icon icon={loading ? "refresh" : "grid-view"} size={28} />
      </div>
      <h1>{loading ? "Reading your canvases…" : "Map ideas in open space"}</h1>
      <p>Published library canvases will appear here as read-only snapshots.</p>
    </div>
  );
}

function downloadCanvasFromPath(name: string, sourcePath: string) {
  const anchor = document.createElement("a");
  anchor.href = sourcePath;
  anchor.download = name;
  anchor.click();
}

async function fetchCanvasSource(path: string) {
  const response = await fetch(path);
  if (!response.ok) throw new Error(`Generated canvas returned ${response.status}`);
  return response.text();
}

function displayCanvasName(name: string) {
  return name.replace(/\.canvas$/i, "").replaceAll("_", " ");
}

function displayCanvasLocation(relativePath: string, modifiedAt: string) {
  const folder = relativePath.split("/").slice(0, -1).join(" / ");
  const modified = formatModified(modifiedAt);
  return folder ? `${folder} · ${modified}` : modified;
}

function formatModified(value: string) {
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return "Unknown date";
  const difference = Date.now() - date.getTime();
  if (difference < 60_000) return "Just now";
  if (difference < 3_600_000) return `${Math.max(1, Math.floor(difference / 60_000))}m ago`;
  if (difference < 86_400_000) return `${Math.floor(difference / 3_600_000)}h ago`;
  return new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" }).format(date);
}

function errorMessage(reason: unknown, fallback: string) {
  return reason instanceof Error ? reason.message : fallback;
}
