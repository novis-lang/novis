// The servers on the rail, the form that adds a developer's own server, and the box that says why the
// chosen server cannot be reached.
//
// The rail lists *This machine* first, then the project's servers, then the developer's own. A
// project server shows the file and line of its `[[debug.server]]` entry, and the viewer cannot
// change it. A group is listed once, and its link opens the group's page (`captures.tsx`).
//
// The box reads `serverProblem` (`api.ts`). For a key the server does not list, it shows the line to
// add to the server's `[debug.remote] keys`. For a fingerprint that changed, it shows the line to
// change and where it is.
//
// What it spends: one server list, read when the tab opens and after a server is added.

import { createMemo, createResource, createRoot, createSignal, For, Show } from "solid-js";
import { saveSettings, type ServerEntry, type ServerList, serverProblem, servers, settings } from "../api.ts";
import { path, reloadView } from "../router.ts";
import { selectServer, server } from "../target.ts";
import { Dialog } from "../ui/dialog.tsx";

const [list, { refetch }] = createRoot(() => createResource<ServerList | undefined>(() => servers().catch(() => undefined)));

/** The servers this machine reaches, once the list loaded. */
export const serverList = list;

function message(err: unknown): string {
  return err instanceof Error ? err.message : String(err);
}

/** Where a server's entry is written, for its title. */
function written(entry: ServerEntry): string {
  if (entry.from === "own") return `${entry.address}. You added this server in the viewer.`;
  const at = entry.file ? ` in ${entry.file}${entry.line ? `:${entry.line}` : ""}` : "";
  return `${entry.address}. The project lists this server${at}.`;
}

/** The server part of the rail. */
export function ServerRail() {
  let add!: HTMLDialogElement;
  const entries = () => list.latest?.servers ?? [];
  const groups = createMemo(() => [...new Set(entries().flatMap((one) => (one.group ? [one.group] : [])))]);
  const project = () => entries().filter((one) => one.from === "project");
  const own = () => entries().filter((one) => one.from === "own");
  const item = (entry: ServerEntry) => (
    <button
      type="button"
      class="rail-item server-item"
      aria-pressed={server() === entry.name}
      title={written(entry)}
      onClick={() => selectServer(entry.name)}
    >
      <span class="server-dot" aria-hidden="true" />
      <span class="rail-label">{entry.name}</span>
    </button>
  );
  return (
    <div class="rail-servers" role="group" aria-label="Servers">
      <h2 class="rail-heading">Servers</h2>
      <button type="button" class="rail-item server-item" aria-pressed={server() === null} onClick={() => selectServer(null)}>
        <span class="server-dot local" aria-hidden="true" />
        <span class="rail-label">This machine</span>
      </button>
      <For each={project()}>{item}</For>
      <For each={groups()}>
        {(group) => (
          <a href={`/groups/${encodeURIComponent(group)}`} class="rail-item server-item" aria-current={path() === `/groups/${encodeURIComponent(group)}` ? "page" : undefined}>
            <span class="server-dot group" aria-hidden="true" />
            <span class="rail-label">Group {group}</span>
          </a>
        )}
      </For>
      <For each={own()}>{item}</For>
      <button type="button" class="rail-item server-add" onClick={() => add.showModal()}>
        <span class="rail-label">Add a server</span>
      </button>
      <AddServer ref={(el) => (add = el)} />
    </div>
  );
}

