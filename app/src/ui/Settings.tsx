// Settings: the model, how the assistant works, voice, folders it may use, and what it remembers.

import { useEffect, useState } from "preact/hooks";

import { api, type CommandLine, type Grant, type Mode, type ModelView, type SettingsView, type Theme } from "../api";
import {
  appUpdate,
  bytes,
  checkForUpdates,
  downloadModel,
  draft,
  engine,
  fail,
  info,
  installUpdate,
  modelsChanged,
  packJobs,
  shortPath,
  showToast,
} from "../store";
import { Button, IconButton, Modal, Segmented, Spinner, Toggle } from "./common";
import { AddModel } from "./Engine";
import { ModelCatalog, ModelInputs } from "./ModelCatalog";
import { JobProgress } from "./Libraries";
import { VoiceSection } from "./VoiceSettings";
import { notifyOn } from "../notify";
import * as I from "./icons";

const REASONING = [
  { value: "off", label: "Off" },
  { value: "short", label: "Short" },
  { value: "medium", label: "Medium" },
  { value: "long", label: "Long" },
  { value: "unlimited", label: "No limit" },
];

const CONTEXTS = [8192, 16384, 32768, 65536, 131072];

export function Settings() {
  const [settings, setSettings] = useState<SettingsView | null>(null);
  useEffect(() => {
    api.settingsGet().then(setSettings, fail);
  }, []);
  const set = async (key: string, value: string | number | boolean) => {
    try {
      setSettings(await api.settingsSet(key, value));
      if (key === "notify") notifyOn.value = value as boolean;
      if (key === "mode") draft.value = { ...draft.value, mode: value as Mode };
    } catch (e) {
      fail(e);
    }
  };
  return (
    <div class="page">
      <header class="page-head" data-tauri-drag-region>
        <div data-tauri-drag-region>
          <h1>Settings</h1>
        </div>
      </header>
      <div class="page-body">
        {!settings ? (
          <Spinner />
        ) : (
          <>
            <Models settings={settings} />
            <Assistant settings={settings} set={set} />
            <VoiceSection />
            <Folders />
            <Memory />
            <Chats />
            <Appearance settings={settings} set={set} />
            <Updates settings={settings} set={set} />
            <About settings={settings} />
          </>
        )}
      </div>
    </div>
  );
}

function Models({ settings }: { settings: SettingsView }) {
  const [models, setModels] = useState<ModelView[] | null>(null);
  const [adding, setAdding] = useState<string | null>(null);
  const [browsing, setBrowsing] = useState(false);
  const e = engine.value;
  const load = () => api.modelsList().then(setModels, fail);
  useEffect(() => {
    load();
  }, [e?.model, modelsChanged.value]);
  const choose = async () => {
    const files = await api.pickFiles("Choose a model file", ["gguf"]);
    if (files[0]) setAdding(files[0]);
  };
  const use = (name: string) => api.modelUse(name).catch(fail);
  return (
    <section class="settings-section">
      <h2>Model</h2>
      <div class="card">
        <div class="engine-line">
          {e?.state === "ready" && (
            <>
              <span class="dot ok" /> <span>
                <strong>{e.model}</strong> is running · {e.context.toLocaleString()} tokens of context
                {!e.tools && " · can't use tools"}
              </span>
            </>
          )}
          {e?.state === "loading" && (
            <>
              <Spinner size={12} /> <span>Loading {e.model}…</span>
            </>
          )}
          {e?.state === "error" && (
            <div class="engine-error">
              <div>
                <span class="dot bad" /> <strong>The model didn't start.</strong>
              </div>
              <pre class="code-block">{e.error}</pre>
              <div class="row-gap">
                <Button small onClick={() => api.engineRestart().catch(fail)}>
                  <I.Refresh size={14} /> Try again
                </Button>
                {e.log_path && (
                  <Button small kind="ghost" onClick={() => api.reveal(e.log_path!).catch(fail)}>
                    Show the engine's log
                  </Button>
                )}
              </div>
            </div>
          )}
          {e?.state === "none" && <span class="muted">No model yet.</span>}
          <span class="spacer" />
          {e?.state === "ready" && (
            <Button small kind="ghost" onClick={() => api.engineRestart().catch(fail)} title="Stop the model and load it again">
              <I.Refresh size={14} /> Restart
            </Button>
          )}
        </div>
        <ul class="model-list">
          {models?.map((m) => {
            const on = e?.model === m.name && e.state !== "error";
            return (
              <li class={on ? "on" : ""}>
                <div class="model-name">
                  <strong>{m.name}</strong>
                  <span class="muted small">
                    {bytes(m.bytes)}
                    {m.linked && " · linked"}
                  </span>
                  <ModelInputs photos={m.vision ? "yes" : m.add_vision ? "later" : "no"} />
                  {m.add_vision && <AddVision model={m.name} id={m.add_vision[0]} size={m.add_vision[1]} />}
                </div>
                {on ? (
                  <span class="muted small">{e?.state === "loading" ? "Loading…" : "In use"}</span>
                ) : (
                  <Button small onClick={() => use(m.name)}>
                    Use
                  </Button>
                )}
              </li>
            );
          })}
        </ul>
        <div class="card-foot">
          <Button small onClick={() => setBrowsing(true)}>
            <I.Download size={14} /> Download a model…
          </Button>
          <Button small onClick={choose}>
            <I.Plus size={14} /> Add a model file…
          </Button>
          <span class="muted small">
            Models folder: <span class="mono">{shortPath(settings.models_dir)}</span>{" "}
            <button type="button" class="link-btn" onClick={() => api.reveal(settings.models_dir).catch(fail)}>
              Show
            </button>
          </span>
        </div>
      </div>
      {adding && (
        <AddModel
          path={adding}
          onClose={() => {
            setAdding(null);
            load();
          }}
        />
      )}
      {browsing && (
        <Modal title="Download a model" wide onClose={() => setBrowsing(false)}>
          <p class="modal-body small">
            Models that did well in Almanac's evals. Each is one file from Hugging Face, checked before it's used.
          </p>
          <ModelCatalog />
        </Modal>
      )}
    </section>
  );
}

