import {
  id,
  read,
  update,
  rpc,
  localEdit,
  sync,
  attachment,
} from "/replica.js";

const el = (name) => document.getElementById(name);
const sessionKey = "castle-cloud-account";
let account = localStorage.getItem(sessionKey);
let projectList = [];
let project;
let state;
let tab = "tasks";
let editing;
let transferring;
let refreshAgain = false;
let watchController;
let watchRetry = 0;
const key = () => JSON.stringify([account, project]);
const cacheKey = () => "castle-cloud-projects:" + account;
const notice = (message) => {
  el("status").textContent = message;
};
const fail = (error) => {
  el("error").textContent = error.message || String(error);
};
const action = (fn) => async (event) => {
  event?.preventDefault();
  el("error").textContent = "";
  try {
    await fn(event);
  } catch (error) {
    fail(error);
  }
};
function textButton(label, fn) {
  const button = document.createElement("button");
  button.type = "button";
  button.textContent = label;
  button.onclick = action(fn);
  return button;
}
function meta(source, field) {
  const header = /^---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/.exec(source)?.[1];
  return header
    ?.match(new RegExp("^" + field + ":\\s*(.+)$", "m"))?.[1]
    ?.trim()
    .replace(/^["']|["']$/g, "");
}
function openEditor(identity, entry, head) {
  editing = { identity, head };
  el("path").value = entry.path;
  el("source").value = entry.content.source;
  el("editor").hidden = false;
  el("source").focus();
}
function render() {
  if (!state) return;
  const task = tab === "tasks";
  const role = projectList.find((p) => p.id === project)?.role;
  const viewer = role === "viewer" || role === "removed";
  el("create").disabled = viewer;
  el("members").hidden =
    projectList.find((p) => p.id === project)?.role !== "owner";
  el("invite").hidden =
    projectList.find((p) => p.id === project)?.role !== "owner";
  el("edit").querySelector("button").disabled = viewer;
  el("tasks").setAttribute("aria-pressed", String(task));
  el("documents").setAttribute("aria-pressed", String(!task));
  el("create").textContent = task ? "Add task" : "Add document";
  const fragment = document.createDocumentFragment();
  for (const [identity, { entry, head }] of Object.entries(state.entries).sort(
    (a, b) => a[1].entry.path.localeCompare(b[1].entry.path),
  )) {
    if (
      !task &&
      entry.content.kind === "binary" &&
      entry.path.toLowerCase().includes(el("search").value.toLowerCase())
    ) {
      const row = document.createElement("div");
      row.className = "row";
      row.append(
        textButton("Keep offline · " + entry.path, async () => {
          await attachment(key(), project, entry);
          notice("Available offline");
        }),
        textButton("Download", async () => {
          const blob = await attachment(key(), project, entry);
          const link = document.createElement("a");
          link.href = URL.createObjectURL(blob);
          link.download = entry.path.split("/").at(-1);
          link.click();
          setTimeout(() => URL.revokeObjectURL(link.href), 1000);
        }),
      );
      fragment.append(row);
      continue;
    }
    if (entry.content.kind !== "text" || !/\.mdx?$/i.test(entry.path)) continue;
    const source = entry.content.source;
    if (
      (meta(source, "type") === "task") !== task ||
      !(entry.path + source)
        .toLowerCase()
        .includes(el("search").value.toLowerCase())
    )
      continue;
    const row = document.createElement("div");
    row.className = "row";
    const title =
      meta(source, "title") || source.match(/^# (.+)$/m)?.[1] || entry.path;
    if (task) {
      const checkbox = document.createElement("input");
      checkbox.type = "checkbox";
      checkbox.disabled = viewer;
      checkbox.checked = meta(source, "status") === "done";
      checkbox.setAttribute("aria-label", "Complete " + title);
      checkbox.onchange = action(async () => {
        const updated = source.replace(
          /^(---\r?\n)([\s\S]*?)(\r?\n---)/,
          (_, start, header, end) => {
            const status = "status: " + (checkbox.checked ? "done" : "todo");
            return (
              start +
              (/^status:.*$/m.test(header)
                ? header.replace(/^status:.*$/m, status)
                : header + "\n" + status) +
              end
            );
          },
        );
        await save(
          identity,
          { path: entry.path, content: { kind: "text", source: updated } },
          head,
        );
      });
      row.append(checkbox);
    }
    const button = textButton(title, () => openEditor(identity, entry, head));
    const path = document.createElement("small");
    path.textContent = entry.path;
    if (!task) button.append(path);
    row.append(button);
    fragment.append(row);
  }
  if (!fragment.childNodes.length) {
    const p = document.createElement("p");
    p.className = "empty";
    p.textContent = el("search").value
      ? "No matches"
      : task
        ? "No tasks"
        : "No documents";
    fragment.append(p);
  }
  el("list").replaceChildren(fragment);
  el("review").replaceChildren();
  for (const rev of Object.values(state.conflicts)) {
    const block = document.createElement("details");
    const title = document.createElement("summary");
    title.textContent =
      "Review " +
      (rev.result?.path ?? rev.change.entry?.path ?? "deleted entry");
    const content = document.createElement("pre");
    content.textContent =
      "Shared version\n" +
      (state.entries[rev.change.identity]?.entry.content.source ?? "Deleted") +
      "\n\nIncoming version\n" +
      (rev.change.entry?.content.source ?? "Deleted");
    block.append(title, content);
    for (const incoming of [false, true])
      block.append(
        textButton(
          incoming ? "Use incoming version" : "Keep shared version",
          async () => {
            const conflicts = await rpc({ action: "conflicts", project });
            const match = conflicts.find(
              (c) => c.revision.change.operation === rev.change.operation,
            );
            if (
              match &&
              match.head !==
                (state.entries[rev.change.identity]?.head ??
                  rev.change.operation)
            )
              throw new Error(
                "The shared version changed. Sync and review it again.",
              );
            if (match)
              await rpc({
                action: "resolve",
                project,
                conflict: rev.change.operation,
                head: match.head,
                operation: id(),
                use_incoming: incoming,
                rename_to: incoming ? match.recovery_path : null,
              });
            await refresh();
          },
        ),
      );
    el("review").append(block);
  }
  notice(
    role === "removed"
      ? "Access removed · local changes available"
      : state.pending.length
        ? "Saved on this device"
        : navigator.onLine
          ? "Synced"
          : "Offline",
  );
}
async function refresh() {
  if (!project) return;
  if (transferring) {
    refreshAgain = true;
    return transferring;
  }
  transferring = (async () => {
    do {
      refreshAgain = false;
      await refreshOnce();
    } while (refreshAgain);
  })();
  try {
    await transferring;
  } finally {
    transferring = undefined;
  }
}
async function refreshOnce() {
  if (projectList.find((p) => p.id === project)?.role === "removed") {
    notice("Access removed · local changes available");
    return;
  }
  const target = key();
  try {
    const synced = await sync(target, project);
    if (target === key()) {
      state = synced;
      render();
    }
  } catch (error) {
    if (target === key()) {
      notice("Offline · saved on device");
      if (navigator.onLine) fail(error);
    }
  }
}
function stopWatch() {
  watchController?.abort();
  watchController = undefined;
}
async function watchProject() {
  if (
    watchController ||
    document.hidden ||
    !state ||
    !project ||
    !navigator.onLine ||
    projectList.find((p) => p.id === project)?.role === "removed" ||
    Date.now() < watchRetry
  )
    return;
  const controller = new AbortController();
  watchController = controller;
  const target = key();
  try {
    while (!controller.signal.aborted && target === key()) {
      const cursor = await rpc(
        { action: "watch", project, after: state.cursor },
        "/v1/sync",
        controller.signal,
      );
      if (target !== key() || controller.signal.aborted) break;
      if (cursor > state.cursor) {
        await refresh();
        if (state.cursor < cursor) throw new Error("Sync delayed");
      }
    }
  } catch {
    if (!controller.signal.aborted) watchRetry = Date.now() + 60000;
  } finally {
    if (watchController === controller) watchController = undefined;
  }
}
async function save(identity, entry, head) {
  if (
    entry.path
      .split("/")
      .some(
        (part) =>
          !part || part === "." || part === ".." || /[\\:\0]/.test(part),
      )
  )
    throw new Error("Choose a valid project path");
  state = await update(key(), (current) =>
    localEdit(current, identity, entry, head),
  );
  render();
  void refresh();
}
async function selectProject() {
  if (editing && !confirm("Discard the unsaved draft?")) {
    el("projects").value = project;
    return;
  }
  stopWatch();
  if (transferring) await transferring.catch(() => {});
  editing = null;
  el("editor").hidden = true;
  project = el("projects").value;
  if (!project) {
    state = null;
    el("list").textContent = "No shared projects";
    el("create").disabled = true;
    return;
  }
  el("export").href = "/v1/export/" + project;
  state = await update(key(), () => {});
  render();
  await refresh();
  void watchProject();
}
async function load() {
  el("workspace").hidden = !account;
  el("login").hidden = !!account;
  if (!account) return;
  projectList = JSON.parse(localStorage.getItem(cacheKey()) || "[]");
  try {
    const remote = await rpc({ action: "projects" });
    const accessible = new Set(remote.map((entry) => entry.id));
    for (const cached of projectList) {
      if (accessible.has(cached.id)) continue;
      const replica = await read(JSON.stringify([account, cached.id]));
      if (
        replica?.pending.length ||
        Object.keys(replica?.conflicts ?? {}).length
      )
        remote.push({ ...cached, role: "removed" });
    }
    projectList = remote;
    localStorage.setItem(cacheKey(), JSON.stringify(projectList));
  } catch (error) {
    if (!projectList.length) fail(error);
  }
  el("projects").replaceChildren(
    ...projectList.map(
      (p) =>
        new Option(
          p.role === "removed" ? p.name + " · Local recovery" : p.name,
          p.id,
        ),
    ),
  );
  await selectProject();
}
el("signin").onsubmit = action(async () => {
  const result = await rpc(
    {
      action: "sign_in",
      ticket: el("ticket").value.trim(),
      device: "Castle browser",
    },
    "/v1/session",
  );
  account = result.account;
  localStorage.setItem(sessionKey, account);
  el("ticket").value = "";
  await load();
});
el("signout").onclick = action(async () => {
  await rpc({}, "/v1/signout");
  localStorage.removeItem(sessionKey);
  location.reload();
});
el("projects").onchange = action(selectProject);
el("search").oninput = render;
for (const name of ["tasks", "documents"])
  el(name).onclick = () => {
    tab = name;
    render();
  };
el("create").onclick = () => {
  const identity = id();
  const task = tab === "tasks";
  openEditor(
    identity,
    {
      path: (task ? "tasks/" : "notes/") + identity + ".md",
      content: {
        source: task
          ? "---\ntype: task\nschema_version: 1\nid: task_" +
            identity +
            "\ntitle: Untitled task\nstatus: todo\n---\n"
          : "# Untitled document\n",
      },
    },
    null,
  );
};
el("cancel").onclick = () => {
  editing = null;
  el("editor").hidden = true;
};
el("edit").onsubmit = action(async () => {
  await save(
    editing.identity,
    {
      path: el("path").value,
      content: { kind: "text", source: el("source").value },
    },
    editing.head,
  );
  editing = null;
  el("editor").hidden = true;
});
el("invite").onsubmit = action(async () => {
  el("invitation").textContent = await rpc({
    action: "invite",
    project,
    role: el("role").value,
  });
});
el("join").onsubmit = action(async () => {
  await rpc({ action: "accept", ticket: el("code").value.trim() });
  el("code").value = "";
  await load();
});
el("devices").onclick = action(async () => {
  const devices = await rpc({ action: "devices" });
  el("device-list").replaceChildren(
    ...devices.map((d) =>
      textButton("Revoke " + d.label + " · " + d.id.slice(-6), async () => {
        await rpc({ action: "revoke", device: d.id });
        el("devices").click();
      }),
    ),
  );
});
el("members").onclick = action(async () => {
  const members = await rpc({ action: "members", project });
  el("member-list").replaceChildren(
    ...members.map((member) => {
      const row = document.createElement("div");
      row.append(document.createTextNode(member.account + " · " + member.role));
      if (member.role !== "owner") {
        const role = member.role === "viewer" ? "editor" : "viewer";
        row.append(
          textButton("Make " + role, async () => {
            await rpc({
              action: "set_role",
              project,
              account: member.account,
              role,
            });
            el("members").click();
          }),
          textButton("Remove access", async () => {
            if (confirm("Remove project access for " + member.account + "?")) {
              await rpc({
                action: "remove_member",
                project,
                account: member.account,
              });
              el("members").click();
            }
          }),
        );
      }
      return row;
    }),
  );
});
el("history").onclick = action(async () => {
  const target = project;
  const items = [];
  let after = 0;
  for (;;) {
    const page = await rpc({ action: "pull", project: target, after });
    if (!page.length) break;
    items.push(...page);
    after = page.at(-1).cursor;
  }
  if (project !== target) return;
  el("changes").replaceChildren(
    ...items.reverse().map((rev) => {
      const row = document.createElement("li");
      row.textContent =
        (rev.change.entry?.path ?? "Deleted entry") +
        " · " +
        rev.author +
        " · " +
        new Date(rev.accepted_ns / 1e6).toLocaleString() +
        (rev.conflict ? " · conflict" : "");
      return row;
    }),
  );
});
el("recover").onclick = () => {
  const a = document.createElement("a");
  a.href = URL.createObjectURL(
    new Blob([JSON.stringify(state, null, 2)], { type: "application/json" }),
  );
  a.download = "castle-local-changes.json";
  a.click();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
};
el("sync").onclick = action(refresh);
async function resumeSync() {
  if (!document.hidden && navigator.onLine) {
    await refresh();
    void watchProject();
  }
}
addEventListener("online", resumeSync);
addEventListener("offline", stopWatch);
document.addEventListener("visibilitychange", () => {
  if (document.hidden) stopWatch();
  else void resumeSync();
});
setInterval(() => {
  if (!watchController || state?.pending.length) void resumeSync();
}, 5000);
if ("serviceWorker" in navigator)
  navigator.serviceWorker.register("/sw.js").catch(fail);
load().catch(fail);
