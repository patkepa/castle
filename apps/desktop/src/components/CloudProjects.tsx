import { CloudConflictReview } from "./CloudConflictReview";
import { useEffect, useState } from "react";
import type { CastleDesktopServices } from "../platform/castle_platform";
import {
  parseCloudStatus,
  parseProjects,
  type CloudStatus,
} from "../platform/cloud";

export function CloudProjects({
  services,
  active,
}: {
  services: CastleDesktopServices;
  active: boolean;
}) {
  const [expanded, setExpanded] = useState(false);
  const [endpoint, setEndpoint] = useState("");
  const [ticket, setTicket] = useState("");
  const [projects, setProjects] = useState<ReturnType<
    typeof parseProjects
  > | null>(null);
  const [status, setStatus] = useState<CloudStatus | null>(null);
  const [attachments, setAttachments] = useState<string[]>([]);
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!expanded || !active) return;
    let live = true;
    const refresh = async () => {
      try {
        const next = parseCloudStatus(
          await services.cloud({ action: "status" }),
        );
        if (live) setStatus(next);
      } catch (reason) {
        if (live) setError(String(reason));
      }
    };
    void refresh();
    const timer = setInterval(() => void refresh(), 3000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [expanded, active, services]);

  async function run(work: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (reason) {
      setError(String(reason));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section>
      <button
        type="button"
        aria-expanded={expanded}
        onClick={() => setExpanded(!expanded)}
      >
        Cloud projects
      </button>
      {expanded && (
        <fieldset disabled={busy}>
          {status?.enabled && (
            <p role="status">
              {status.conflicts
                ? `${status.conflicts} conflicts to review`
                : status.error
                  ? "Offline · saved on device"
                  : status.pending
                    ? `Saved on this device · ${status.pending} pending`
                    : "Synced"}{" "}
              · {status.endpoint}
            </p>
          )}
          <form
            onSubmit={(event) => {
              event.preventDefault();
              void run(async () => {
                setTicket("");
                setProjects(
                  parseProjects(
                    await services.cloud({
                      action: "connect",
                      endpoint,
                      ticket,
                    }),
                  ),
                );
              });
            }}
          >
            <label>
              Server URL
              <input
                type="url"
                required
                value={endpoint}
                onChange={(e) => {
                  setEndpoint(e.target.value);
                  setProjects(null);
                }}
              />
            </label>
            <label>
              One-time sign-in ticket
              <input
                type="password"
                autoComplete="off"
                value={ticket}
                onChange={(e) => setTicket(e.target.value)}
              />
            </label>
            <button type="submit">Connect</button>
          </form>
          {projects && active && !status?.enabled && (
            <button
              type="button"
              onClick={() =>
                void run(async () => {
                  setStatus(
                    parseCloudStatus(
                      await services.cloud({ action: "enable", endpoint }),
                    ),
                  );
                })
              }
            >
              Enable sync for this project
            </button>
          )}
          {projects?.map((project) => (
            <button
              key={project.id}
              type="button"
              onClick={() =>
                void run(async () => {
                  await services.cloud({
                    action: "open",
                    endpoint,
                    project: project.id,
                  });
                  await services.restartApp();
                })
              }
            >
              Open {project.name}
            </button>
          ))}
          {projects?.length === 0 && <p>No cloud projects yet.</p>}
          {status?.enabled && (
            <>
              <button
                type="button"
                onClick={() =>
                  void run(async () => {
                    if (await services.cloud({ action: "recover" }))
                      setNotice("Recovery archive saved");
                  })
                }
              >
                Export pending edits
              </button>
              <button
                type="button"
                onClick={() =>
                  void run(async () => {
                    const files = await services.cloud({
                      action: "attachments",
                    });
                    if (
                      !Array.isArray(files) ||
                      !files.every((p: unknown) => typeof p === "string")
                    )
                      throw new Error("Invalid attachments");
                    setAttachments(files);
                  })
                }
              >
                Offline attachments
              </button>
              {attachments.map((path) => (
                <button
                  type="button"
                  key={path}
                  onClick={() =>
                    void run(async () => {
                      await services.cloud({ action: "pin", path });
                      setNotice(path + " is available offline");
                    })
                  }
                >
                  Keep offline · {path}
                </button>
              ))}
              <CloudConflictReview services={services} status={status} />
              {notice && <p role="status">{notice}</p>}
            </>
          )}
          {error && <p role="alert">{error}</p>}
        </fieldset>
      )}
    </section>
  );
}