/** For a model downloaded before Almanac had its vision projector: getting it. */
function AddVision({ model, id, size }: { model: string; id: string; size: number }) {
  const job = packJobs.value[`model:${id}`];
  if (job) return <JobProgress job={job} onStop={() => api.modelCancel(id).catch(fail)} />;
  return (
    <span class="muted small vision-missing">
      <I.Photo size={14} /> Can't see photos yet.{" "}
      <button type="button" class="link-btn" onClick={() => downloadModel(id, model, true)}>
        Add image support ({bytes(size)})
      </button>
    </span>
  );
}

type Set = (k: string, v: string | number | boolean) => void;

const RELEASES = "https://github.com/acmeyer/almanac/releases/latest";

function Updates({ settings, set }: { settings: SettingsView; set: Set }) {
  const u = appUpdate.value;
  const i = info.value!;
  const pct = u.state === "downloading" && u.total ? Math.floor((u.done / u.total) * 100) : null;
  let line;
  let action = null;
  switch (u.state) {
    case "idle":
      line = "Almanac doesn't look for updates unless you ask it to.";
      action = <Button small onClick={() => checkForUpdates()}>Check for updates</Button>;
      break;
    case "checking":
      line = (
        <>
          <Spinner size={11} /> Checking…
        </>
      );
      break;
    case "latest":
      line = "You have the newest version.";
      action = (
        <Button small kind="ghost" onClick={() => checkForUpdates()}>
          Check again
        </Button>
      );
      break;
    case "available":
      line = `Almanac ${u.info.version} is available${u.info.date ? `, from ${u.info.date}` : ""}.`;
      action = (
        <Button small kind="primary" onClick={installUpdate}>
          Download and install
        </Button>
      );
      break;
    case "downloading":
      line = `Downloading Almanac ${u.info.version}…${pct !== null ? ` ${pct}%` : ""}`;
      break;
    case "installing":
      line = (
        <>
          <Spinner size={11} /> Installing Almanac {u.info.version}…
        </>
      );
      break;
    case "ready":
      line = `Almanac ${u.info.version} is installed. Restart to use it.`;
      action = (
        <Button small kind="primary" onClick={() => api.appRestart().catch(fail)}>
          Restart now
        </Button>
      );
      break;
    case "error":
      line = <span class="warn-text">{u.error}</span>;
      action = (
        <div class="row-gap">
          <Button small onClick={() => (u.info ? installUpdate() : checkForUpdates())}>
            Try again
          </Button>
          <Button small kind="ghost" onClick={() => api.openUrl(RELEASES).catch(fail)}>
            <I.Globe size={14} /> Download page
          </Button>
        </div>
      );
      break;
  }
  const notes = (u.state === "available" || u.state === "ready") && u.info.notes.trim();
  return (
    <section class="settings-section">
      <h2>Updates</h2>
      <div class="card rows">
        <div class="setting">
          <div class="grow">
            <strong>Almanac {i.version}</strong>
            <p class="muted small inline-status">{line}</p>
            {u.state === "downloading" && (
              <div class="bar" role="progressbar" aria-valuenow={pct ?? undefined} aria-valuemin={0} aria-valuemax={100}>
                <span style={{ width: `${pct ?? 0}%` }} />
              </div>
            )}
            {notes && (
              <details class="release-notes">
                <summary>What's new</summary>
                <p>{notes}</p>
              </details>
            )}
          </div>
          {action}
        </div>
        <div class="setting">
          <div>
            <strong>Check for updates automatically</strong>
            <p class="muted small">
              Asks GitHub for the number of the newest version, and nothing else: your chats, files and questions never
              leave this computer. Updates are installed only when you choose.
            </p>
          </div>
          <Toggle
            checked={settings.check_for_updates}
            onChange={(v) => set("check_for_updates", v)}
            label="When Almanac opens"
          />
        </div>
      </div>
    </section>
  );
}

