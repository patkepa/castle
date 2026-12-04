// The outbox and the edit share an IndexedDB transaction. Each pull page also
// commits its cursor and its changes together, including acknowledged retries.
const open = new Promise((resolve, reject) => {
  const req = indexedDB.open("castle-cloud", 1);
  req.onupgradeneeded = () => req.result.createObjectStore("project");
  req.onsuccess = () => resolve(req.result);
  req.onerror = () => reject(req.error);
});

export const id = () => crypto.randomUUID().replaceAll("-", "");
export async function update(key, change) {
  const db = await open;
  return new Promise((resolve, reject) => {
    const tx = db.transaction("project", "readwrite");
    const store = tx.objectStore("project");
    const req = store.get(key);
    let value;
    let cause;
    req.onsuccess = () => {
      try {
        value = req.result ?? {
          entries: {},
          pending: [],
          conflicts: {},
          cursor: 0,
        };
        change(value);
        store.put(value, key);
      } catch (error) {
        cause = error;
        tx.abort();
      }
    };
    tx.oncomplete = () => resolve(value);
    tx.onabort = () => reject(cause ?? tx.error);
    tx.onerror = () => reject(tx.error);
  });
}
export async function read(key) {
  const db = await open;
  return new Promise((resolve, reject) => {
    const req = db.transaction("project").objectStore("project").get(key);
    req.onsuccess = () => resolve(req.result);
    req.onerror = () => reject(req.error);
  });
}
export async function rpc(request, path = "/v1/sync", signal) {
  const response = await fetch(path, {
    signal,
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(request),
  });
  const result = await response.json();
  if (!response.ok) throw new Error(result.error || "Server unavailable");
  return result;
}
export function localEdit(project, identity, entry, expected) {
  const previous = project.entries[identity];
  if ((previous?.head ?? null) !== expected)
    throw new Error(
      "This entry changed. Reopen it before saving. Your draft is still here.",
    );
  if (
    Object.entries(project.entries).some(
      ([other, value]) =>
        other !== identity && value.entry?.path === entry.path,
    )
  )
    throw new Error("That path is already in use.");
  const operation = id();
  project.pending.push({
    identity,
    operation,
    parent: expected,
    parent_pending: project.pending.some((c) => c.operation === expected),
    entry,
  });
  project.entries[identity] = { head: operation, entry };
}
export function apply(project, revisions) {
  for (const rev of revisions) {
    if (rev.cursor <= project.cursor) continue;
    const c = rev.change;
    project.pending = project.pending.filter(
      (p) => p.operation !== c.operation,
    );
    if (c.resolves) delete project.conflicts[c.resolves];
    if (rev.conflict) project.conflicts[c.operation] = rev;
    if (!project.pending.some((p) => p.identity === c.identity)) {
      if (rev.result)
        project.entries[c.identity] = { head: c.operation, entry: rev.result };
      else delete project.entries[c.identity];
    }
    project.cursor = rev.cursor;
  }
}
export async function sync(key, project) {
  return navigator.locks.request("castle-sync:" + key, async () => {
    const initial = await read(key);
    for (const change of initial.pending)
      await rpc({ action: "push", project, change });
    for (;;) {
      const current = await read(key);
      const page = await rpc({
        action: "pull",
        project,
        after: current.cursor,
      });
      if (!page.length) return current;
      await update(key, (state) => apply(state, page));
    }
  });
}

export async function attachment(key, project, entry) {
  const buffers = [];
  for (const hash of entry.content.chunks) {
    const cacheKey = key + ":chunk:" + hash;
    let bytes = await read(cacheKey);
    if (!bytes) {
      const encoded = await rpc({ action: "get_chunk", project, digest: hash });
      bytes = Uint8Array.from(atob(encoded), (c) => c.charCodeAt(0));
      const digest = new Uint8Array(
        await crypto.subtle.digest("SHA-256", bytes),
      );
      if (
        Array.from(digest, (b) => b.toString(16).padStart(2, "0")).join("") !==
        hash
      )
        throw new Error("Attachment integrity check failed");
      const db = await open;
      await new Promise((resolve, reject) => {
        const tx = db.transaction("project", "readwrite");
        tx.objectStore("project").put(bytes, cacheKey);
        tx.oncomplete = resolve;
        tx.onabort = () => reject(tx.error);
      });
    }
    buffers.push(bytes);
  }
  return new Blob(buffers);
}
