// The window's state, and the actions that change it.

import { batch, computed, effect, signal } from "@preact/signals";

import * as attach from "./attach";
import { notifyOn, startNotifications, tell } from "./notify";
import {
  api,
  errorText,
  type Action,
  type AppInfo,
  type Attachment,
  type ChatSummary,
  type ChatView,
  type Decision,
  type EngineStatus,
  type Grant,
  type Item,
  type Mode,
  type PackEvent,
  type SourceRef,
  type TurnStats,
  type UiEvent,
  type UpdateInfo,
} from "./api";
import { readAloud, voice } from "./voice";

export type Page = "chat" | "libraries" | "settings";

export interface Approval {
  id: number;
  action: Action;
  answer?: Decision;
  message?: string;
}

/** One thing shown in a chat. */
export type Entry =
  | { k: "user"; text: string; attachments?: Attachment[] }
  | { k: "reasoning"; text: string; live: boolean; started?: number; ms?: number }
  | { k: "text"; text: string; sources?: SourceRef[] }
  | {
      k: "tool";
      id: string;
      name: string;
      summary: string;
      ok: boolean | null;
      result: string;
      change: number | null;
      /** The file it wrote. */
      file?: string | null;
      undone?: boolean;
      approval?: Approval;
    }
  | { k: "notice"; text: string }
  /** The earlier part of the chat is being condensed. */
  | { k: "condensing" }
  /** The model sees a summary of the chat before this point instead of it. */
  | { k: "condensed"; summary: string }
  | { k: "stats"; stats: TurnStats }
  | { k: "error"; text: string };

export interface LiveChat {
  id: string;
  title: string;
  workdir: string | null;
  grants: Grant[];
  mode: Mode;
  model: string;
  entries: Entry[];
  running: boolean;
  /** Tokens of the model's context the chat fills (0: not known yet). */
  contextUsed: number;
}

/** A chat not started yet: nothing is saved until the first message. */
export interface Draft {
  workdir: string | null;
  mode: Mode;
}

export const info = signal<AppInfo | null>(null);
export const engine = signal<EngineStatus | null>(null);
export const page = signal<Page>("chat");
export const chatList = signal<ChatSummary[]>([]);
/** The chat shown, or null for a new one. */
export const currentId = signal<string | null>(null);
export const chats = signal<Record<string, LiveChat>>({});
export const draft = signal<Draft>({ workdir: null, mode: "ask" });
export const toast = signal<{ text: string; error?: boolean } | null>(null);

export const current = computed<LiveChat | null>(() => {
  const id = currentId.value;
  return id ? (chats.value[id] ?? null) : null;
});

export const ready = computed(() => engine.value?.state === "ready");

/** The welcome screen is up: from when there's no model until the person chooses to start,
 *  so they can download more than one model, and speech models, first. */
export const onboarding = signal(false);
effect(() => {
  if (engine.value?.state === "none") onboarding.value = true;
});

/** Chats with an answer the person hasn't seen yet: it finished, or failed, while they were
 *  elsewhere. Cleared when the chat is shown. */
export const unread = signal<Record<string, "answer" | "error">>({});

/** Whether the main window has the keyboard focus: the person is looking at Almanac. */
export const focused = signal(typeof document === "undefined" || document.hasFocus());

/** Whether the person is looking at this chat. */
export const shown = (id: string) => focused.value && page.value === "chat" && currentId.value === id;

function finished(id: string, title: string, how: "answer" | "error") {
  if (shown(id)) return;
  unread.value = { ...unread.value, [id]: how };
  tell(id, title, how);
}

// Showing a chat marks it read.
effect(() => {
  const id = currentId.value;
  if (focused.value && page.value === "chat" && id && unread.value[id]) {
    const { [id]: _, ...rest } = unread.value;
    unread.value = rest;
  }
});