function Appearance({ settings, set }: { settings: SettingsView; set: Set }) {
  return (
    <section class="settings-section">
      <h2>Appearance</h2>
      <div class="card rows">
        <div class="setting">
          <div>
            <strong>Theme</strong>
            <p class="muted small">
              {settings.theme === "system" ? "Follows this computer's light or dark setting." : "Stays this way whatever the computer is set to."}
            </p>
          </div>
          <Segmented<Theme>
            label="Theme"
            value={settings.theme}
            onChange={(v) => set("theme", v)}
            options={[
              { value: "system", label: "System" },
              { value: "light", label: "Light" },
              { value: "dark", label: "Dark" },
            ]}
          />
        </div>
        <div class="setting">
          <div>
            <strong>Notifications</strong>
            <p class="muted small">
              When a chat finishes or needs your OK while you're in another app, Almanac sends a notification. In Almanac, a note
              appears instead.
            </p>
          </div>
          <Toggle checked={settings.notify} onChange={(v) => set("notify", v)} label="Notify me" />
        </div>
      </div>
    </section>
  );
}

function Assistant({ settings, set }: { settings: SettingsView; set: Set }) {
  const [timeout, setTimeout_] = useState(String(settings.command_timeout));
  return (
    <section class="settings-section">
      <h2>How it works</h2>
      <div class="card rows">
        <div class="setting">
          <div>
            <strong>Permissions in new chats</strong>
            <p class="muted small">
              {settings.mode === "ask"
                ? "Asks before it changes files or runs commands."
                : settings.mode === "auto"
                  ? "Can change writable files without asking. Commands still ask if they look destructive or have no sandbox."
                  : "Reads your files and memory. Commands require a sandbox and can write only to their own home and temporary folders."}
            </p>
          </div>
          <Segmented<Mode>
            label="Permissions in new chats"
            value={settings.mode}
            onChange={(v) => set("mode", v)}
            options={[
              { value: "ask", label: "Ask first" },
              { value: "auto", label: "Auto" },
              { value: "read-only", label: "Read-only" },
            ]}
          />
        </div>
        <div class="setting">
          <div>
            <strong>Thinking</strong>
            <p class="muted small">How long the model may think before answering. Longer is slower but more careful. Reloads the model.</p>
          </div>
          <select class="select" value={settings.reasoning} onChange={(e) => set("reasoning", e.currentTarget.value)}>
            {REASONING.map((r) => (
              <option value={r.value}>{r.label}</option>
            ))}
          </select>
        </div>
        <div class="setting">
          <div>
            <strong>Context</strong>
            <p class="muted small">How much of a conversation the model keeps in mind. More uses more memory. Reloads the model.</p>
          </div>
          <select class="select" value={settings.context} onChange={(e) => set("context", Number(e.currentTarget.value))}>
            {[...new Set([...CONTEXTS, settings.context])]
              .sort((a, b) => a - b)
              .map((n) => (
                <option value={n}>{`${Math.round(n / 1024)}K tokens`}</option>
              ))}
          </select>
        </div>
        <div class="setting">
          <div>
            <strong>Condense long chats</strong>
            <p class="muted small">
              When a chat is 70% full, the model sums up its earlier part and sees that summary in its place, so the chat
              can go on. You still see all of it. When this is off, the oldest parts are left out instead.
            </p>
          </div>
          <Toggle checked={settings.condense} onChange={(v) => set("condense", v)} label="At 70% full" />
        </div>
        <div class="setting">
          <div>
            <strong>Time limit for commands</strong>
            <p class="muted small">A command still running after this is stopped.</p>
          </div>
          <label class="number-input">
            <input
              class="input"
              type="number"
              min={5}
              max={86400}
              value={timeout}
              onInput={(e) => setTimeout_(e.currentTarget.value)}
              onBlur={() => Number(timeout) !== settings.command_timeout && set("command_timeout", Number(timeout))}
            />
            <span class="muted small">seconds</span>
          </label>
        </div>
      </div>
    </section>
  );
}