/** The dialog that adds a server to the developer's own list in the viewer's settings file. */
function AddServer(props: { ref: (el: HTMLDialogElement) => void }) {
  let dialog!: HTMLDialogElement;
  const [error, setError] = createSignal<string | null>(null);
  const [busy, setBusy] = createSignal(false);
  const submit = async (e: SubmitEvent) => {
    e.preventDefault();
    const form = new FormData(e.currentTarget as HTMLFormElement);
    const text = (key: string) => String(form.get(key) ?? "").trim();
    const entry = { name: text("name"), address: text("address"), group: text("group"), fingerprint: text("fingerprint") };
    setBusy(true);
    setError(null);
    try {
      const now = await settings();
      const next = {
        name: entry.name,
        address: entry.address,
        ...(entry.group ? { group: entry.group } : {}),
        ...(entry.fingerprint ? { fingerprint: entry.fingerprint } : {}),
      };
      await saveSettings({ ...now, servers: [...(now.servers ?? []), next] });
      await refetch();
      (e.currentTarget as HTMLFormElement | null)?.reset();
      dialog.close();
      selectServer(entry.name);
    } catch (err) {
      setError(message(err));
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog
      ref={(el) => {
        dialog = el;
        props.ref(el);
      }}
      class="add-server"
      title="Add a server"
      describedby="add-server-note"
    >
      <p id="add-server-note" class="note">
        Only you see this server. To share it with your team, add a <code>[[debug.server]]</code> entry to the project's <code>nvs.toml</code>.
      </p>
      <form class="add-server-form" onSubmit={submit}>
        <label>
          Name <input name="name" required maxlength="64" autocomplete="off" />
        </label>
        <label>
          Address <input name="address" required placeholder="debug.example.com:9443" autocomplete="off" />
        </label>
        <label>
          Group <input name="group" placeholder="Optional" autocomplete="off" />
        </label>
        <label>
          Fingerprint <input name="fingerprint" placeholder="sha256:... (run nvs debug fingerprint on the server)" autocomplete="off" />
        </label>
        <Show when={error()}>
          <p class="note bad" role="alert">
            {error()}
          </p>
        </Show>
        <div class="dialog-actions">
          <button type="submit" class="btn primary" disabled={busy()}>
            Add
          </button>
          <button type="button" class="btn" onClick={() => dialog.close()}>
            Cancel
          </button>
        </div>
      </form>
    </Dialog>
  );
}

/** The fingerprint a server presented, read from the error the local service gives. */
export function presented(text: string): string | null {
  return /presented the certificate fingerprint `(sha256:[^`]+)`/.exec(text)?.[1] ?? null;
}

/** The box above the view when the chosen server cannot be reached: the error and the line to copy. */
export function ServerProblemBox() {
  const now = () => {
    const problem = serverProblem();
    return problem && problem.server === server() ? problem : null;
  };
  const entry = () => list.latest?.servers.find((one) => one.name === now()?.server);
  return (
    <Show when={now()}>
      {(problem) => (
        <div class="server-problem" role="alert">
          <p>
            The server <strong>{problem().server}</strong> cannot be reached: {problem().message}
          </p>
          <Show when={/did not accept your key/.test(problem().message) && list.latest?.key}>
            {(key) => (
              <>
                <p>Add this line to the server's <code>[debug.remote] keys</code>, with your name:</p>
                <pre class="copy-line">{`{ name = "your-name", key = "${key()}" },`}</pre>
              </>
            )}
          </Show>
          <Show when={presented(problem().message)}>
            {(seen) => (
              <>
                <p>
                  If the server's certificate changed on purpose, change this line
                  <Show when={entry()?.file}>
                    {(file) => (
                      <>
                        {" "}
                        in <code>{`${file()}${entry()?.line ? `:${entry()?.line}` : ""}`}</code>
                      </>
                    )}
                  </Show>
                  :
                </p>
                <pre class="copy-line">{`fingerprint = "${seen()}"`}</pre>
              </>
            )}
          </Show>
          <Show when={/nvs debug key/.test(problem().message) && list.latest && !list.latest.key}>
            <p>
              Run <code>nvs debug key</code> on this machine. It prints the line to add to the server's <code>[debug.remote] keys</code>.
            </p>
          </Show>
          <button type="button" class="btn" onClick={() => selectServer(null)}>
            Show this machine
          </button>
          <button type="button" class="btn" onClick={() => reloadView()}>
            Try again
          </button>
        </div>
      )}
    </Show>
  );
}