/** What a chat is doing, for the sidebar: waiting for the person's OK, or working on what. */
export function activity(c: LiveChat | undefined): { waiting: boolean; text: string } | null {
  if (!c) return null;
  const pending = c.entries.some((e) => e.k === "tool" && e.approval && !e.approval.answer);
  if (pending) return { waiting: true, text: "Needs your OK" };
  if (!c.running) return null;
  const last = c.entries[c.entries.length - 1];
  switch (last?.k) {
    case "reasoning":
      return { waiting: false, text: last.live ? "Thinking…" : "Working…" };
    case "tool":
      return { waiting: false, text: last.ok === null ? last.summary : "Working…" };
    case "text":
      return { waiting: false, text: "Writing…" };
    case "condensing":
      return { waiting: false, text: "Condensing the chat…" };
    case "user":
      return { waiting: false, text: "Reading your message…" };
    default:
      return { waiting: false, text: "Working…" };
  }
}

let toastTimer: number | undefined;
export function showToast(text: string, error = false) {
  toast.value = { text, error };
  clearTimeout(toastTimer);
  toastTimer = window.setTimeout(() => (toast.value = null), error ? 7000 : 3500);
}

export function fail(e: unknown) {
  showToast(errorText(e), true);
}

function fromItems(items: Item[]): Entry[] {
  return items.map((it): Entry => {
    switch (it.type) {
      case "user":
        return { k: "user", text: it.text, attachments: it.attachments };
      case "reasoning":
        return { k: "reasoning", text: it.text, live: false };
      case "text":
        return { k: "text", text: it.text, sources: it.sources };
      case "tool":
        return { k: "tool", id: it.id, name: it.name, summary: it.summary, ok: it.ok, result: it.result, change: it.change, file: it.file ?? null };
      case "condensed":
        return { k: "condensed", summary: it.summary };
    }
  });
}

function fromView(v: ChatView): LiveChat {
  return {
    id: v.id,
    title: v.title,
    workdir: v.workdir,
    grants: v.grants,
    mode: v.mode,
    model: v.model,
    entries: fromItems(v.items),
    running: v.running,
    contextUsed: v.context_used,
  };
}

function put(chat: LiveChat) {
  chats.value = { ...chats.value, [chat.id]: chat };
}

/** Changes an open chat; `fn` gets a copy it may change. */
function update(id: string, fn: (c: LiveChat) => void) {
  const c = chats.value[id];
  if (!c) return;
  const copy = { ...c, entries: [...c.entries] };
  fn(copy);
  put(copy);
}

// Starting up

export async function init() {
  const i = await api.appInfo();
  batch(() => {
    info.value = i;
    engine.value = i.engine;
  });
  await api.onEngine((s) => (engine.value = s));
  await api.onFocus((on) => (focused.value = on)).catch(() => {});
  await api.onOpenChat((id) => void openChat(id)).catch(() => {});
  startNotifications();
  if (i.error) return;
  const settings = await api.settingsGet().catch(() => null);
  if (settings) draft.value = { ...draft.value, mode: settings.mode };
  if (settings) notifyOn.value = settings.notify;
  await refreshChats();
  // Only when the person turned it on: otherwise the app goes online only when asked to.
  if (settings?.check_for_updates) setTimeout(() => void checkForUpdates(true), 5000);
}

export async function reloadWorkspace() {
  try {
    const i = await api.reload();
    batch(() => {
      info.value = i;
      engine.value = i.engine;
    });
    if (!i.error) await refreshChats();
  } catch (e) {
    fail(e);
  }
}

export async function refreshChats() {
  try {
    chatList.value = await api.chatsList();
  } catch (e) {
    fail(e);
  }
}

// Chats

export function newChat() {
  batch(() => {
    page.value = "chat";
    currentId.value = null;
    draft.value = { workdir: null, mode: draft.value.mode };
  });
}

export async function openChat(id: string) {
  page.value = "chat";
  if (!chats.value[id]) {
    try {
      put(fromView(await api.chatOpen(id)));
    } catch (e) {
      fail(e);
      return;
    }
  }
  currentId.value = id;
}