function Folders() {
  const [grants, setGrants] = useState<Grant[] | null>(null);
  useEffect(() => {
    api.grantsList().then(setGrants, fail);
  }, []);
  const save = async (g: Grant) => {
    try {
      setGrants(await api.grantSet(g.path, g.write, g.network));
    } catch (e) {
      fail(e);
    }
  };
  const add = async () => {
    const dir = await api.pickFolder("Choose a folder the assistant may use in every chat");
    if (dir) save({ path: dir, write: false, network: false });
  };
  const remove = async (path: string) => {
    try {
      setGrants(await api.grantRemove(path));
    } catch (e) {
      fail(e);
    }
  };
  const root = info.value?.root ?? "";
  return (
    <section class="settings-section">
      <h2>Folders</h2>
      <p class="muted section-intro">
        The assistant can always use Almanac's own folder. It can read the folders listed here in every chat, and
        change files in them if you allow it. To work in a folder for one chat only, choose it under the message box.
      </p>
      <div class="card">
        <ul class="grant-list">
          <li>
            <div class="grant-path">
              <I.Folder size={14} />
              <span class="mono">{shortPath(root)}</span>
            </div>
            <span class="muted small">Almanac's folder: its notes, artifacts and memory</span>
          </li>
          {grants?.map((g) => (
            <li>
              <div class="grant-path">
                <I.Folder size={14} />
                <span class="mono">{shortPath(g.path)}</span>
              </div>
              <div class="grant-controls">
                <Toggle label="Can change files" checked={g.write} onChange={(write) => save({ ...g, write })} />
                <Toggle label="Internet for commands" checked={g.network} onChange={(network) => save({ ...g, network })} />
                <IconButton label="Stop using this folder" onClick={() => remove(g.path)}>
                  <I.X size={14} />
                </IconButton>
              </div>
            </li>
          ))}
        </ul>
        <div class="card-foot">
          <Button small onClick={add}>
            <I.Plus size={14} /> Add a folder…
          </Button>
        </div>
      </div>
    </section>
  );
}

function Memory() {
  const [saved, setSaved] = useState<string | null>(null);
  const [text, setText] = useState("");
  useEffect(() => {
    api.memoryGet().then((t) => {
      setSaved(t);
      setText(t);
    }, fail);
  }, []);
  const save = async () => {
    try {
      await api.memorySet(text);
      setSaved(text);
      showToast("Saved.");
    } catch (e) {
      fail(e);
    }
  };
  return (
    <section class="settings-section">
      <h2>Memory</h2>
      <p class="muted section-intro">
        What the assistant remembers about you, one note per line. It adds notes when you tell it something worth
        keeping; change or delete them here.
      </p>
      <div class="card">
        {saved === null ? (
          <Spinner />
        ) : (
          <>
            <textarea class="memory" value={text} onInput={(e) => setText(e.currentTarget.value)} spellcheck={false} aria-label="Memory" />
            <div class="card-foot">
              <Button small kind="primary" onClick={save} disabled={text === saved}>
                Save
              </Button>
              {text !== saved && (
                <Button small kind="ghost" onClick={() => setText(saved)}>
                  Discard changes
                </Button>
              )}
            </div>
          </>
        )}
      </div>
    </section>
  );
}

