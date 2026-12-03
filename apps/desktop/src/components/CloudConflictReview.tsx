import { useEffect, useState } from "react";
import type { CastleDesktopServices } from "../platform/castle_platform";
import {
  parseCloudStatus,
  parseReviews,
  type CloudStatus,
} from "../platform/cloud";

export function CloudConflictReview({
  services,
  status,
  task,
}: {
  services: CastleDesktopServices;
  status: CloudStatus;
  task?: string;
}) {
  const [reviews, setReviews] = useState<ReturnType<typeof parseReviews>>([]);
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  if (
    !status.endpoint ||
    !status.project ||
    !status.conflicts ||
    (task && !status.taskConflicts?.includes(task))
  )
    return null;
  const { endpoint, project } = status;
  async function run(work: () => Promise<void>) {
    setBusy(true);
    setError("");
    try {
      await work();
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <section aria-label="Conflicting edits">
      <button
        type="button"
        disabled={busy}
        onClick={() =>
          void run(async () => {
            const result = parseReviews(
              await services.cloud({ action: "conflicts", endpoint, project }),
            );
            setReviews(task ? result.filter((r) => r.task === task) : result);
          })
        }
      >
        Review conflicting edits
      </button>
      {reviews.map((review) => (
        <section key={review.operation}>
          <h3>{review.path}</h3>
          <p>Shared version</p>
          <pre>{review.shared}</pre>
          <p>Incoming version</p>
          <pre>{review.incoming}</pre>
          {[false, true].map((incoming) => (
            <button
              type="button"
              disabled={busy}
              key={String(incoming)}
              onClick={() =>
                void run(async () => {
                  await services.cloud({
                    action: "resolve",
                    endpoint,
                    project,
                    conflict: review.operation,
                    head: review.head,
                    operation: crypto.randomUUID().replaceAll("-", ""),
                    use_incoming: incoming,
                    rename_to: incoming ? review.recoveryPath : undefined,
                  });
                  setReviews((current) =>
                    current.filter((r) => r.operation !== review.operation),
                  );
                })
              }
            >
              {incoming
                ? review.recoveryPath
                  ? `Save incoming as ${review.recoveryPath}`
                  : "Use incoming version"
                : "Keep shared version"}
            </button>
          ))}
        </section>
      ))}
      {error && <p role="alert">{error}</p>}
    </section>
  );
}

export function TaskCloudConflict({
  services,
  task,
}: {
  services: CastleDesktopServices;
  task: string;
}) {
  const [status, setStatus] = useState<CloudStatus>({ enabled: false });
  useEffect(() => {
    let live = true;
    async function read() {
      try {
        const next = parseCloudStatus(
          await services.cloud({ action: "status" }),
        );
        if (live) setStatus(next);
      } catch {
        if (live) setStatus({ enabled: false });
      }
    }
    void read();
    const timer = setInterval(() => void read(), 5000);
    return () => {
      live = false;
      clearInterval(timer);
    };
  }, [services]);
  return (
    <CloudConflictReview services={services} status={status} task={task} />
  );
}