export async function deleteChat(id: string) {
  try {
    await api.chatDelete(id);
    const rest = { ...chats.value };
    delete rest[id];
    batch(() => {
      chats.value = rest;
      chatList.value = chatList.value.filter((c) => c.id !== id);
      if (currentId.value === id) currentId.value = null;
      if (unread.value[id]) {
        const { [id]: _, ...others } = unread.value;
        unread.value = others;
      }
    });
  } catch (e) {
    fail(e);
  }
}

export async function renameChat(id: string, title: string) {
  title = title.trim();
  if (!title) return;
  try {
    await api.chatRename(id, title);
    batch(() => {
      update(id, (c) => (c.title = title));
      chatList.value = chatList.value.map((c) => (c.id === id ? { ...c, title } : c));
    });
  } catch (e) {
    fail(e);
  }
}

/** Saves a copy of a chat where the person chooses: Markdown to read anywhere, or Almanac's own
 *  JSON if they pick that or name the file .json. */
export async function exportChat(id: string) {
  try {
    const name = await api.chatExportName(id);
    const path = await api.pickSavePath("Export chat", name, [
      { name: "Markdown", extensions: ["md"] },
      { name: "Almanac chat (JSON)", extensions: ["json"] },
    ]);
    if (!path) return;
    await api.chatExport(id, path);
    showToast(`Saved ${shortPath(path)}.`);
  } catch (e) {
    fail(e);
  }
}

export async function setMode(mode: Mode) {
  const c = current.value;
  try {
    if (!c) {
      await api.chatValidateWorkdir(draft.value.workdir, mode);
      draft.value = { ...draft.value, mode };
      return;
    }
    await api.chatSetMode(c.id, mode);
    update(c.id, (x) => (x.mode = mode));
  } catch (e) {
    fail(e);
  }
}

export async function setWorkdir(workdir: string | null) {
  const c = current.value;
  try {
    if (!c) {
      await api.chatValidateWorkdir(workdir, draft.value.mode);
      draft.value = { ...draft.value, workdir };
      return;
    }
    const v = await api.chatSetWorkdir(c.id, workdir);
    update(c.id, (x) => {
      x.workdir = v.workdir;
      x.grants = v.grants;
    });
  } catch (e) {
    fail(e);
  }
}

/** Sends a message in the chat shown (starting it, if it's new), with the files attached to it. */
/** Splits a chat's entries into exchanges: what the person said, then what the assistant did. */
export function exchanges(entries: Entry[]): { user: Extract<Entry, { k: "user" }> | null; rest: Entry[] }[] {
  const out: { user: Extract<Entry, { k: "user" }> | null; rest: Entry[] }[] = [];
  for (const e of entries) {
    if (e.k === "user") out.push({ user: e, rest: [] });
    else {
      if (!out.length) out.push({ user: null, rest: [] });
      out[out.length - 1].rest.push(e);
    }
  }
  return out;
}

/** The answer in an exchange's steps: its text, without thoughts or tools. */
export function answerText(rest: Entry[]): string {
  return rest
    .flatMap((e) => (e.k === "text" ? [e.text] : []))
    .join("\n\n")
    .trim();
}

/** Names an exchange's answer, for reading it aloud. */
export const answerKey = (chatId: string, exchange: number) => `${chatId}:${exchange}`;

/** With "Read each answer aloud" on, reads the answer just finished. */
function readFinished(chatId: string) {
  if (!voice.value?.settings.read_aloud) return;
  const c = chats.value[chatId];
  const groups = c ? exchanges(c.entries) : [];
  const last = groups[groups.length - 1];
  if (!last || last.rest.some((e) => e.k === "error")) return;
  const text = answerText(last.rest);
  if (text) readAloud(answerKey(chatId, groups.length - 1), text).catch((e) => showToast(errorText(e), true));
}