/** A copy of every chat, to keep, read elsewhere, or take to another app. */
function Chats() {
  const [busy, setBusy] = useState(false);
  const [folder, setFolder] = useState<string | null>(null);
  const exportAll = async () => {
    const dir = await api.pickFolder("Choose where to save your chats");
    if (!dir) return;
    setBusy(true);
    try {
      const made = await api.chatsExportAll(dir);
      setFolder(made);
      showToast(`Saved your chats in ${shortPath(made)}.`);
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <section class="settings-section">
      <h2>Chats</h2>
      <div class="card rows">
        <div class="setting">
          <div class="grow">
            <strong>Export all chats</strong>
            <p class="muted small">
              Saves a copy of every chat in a new folder: one Markdown file for each, which any text editor can open, and
              Almanac's own files in a folder called json. Your chats stay in Almanac too.
            </p>
            {folder && (
              <p class="muted small">
                Saved in <span class="mono">{shortPath(folder)}</span>{" "}
                <button type="button" class="link-btn" onClick={() => api.reveal(folder).catch(fail)}>
                  Show
                </button>
              </p>
            )}
          </div>
          <Button small onClick={exportAll} disabled={busy}>
            {busy ? <Spinner size={11} /> : <I.Export size={14} />} Export all chats…
          </Button>
        </div>
      </div>
    </section>
  );
}

/** The almanac command, which comes with the app: put on the PATH from here. */
function CommandLineSetting() {
  const [cli, setCli] = useState<CommandLine | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    api.commandLine().then(setCli, () => {});
  }, []);
  if (!cli) return null;
  const install = async () => {
    setBusy(true);
    try {
      const now = await api.commandLineInstall();
      setCli(now);
      if (now?.installed) showToast("The almanac command is installed. Open a new terminal window to use it.");
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  };
  return (
    <div class="setting">
      <div class="grow">
        <strong>The almanac command</strong>
        {cli.installed ? (
          <p class="muted small">
            Type <code>almanac</code> in a terminal. It's at <span class="mono">{shortPath(cli.installed)}</span>, and it
            updates with the app.
          </p>
        ) : (
          <p class="muted small">Use Almanac in a terminal too, with the same models, packs and chats. {cli.install}</p>
        )}
        {cli.other && (
          <p class="small warn-text">
            There's another <code>almanac</code> at <span class="mono">{shortPath(cli.other)}</span>, which a terminal may
            find first.
          </p>
        )}
      </div>
      {!cli.installed && cli.install && (
        <Button small onClick={install} disabled={busy}>
          {busy ? <Spinner size={11} /> : <I.Terminal size={14} />} Install
        </Button>
      )}
    </div>
  );
}

function About({ settings }: { settings: SettingsView }) {
  const i = info.value!;
  const sandbox =
    i.sandbox === "seatbelt"
      ? "Commands run in a sandbox (macOS Seatbelt): they can reach only the folders the assistant may use."
      : i.sandbox === "landlock"
        ? "Commands run in a sandbox (Linux Landlock): they can reach only the folders the assistant may use."
        : "No sandbox. Read-only chats block commands. In other modes each command asks first and runs with your permissions.";
  return (
    <section class="settings-section">
      <h2>About</h2>
      <div class="card rows">
        <div class="setting">
          <div>
            <strong>Almanac's folder</strong>
            <p class="muted small mono">{shortPath(i.root)}</p>
          </div>
          <div class="row-gap">
            <Button small onClick={() => api.reveal(i.root).catch(fail)}>
              Show
            </Button>
            <Button small kind="ghost" onClick={() => api.reveal(settings.settings_path).catch(fail)}>
              Show settings.toml
            </Button>
          </div>
        </div>
        <CommandLineSetting />
        <div class="setting">
          <div>
            <strong>Sandbox</strong>
            <p class="muted small">{sandbox}</p>
          </div>
        </div>
        <div class="setting">
          <div>
            <strong>Almanac {i.version}</strong>
            <p class="muted small">
              Open source (MIT). Runs models with llama.cpp. Your chats, files and questions never leave this computer.
              Answers can be wrong, and aren't medical, legal or other professional advice.
            </p>
          </div>
          <Button
            small
            kind="ghost"
            onClick={() => api.openUrl("https://github.com/acmeyer/almanac/blob/main/DISCLAIMER.md").catch(fail)}
          >
            Disclaimer
          </Button>
          <Button small kind="ghost" onClick={() => api.openUrl("https://github.com/acmeyer/almanac").catch(fail)}>
            <I.Globe size={14} /> Website
          </Button>
        </div>
      </div>
    </section>
  );
}