export async function send(text: string) {
  text = text.trim();
  let id = currentId.value;
  const files = attach.take(id ?? "");
  if (files === null) return; // Still reading one.
  if (!text && !files.length) return;
  if (!id) {
    try {
      const d = draft.value;
      const v = await api.chatCreate(d.workdir, d.mode);
      const chat = fromView(v);
      const title = (text || files.map((f) => f.name).join(", ")).split(/\s+/).slice(0, 8).join(" ");
      attach.movePreviews("", v.id);
      batch(() => {
        put(chat);
        currentId.value = v.id;
        chatList.value = [{ id: v.id, title, created: "", workdir: v.workdir }, ...chatList.value];
      });
      id = v.id;
    } catch (e) {
      attach.restore("", files);
      fail(e);
      return;
    }
  }
  const chatId = id;
  const attachments = files.map((f): Attachment => ({ name: f.name, kind: f.kind ?? "text", bytes: f.bytes }));
  update(chatId, (c) => {
    c.entries.push({ k: "user", text, attachments });
    c.running = true;
  });
  const queue: UiEvent[] = [];
  let scheduled = false;
  const flush = () => {
    scheduled = false;
    const events = queue.splice(0);
    if (events.length) update(chatId, (c) => events.forEach((e) => apply(c, e)));
  };
  try {
    await api.sendMessage(chatId, text, files.map((f) => f.id!), (e) => {
      queue.push(e);
      // Streamed text comes in small pieces: show them once per frame.
      if (e.type === "done" || e.type === "failed" || e.type === "approval") flush();
      else if (!scheduled) {
        scheduled = true;
        requestAnimationFrame(flush);
      }
    });
    flush();
    readFinished(chatId);
  } catch (e) {
    flush();
    update(chatId, (c) => {
      c.entries.push({ k: "error", text: errorText(e) });
      c.running = false;
    });
    finished(chatId, chats.value[chatId]?.title ?? "", "error");
  }
}

function endReasoning(c: LiveChat) {
  const last = c.entries[c.entries.length - 1];
  if (last?.k === "reasoning" && last.live) {
    c.entries[c.entries.length - 1] = { ...last, live: false, ms: last.started ? Date.now() - last.started : undefined };
  }
}

function apply(c: LiveChat, e: UiEvent) {
  const n = c.entries.length;
  const last = c.entries[n - 1];
  switch (e.type) {
    case "reasoning":
      if (last?.k === "reasoning" && last.live) c.entries[n - 1] = { ...last, text: last.text + e.text };
      else c.entries.push({ k: "reasoning", text: e.text, live: true, started: Date.now() });
      break;
    case "text":
      endReasoning(c);
      {
        const l = c.entries[c.entries.length - 1];
        if (l?.k === "text") c.entries[c.entries.length - 1] = { ...l, text: l.text + e.text };
        else c.entries.push({ k: "text", text: e.text });
      }
      break;
    case "retry":
      endReasoning(c);
      while (c.entries[c.entries.length - 1]?.k === "text") c.entries.pop();
      c.entries.push({ k: "notice", text: e.why.charAt(0).toUpperCase() + e.why.slice(1) + "…" });
      break;
    case "tool_start":
      endReasoning(c);
      c.entries.push({ k: "tool", id: e.id, name: e.name, summary: e.summary, ok: null, result: "", change: null });
      break;
    case "tool_end": {
      const i = c.entries.findLastIndex((x) => x.k === "tool" && x.id === e.id);
      if (i >= 0) {
        const t = c.entries[i] as Extract<Entry, { k: "tool" }>;
        c.entries[i] = { ...t, ok: e.ok, result: e.summary, change: e.change, file: e.file ?? null };
      }
      break;
    }
    case "approval": {
      const i = c.entries.findLastIndex((x) => x.k === "tool" && x.ok === null);
      if (i >= 0) {
        const t = c.entries[i] as Extract<Entry, { k: "tool" }>;
        c.entries[i] = { ...t, approval: { id: e.id, action: e.action } };
      }
      if (!shown(c.id)) tell(c.id, c.title, "waiting");
      break;
    }
    case "notice":
      c.entries.push({ k: "notice", text: e.text });
      break;
    case "condensing":
      c.entries.push({ k: "condensing" });
      break;
    case "condensed": {
      c.entries = c.entries.filter((x) => x.k !== "condensing");
      const done = e.done;
      if (!done) break;
      // Only the latest summary counts: the divider moves to where it takes over, before the
      // messages kept as they are (and the one being answered).
      c.entries = c.entries.filter((x) => x.k !== "condensed");
      const users = c.entries.flatMap((x, i) => (x.k === "user" ? [i] : []));
      const at = users[users.length - 1 - done.kept] ?? c.entries.length;
      c.entries.splice(at, 0, { k: "condensed", summary: done.summary });
      c.contextUsed = done.context_used;
      break;
    }
    case "done":
      endReasoning(c);
      c.running = false;
      finished(c.id, c.title, "answer");
      if (e.stats.context_used > 0) c.contextUsed = e.stats.context_used;
      // The answer's Sources line can open what it names.
      if (e.stats.cited.length) {
        const i = c.entries.findLastIndex((x) => x.k === "text");
        if (i >= 0) c.entries[i] = { ...(c.entries[i] as Extract<Entry, { k: "text" }>), sources: e.stats.cited };
      }
      c.entries.push({ k: "stats", stats: e.stats });
      if (e.title) {
        const title = e.title;
        c.title = title;
        chatList.value = chatList.value.map((x) => (x.id === c.id ? { ...x, title } : x));
      }
      break;
    case "failed":
      endReasoning(c);
      c.running = false;
      finished(c.id, c.title, "error");
      c.entries.push({ k: "error", text: e.message });
      break;
  }
}

/** Condenses the chat now: the model sums up its earlier part. */
export async function condenseNow(chatId: string) {
  update(chatId, (c) => {
    c.running = true;
    c.entries.push({ k: "condensing" });
  });
  try {
    const v = await api.chatCondense(chatId);
    put(fromView(v));
  } catch (e) {
    update(chatId, (c) => {
      c.running = false;
      c.entries = c.entries.filter((x) => x.k !== "condensing");
    });
    fail(e);
  }
}

export async function stop() {
  const c = current.value;
  if (c?.running) await api.stopTurn(c.id).catch(fail);
}

export async function answer(chatId: string, approvalId: number, decision: Decision, message: string | null) {
  try {
    await api.answerApproval(approvalId, decision, message);
  } catch (e) {
    fail(e);
  }
  update(chatId, (c) => {
    const i = c.entries.findIndex((x) => x.k === "tool" && x.approval?.id === approvalId);
    if (i >= 0) {
      const t = c.entries[i] as Extract<Entry, { k: "tool" }>;
      c.entries[i] = { ...t, approval: { ...t.approval!, answer: decision, message: message ?? undefined } };
    }
  });
}

export async function undo(chatId: string, toolId: string, change: number) {
  try {
    const path = await api.undoChange(change);
    update(chatId, (c) => {
      const i = c.entries.findIndex((x) => x.k === "tool" && x.id === toolId);
      if (i >= 0) c.entries[i] = { ...(c.entries[i] as Extract<Entry, { k: "tool" }>), undone: true };
    });
    showToast(`Undone: ${shortPath(path)} is back as it was.`);
  } catch (e) {
    fail(e);
  }
}

// Formatting

// Updates

export type UpdateState =
  | { state: "idle" }
  | { state: "checking" }
  | { state: "latest" }
  | { state: "available"; info: UpdateInfo }
  | { state: "downloading"; info: UpdateInfo; done: number; total: number | null }
  | { state: "installing"; info: UpdateInfo }
  | { state: "ready"; info: UpdateInfo }
  | { state: "error"; error: string; info?: UpdateInfo };

export const appUpdate = signal<UpdateState>({ state: "idle" });

/** Asks whether there's a newer version. `quiet`, at startup, says nothing unless there is. */
export async function checkForUpdates(quiet = false) {
  const s = appUpdate.value.state;
  if (s === "checking" || s === "downloading" || s === "installing" || s === "ready") return;
  appUpdate.value = { state: "checking" };
  try {
    const info = await api.updateCheck();
    appUpdate.value = info ? { state: "available", info } : { state: "latest" };
  } catch (e) {
    appUpdate.value = quiet ? { state: "idle" } : { state: "error", error: errorText(e) };
  }
}

export async function installUpdate() {
  const u = appUpdate.value;
  if (u.state !== "available" && !(u.state === "error" && u.info)) return;
  const info = u.info!;
  appUpdate.value = { state: "downloading", info, done: 0, total: null };
  try {
    await api.updateInstall((e) => {
      appUpdate.value =
        e.type === "downloading" ? { state: "downloading", info, done: e.done, total: e.total } : { state: "installing", info };
    });
    appUpdate.value = { state: "ready", info };
  } catch (e) {
    appUpdate.value = { state: "error", error: errorText(e), info };
  }
}

// Packs being downloaded or installed, by slug (or file name, for one installed from a file).
// Kept here so they carry on, with their progress, while the person looks at other pages.

export interface PackJob {
  name: string;
  stage: PackEvent["type"] | "starting";
  done: number;
  total: number;
}

export const packJobs = signal<Record<string, PackJob>>({});
/** Bumped when a pack is installed, so pages listing packs read them again. */
export const packsChanged = signal(0);
/** Bumped when a model download ends, so lists of models are read again. */
export const modelsChanged = signal(0);

function setJob(key: string, job: PackJob | null) {
  const next = { ...packJobs.value };
  if (job) next[key] = job;
  else delete next[key];
  packJobs.value = next;
}

async function runJob(
  key: string,
  name: string,
  work: (on: (e: PackEvent) => void) => Promise<string>,
  done = (installed: string) => `Installed ${installed}. The assistant can search it from your next message.`,
  changed = packsChanged,
) {
  setJob(key, { name, stage: "starting", done: 0, total: 0 });
  try {
    const installed = await work((e) => setJob(key, { name, stage: e.type, done: e.done, total: e.total }));
    showToast(done(installed));
  } catch (e) {
    const text = errorText(e);
    if (text !== "Cancelled.") showToast(`${name}: ${text}`, true);
  }
  setJob(key, null);
  changed.value++;
}

/** Downloads a recommended model. The first model becomes the one in use. */
/** Downloads a model from the catalog, or just the part that lets it see photos (`vision`). */
export function downloadModel(id: string, name: string, vision = false) {
  const done = vision ? `${name} can see photos now.` : `Downloaded ${name}.`;
  return runJob(`model:${id}`, name, (on) => api.modelDownload(id, on), () => done, modelsChanged);
}

/** Bumped when a speech model download ends, so voice settings are read again. */
export const voiceChanged = signal(0);

export function downloadVoice(id: string, name: string) {
  return runJob(`voice:${id}`, name, (on) => api.voiceDownload(id, on), () => `Downloaded ${name}.`, voiceChanged);
}

export function downloadPack(slug: string, name: string) {
  return runJob(slug, name, (on) => api.packDownload(slug, on));
}

export function installPackFile(path: string) {
  return runJob(path, baseName(path), (on) => api.packInstallFile(path, on));
}

export function bytes(n: number): string {
  if (n >= 1e9) return `${(n / 1e9).toFixed(1)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  if (n >= 1e3) return `${Math.round(n / 1e3)} KB`;
  return `${n} bytes`;
}

/** A path with the home folder written as ~. */
export function shortPath(path: string): string {
  const home = info.value?.root.replace(/[/\\]Almanac$/, "");
  const m = path.match(/^(\/Users\/[^/]+|\/home\/[^/]+|[A-Z]:\\Users\\[^\\]+)(.*)$/);
  if (m) return "~" + m[2];
  if (home && path.startsWith(home)) return "~" + path.slice(home.length);
  return path;
}

export function baseName(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}
