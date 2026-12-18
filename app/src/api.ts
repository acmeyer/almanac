// The app's backend (app/src-tauri), typed. In a plain browser (`npm run dev` without Tauri)
// a stand-in backend with sample data is used instead, for working on the window's look.

import { Channel, invoke, isTauri } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type Mode = "ask" | "auto" | "read-only";
export type EngineState = "none" | "loading" | "ready" | "error";

export interface EngineStatus {
  state: EngineState;
  model: string | null;
  model_bytes: number;
  error: string | null;
  tools: boolean;
  /** The model can see photos: its vision projector is loaded. */
  vision: boolean;
  /** It has a vision projector that didn't load. */
  vision_failed: boolean;
  context: number;
  log_path: string | null;
}

export interface AppInfo {
  version: string;
  platform: string;
  root: string;
  error: string | null;
  sandbox: "seatbelt" | "landlock" | "none";
  engine: EngineStatus;
}

export interface Grant {
  path: string;
  write: boolean;
  network: boolean;
}

export interface ChatSummary {
  id: string;
  title: string;
  created: string;
  workdir: string | null;
}

export type AttachmentKind = "image" | "text" | "document";

/** A file or photo attached to a message, kept with its chat. */
export interface Attachment {
  name: string;
  kind: AttachmentKind;
  bytes: number;
}

/** An attachment added to a message that isn't sent yet. */
export interface Staged extends Attachment {
  id: string;
}

/** Files dragged over the window, and dropped. */
export type FileDrag = { type: "over" } | { type: "drop"; paths: string[] } | { type: "leave" };

export type Item =
  | { type: "user"; text: string; attachments?: Attachment[] }
  | { type: "reasoning"; text: string }
  | { type: "text"; text: string; sources?: SourceRef[] }
  | {
      type: "tool";
      id: string;
      name: string;
      summary: string;
      ok: boolean | null;
      result: string;
      change: number | null;
      /** The file it wrote. */
      file?: string | null;
    }
  /** The model sees a summary of the chat before this point instead of it. */
  | { type: "condensed"; summary: string };

export interface ChatView {
  id: string;
  title: string;
  workdir: string | null;
  grants: Grant[];
  mode: Mode;
  model: string;
  items: Item[];
  running: boolean;
  /** Tokens of the model's context the chat filled after its last turn (0: not known yet). */
  context_used: number;
}

export type Action =
  | { kind: "write_file"; path: string; content: string; new_file: boolean }
  | { kind: "edit_file"; path: string; old_text: string; new_text: string }
  | { kind: "run_command"; command: string; cwd: string; sandboxed: boolean; network: boolean; destructive: boolean };

export interface SourceRef {
  /** The passage, `<library>:<passage>`, for a library document; absent for a file it read. */
  id?: string;
  title: string;
  /** The passages to mark when it's shown: those the answer drew on (`matched`), or what was read. */
  marks?: string[];
  matched?: boolean;
  library: string;
  location: string;
  heading?: string;
}

export interface TurnStats {
  rounds: number;
  prompt_tokens: number;
  completion_tokens: number;
  tokens_per_second: number;
  cancelled: boolean;
  cut_off: boolean;
  sources: SourceRef[];
  /** The documents the answer's Sources line names. */
  cited: SourceRef[];
  context_used: number;
}

/** What the source window shows: a passage, and the passages to mark (`matched`: the ones the
 *  answer drew on; else what was read, or none for a chat saved before marks were kept). */
export interface SourceShow {
  id: string;
  marks: string[];
  matched: boolean;
}

/** A library document, to read at the passage an answer cited. */
export interface SourceDocument {
  id: string;
  library: string;
  pack: boolean;
  title: string;
  url: string | null;
  file: string | null;
  source: string | null;
  license: string | null;
  page: number | null;
  passages: { id: string; heading: string; text: string }[];
  more_before: boolean;
  more_after: boolean;
}

export type UiEvent =
  | { type: "reasoning"; text: string }
  | { type: "text"; text: string }
  | { type: "retry"; why: string }
  | { type: "tool_start"; id: string; name: string; summary: string }
  | { type: "tool_end"; id: string; name: string; ok: boolean; summary: string; change: number | null; file?: string | null }
  | { type: "approval"; id: number; action: Action }
  | { type: "notice"; text: string }
  | { type: "condensing" }
  /** Condensing is over: what it did, or null if it didn't (a notice says why). */
  | { type: "condensed"; done: Condensation | null }
  | { type: "done"; stats: TurnStats; title: string | null }
  | { type: "failed"; message: string };

export type Decision = "once" | "always" | "deny";

export interface Condensation {
  summary: string;
  /** The person's messages after the condensed part, kept as they are. */
  kept: number;
  context_used: number;
}

/** What fills a chat's context. */
export interface ContextReport {
  context: number;
  used: number;
  /** `used` is the engine's count after the last answer, not an estimate. */
  measured: boolean;
  parts: { part: ContextPartName; tokens: number }[];
  summary: string | null;
  /** Chats are condensed when they reach `condense_at` tokens. */
  condense: boolean;
  condense_at: number;
  can_condense: boolean;
}

export type ContextPartName = "instructions" | "summary" | "you" | "answers" | "results";

export interface ModelView {
  name: string;
  path: string;
  bytes: number;
  vision: boolean;
  linked: boolean;
  /** A catalog model that can't see photos yet: its catalog id, and the size of the part that lets it. */
  add_vision: [string, number] | null;
}

export type Theme = "system" | "light" | "dark";

export interface SettingsView {
  model: string;
  models_dir: string;
  mode: Mode;
  reasoning: string;
  context: number;
  condense: boolean;
  command_timeout: number;
  theme: Theme;
  check_for_updates: boolean;
  /** A system notification when a chat finishes or needs an OK while you're in another app. */
  notify: boolean;
  settings_path: string;
}

export type LibraryKind = "files" | "pack" | "workspace";

export interface WorkspaceFile {
  path: string;
  name: string;
  /** Seconds since 1970. */
  modified: number;
  bytes: number;
}

export interface LibraryView {
  slug: string;
  name: string;
  description: string;
  kind: LibraryKind;
  docs: number;
  folders: string[];
  files_dir: string | null;
  /** Almanac's own notes and artifacts, newest first (its own library only). */
  files: WorkspaceFile[];
}

export type SyncEvent = { type: "reading"; path: string; done: number } | { type: "failed"; path: string; error: string };

export interface SyncReport {
  added: number;
  updated: number;
  removed: number;
  unchanged: number;
  failed: [string, string][];
}

/** A pack in the catalog built into the app. */
export interface CatalogPack {
  slug: string;
  name: string;
  description: string;
  version: string;
  license: string;
  noncommercial: boolean;
  docs: number;
  /** Bytes to download, and the pack's size once installed. */
  download: number;
  size: number;
  sources: string[];
  /** The version installed, if any. */
  installed: string | null;
  /** Bytes kept from an unfinished download. */
  partial: number;
  downloading: boolean;
}

export type PackEvent = { type: "downloading" | "checking" | "unpacking"; done: number; total: number };

/** A recommended model Almanac can download (models/catalog.json). */
export interface CatalogModel {
  id: string;
  name: string;
  maker: string;
  description: string;
  license: string;
  /** Its page on Hugging Face. */
  page: string;
  /** The memory it needs, in GB. */
  memory: number;
  evals: string;
  /** Its download: the model and its vision projector. */
  size: number;
  /** Whether it sees photos (it has a vision projector). */
  photos: boolean;
  /** For a model already here that can't see photos: the size of the part that lets it. */
  vision_missing: number | null;
  /** Its name in the models folder, when it's there. */
  installed: string | null;
  /** Whether this computer has the memory it needs. */
  fits: boolean;
  /** Bytes kept from a stopped download. */
  partial: number;
  downloading: boolean;
}

export interface ModelCatalog {
  /** This computer's memory in GB, when known. */
  memory: number | null;
  /** The id of the model suggested for this computer. */
  suggested: string | null;
  models: CatalogModel[];
}

/** The `almanac` command the app comes with; null when this copy has none, or can't offer it. */
export interface CommandLine {
  /** Where a terminal finds it, when it does. */
  installed: string | null;
  /** What installing it does; null where the app can't install it. */
  install: string | null;
  /** A different `almanac`, which a terminal may find instead. */
  other: string | null;
}

export type VoiceTask = "listen" | "speak";

/** What writes down speech, or reads answers aloud. */
export type VoiceUsing =
  | { kind: "apple"; locale: string }
  | { kind: "model"; name: string }
  | { kind: "system" }
  | { kind: "none" };

/** Apple's speech recognition (macOS 26 and later). */
export interface AppleSpeech {
  available: boolean;
  /** The language it would use, such as en-US. */
  locale: string | null;
  /** installed; supported, when macOS can get the language's model; downloading; or unsupported. */
  status: "installed" | "supported" | "downloading" | "unsupported" | null;
  reason: string | null;
}

export interface VoiceSettings {
  /** "apple", a speech model's name, or "" to choose. */
  listen: string;
  /** "system", a speech model's name, or "" to choose. */
  speak: string;
  voice: string;
  speed: number;
  read_aloud: boolean;
  language: string;
}

export interface VoiceModel {
  name: string;
  task: VoiceTask;
  bytes: number;
  path: string;
}

export interface VoiceCatalogModel {
  id: string;
  name: string;
  maker: string;
  task: VoiceTask;
  description: string;
  languages: string;
  license: string;
  page: string;
  evals: string;
  size: number;
  installed: string | null;
  partial: number;
  downloading: boolean;
}

export interface VoiceInfo {
  listen: VoiceUsing;
  speak: VoiceUsing;
  /** null where Almanac has no Apple speech recognition (anywhere but a Mac). */
  apple: AppleSpeech | null;
  settings: VoiceSettings;
  /** The speech models in the voice folder. */
  models: VoiceModel[];
  /** The recommended ones, best first for each task. */
  catalog: VoiceCatalogModel[];
  folder: string;
}

export interface UpdateInfo {
  version: string;
  current: string;
  notes: string;
  date: string | null;
}

export type UpdateEvent = { type: "downloading"; done: number; total: number | null } | { type: "installing" };

/** Everything the window can ask of the backend. */
export interface Backend {
  appInfo(): Promise<AppInfo>;
  reload(): Promise<AppInfo>;
  onEngine(cb: (s: EngineStatus) => void): Promise<() => void>;
  engineRestart(): Promise<void>;

  modelsList(): Promise<ModelView[]>;
  modelAdd(path: string, link: boolean): Promise<ModelView>;
  modelUse(name: string): Promise<void>;

  settingsGet(): Promise<SettingsView>;
  settingsSet(key: string, value: string | number | boolean): Promise<SettingsView>;
  grantsList(): Promise<Grant[]>;
  grantSet(path: string, write: boolean, network: boolean): Promise<Grant[]>;
  grantRemove(path: string): Promise<Grant[]>;
  memoryGet(): Promise<string>;
  memorySet(text: string): Promise<void>;
  undoChange(id: number): Promise<string>;

  librariesList(): Promise<LibraryView[]>;
  libraryCreate(name: string, description: string, folders: string[]): Promise<string>;
  libraryAddFolder(slug: string, folder: string): Promise<void>;
  libraryImport(slug: string, files: string[]): Promise<number>;
  librarySync(slug: string, onProgress: (e: SyncEvent) => void): Promise<SyncReport>;
  libraryRemove(slug: string): Promise<void>;

  packsCatalog(): Promise<CatalogPack[]>;
  modelsCatalog(): Promise<ModelCatalog>;
  modelDownload(id: string, onProgress: (e: PackEvent) => void): Promise<string>;
  modelCancel(id: string): Promise<void>;
  packDownload(slug: string, onProgress: (e: PackEvent) => void): Promise<string>;
  packCancel(slug: string): Promise<void>;
  packInstallFile(path: string, onProgress: (e: PackEvent) => void): Promise<string>;

  updateCheck(): Promise<UpdateInfo | null>;
  updateInstall(onProgress: (e: UpdateEvent) => void): Promise<void>;
  appRestart(): Promise<void>;
  commandLine(): Promise<CommandLine | null>;
  commandLineInstall(): Promise<CommandLine | null>;

  /** How speech is written down and answers read aloud; `fresh` checks Apple's again. */
  voiceInfo(fresh?: boolean): Promise<VoiceInfo>;
  /** Loads the speech model that will write down a recording that's starting. */
  voicePrepare(): Promise<void>;
  /** The words in a recording (a WAV file). */
  voiceTranscribe(wav: Uint8Array): Promise<string>;
  /** Text read aloud by the speech model that speaks, as a WAV file. */
  voiceSpeak(text: string): Promise<ArrayBuffer>;
  /** That model's voices. */
  voiceVoices(): Promise<string[]>;
  voiceSet(key: keyof VoiceSettings, value: string | number | boolean): Promise<VoiceInfo>;
  /** Asks macOS to get its speech model for the language; progress is the fraction done. */
  voiceAppleInstall(onProgress: (fraction: number) => void): Promise<VoiceInfo>;
  voiceDownload(id: string, onProgress: (e: PackEvent) => void): Promise<string>;
  voiceCancel(id: string): Promise<void>;
  /** Adds a speech model of one's own: its model file and its projector. */
  voiceAdd(paths: string[]): Promise<VoiceInfo>;
  voiceRemove(name: string): Promise<VoiceInfo>;
  voiceStop(): Promise<void>;

  chatsList(): Promise<ChatSummary[]>;
  chatCreate(workdir: string | null, mode: Mode): Promise<ChatView>;
  chatValidateWorkdir(workdir: string | null, mode: Mode): Promise<void>;
  chatOpen(id: string): Promise<ChatView>;
  chatContext(id: string): Promise<ContextReport>;
  /** Condenses the chat now; returns it as it's shown now. */
  chatCondense(id: string): Promise<ChatView>;
  chatDelete(id: string): Promise<void>;
  chatRename(id: string, title: string): Promise<void>;
  /** The file name to suggest for saving a chat: its title, made safe for a file name, and ".md". */
  chatExportName(id: string): Promise<string>;
  /** Saves a chat at `path`: as Markdown, or as Almanac's own JSON when the name ends in ".json". */
  chatExport(id: string, path: string): Promise<void>;
  /** Saves every chat in a new folder inside `dir`; returns that folder. */
  chatsExportAll(dir: string): Promise<string>;
  chatSetMode(id: string, mode: Mode): Promise<void>;
  chatSetWorkdir(id: string, workdir: string | null): Promise<ChatView>;
  /** Sends a message, with the attachments staged for it (their ids). */
  sendMessage(id: string, text: string, attachments: string[], onEvent: (e: UiEvent) => void): Promise<void>;

  /** Stages a file's bytes to attach: a photo made into a JPEG, or a pasted file. */
  attachmentStage(name: string, bytes: Uint8Array): Promise<Staged>;
  /** Stages a file on disk to attach (not a photo: those are made into JPEGs first). */
  attachmentStageFile(path: string): Promise<Staged>;
  attachmentUnstage(id: string): Promise<void>;
  /** A photo on disk, to make a JPEG of. */
  attachmentReadPhoto(path: string): Promise<ArrayBuffer>;
  /** One of a chat's attachments, to show. */
  attachmentBytes(chat: string, name: string): Promise<ArrayBuffer>;
  /** Opens one of a chat's attachments in the app for its type. */
  attachmentOpen(chat: string, name: string): Promise<void>;
  /** Files dragged over the window and dropped on it. */
  onFileDrag(cb: (e: FileDrag) => void): Promise<() => void>;
  stopTurn(id: string): Promise<void>;
  answerApproval(id: number, decision: Decision, message: string | null): Promise<void>;

  sourceDocument(id: string): Promise<SourceDocument>;
  /** Shows a cited passage in the source window, opening it if needed. */
  sourceWindow(show: SourceShow): Promise<void>;
  /** Opens where a source came from: one's own file, or a pack document's web page. */
  sourceOpen(id: string): Promise<void>;
  /** In the source window: another passage to show. */
  onSource(cb: (show: SourceShow) => void): Promise<() => void>;
  setWindowTitle(title: string): Promise<void>;

  reveal(path: string): Promise<void>;
  /** Opens a file the assistant wrote, in its usual app. */
  fileOpen(path: string): Promise<void>;

  /** Tells the person, in another app, about a chat: a system notification on a Mac, and the
   *  dock or taskbar asks for attention everywhere. */
  notify(title: string, body: string, chat: string): Promise<void>;
  /** The number on the dock icon (0: none). */
  setBadge(count: number): Promise<void>;
  /** A notification was clicked: show this chat. */
  onOpenChat(cb: (chat: string) => void): Promise<() => void>;
  /** The main window gained or lost the keyboard focus. */
  onFocus(cb: (focused: boolean) => void): Promise<() => void>;
  openUrl(url: string): Promise<void>;
  pickFolder(title: string): Promise<string | null>;
  pickFiles(title: string, extensions?: string[]): Promise<string[]>;
  /** Asks where to save a file, suggesting `name`; the first filter is chosen at first. */
  pickSavePath(title: string, name: string, filters: { name: string; extensions: string[] }[]): Promise<string | null>;
}

function channel<T>(cb: (e: T) => void): Channel<T> {
  const ch = new Channel<T>();
  ch.onmessage = cb;
  return ch;
}

const tauri: Backend = {
  appInfo: () => invoke("app_info"),
  reload: () => invoke("reload"),
  onEngine: (cb) => listen<EngineStatus>("engine", (e) => cb(e.payload)),
  engineRestart: () => invoke("engine_restart"),

  modelsList: () => invoke("models_list"),
  modelAdd: (path, link) => invoke("model_add", { path, link }),
  modelUse: (name) => invoke("model_use", { name }),

  settingsGet: () => invoke("settings_get"),
  settingsSet: (key, value) => invoke("settings_set", { key, value }),
  grantsList: () => invoke("grants_list"),
  grantSet: (path, write, network) => invoke("grant_set", { path, write, network }),
  grantRemove: (path) => invoke("grant_remove", { path }),
  memoryGet: () => invoke("memory_get"),
  memorySet: (text) => invoke("memory_set", { text }),
  undoChange: (id) => invoke("undo_change", { id }),

  librariesList: () => invoke("libraries_list"),
  libraryCreate: (name, description, folders) => invoke("library_create", { name, description, folders }),
  libraryAddFolder: (slug, folder) => invoke("library_add_folder", { slug, folder }),
  libraryImport: (slug, files) => invoke("library_import", { slug, files }),
  librarySync: (slug, onProgress) => invoke("library_sync", { slug, onProgress: channel(onProgress) }),
  libraryRemove: (slug) => invoke("library_remove", { slug }),

  packsCatalog: () => invoke("packs_catalog"),
  modelsCatalog: () => invoke("models_catalog"),
  modelDownload: (id, onProgress) => invoke("model_download", { id, onProgress: channel(onProgress) }),
  modelCancel: (id) => invoke("model_cancel", { id }),
  packDownload: (slug, onProgress) => invoke("pack_download", { slug, onProgress: channel(onProgress) }),
  packCancel: (slug) => invoke("pack_cancel", { slug }),
  packInstallFile: (path, onProgress) => invoke("pack_install_file", { path, onProgress: channel(onProgress) }),

  updateCheck: () => invoke("update_check"),
  updateInstall: (onProgress) => invoke("update_install", { onProgress: channel(onProgress) }),
  appRestart: () => invoke("app_restart"),
  commandLine: () => invoke("command_line"),
  commandLineInstall: () => invoke("command_line_install"),

  voiceInfo: (fresh) => invoke("voice_info", { fresh: fresh ?? false }),
  voicePrepare: () => invoke("voice_prepare"),
  voiceTranscribe: (wav) => invoke("voice_transcribe", wav),
  voiceSpeak: (text) => invoke("voice_speak", { text }),
  voiceVoices: () => invoke("voice_voices"),
  voiceSet: (key, value) => invoke("voice_set", { key, value }),
  voiceAppleInstall: (onProgress) => invoke("voice_apple_install", { onProgress: channel(onProgress) }),
  voiceDownload: (id, onProgress) => invoke("voice_download", { id, onProgress: channel(onProgress) }),
  voiceCancel: (id) => invoke("voice_cancel", { id }),
  voiceAdd: (paths) => invoke("voice_add", { paths }),
  voiceRemove: (name) => invoke("voice_remove", { name }),
  voiceStop: () => invoke("voice_stop"),

  chatsList: () => invoke("chats_list"),
  chatCreate: (workdir, mode) => invoke("chat_create", { workdir, mode }),
  chatValidateWorkdir: (workdir, mode) => invoke("chat_validate_workdir", { workdir, mode }),
  chatOpen: (id) => invoke("chat_open", { id }),
  chatContext: (id) => invoke("chat_context", { id }),
  chatCondense: (id) => invoke("chat_condense", { id }),
  chatDelete: (id) => invoke("chat_delete", { id }),
  chatRename: (id, title) => invoke("chat_rename", { id, title }),
  chatExportName: (id) => invoke("chat_export_name", { id }),
  chatExport: (id, path) => invoke("chat_export", { id, path }),
  chatsExportAll: (dir) => invoke("chats_export_all", { dir }),
  chatSetMode: (id, mode) => invoke("chat_set_mode", { id, mode }),
  chatSetWorkdir: (id, workdir) => invoke("chat_set_workdir", { id, workdir }),
  sendMessage: (id, text, attachments, onEvent) =>
    invoke("send_message", { id, text, attachments, onEvent: channel(onEvent) }),
  attachmentStage: (name, bytes) =>
    invoke("attachment_stage", bytes, { headers: { "x-name": encodeURIComponent(name) } }),
  attachmentStageFile: (path) => invoke("attachment_stage_file", { path }),
  attachmentUnstage: (id) => invoke("attachment_unstage", { id }),
  attachmentReadPhoto: (path) => invoke("attachment_read_photo", { path }),
  attachmentBytes: (chat, name) => invoke("attachment_bytes", { chat, name }),
  attachmentOpen: (chat, name) => invoke("attachment_open", { chat, name }),
  onFileDrag: async (cb) => {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    return getCurrentWebview().onDragDropEvent((e) => {
      const p = e.payload;
      if (p.type === "drop") cb({ type: "drop", paths: p.paths });
      else if (p.type === "leave") cb({ type: "leave" });
      else cb({ type: "over" });
    });
  },
  stopTurn: (id) => invoke("stop_turn", { id }),
  answerApproval: (id, decision, message) => invoke("answer_approval", { id, decision, message }),

  sourceDocument: (id) => invoke("source_document", { id }),
  sourceWindow: (show) => invoke("source_window", { ...show }),
  sourceOpen: (id) => invoke("source_open", { id }),
  onSource: async (cb) => {
    const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
    return getCurrentWebviewWindow().listen<SourceShow>("source", (e) => cb(e.payload));
  },
  setWindowTitle: async (title) => {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().setTitle(title);
  },

  reveal: (path) => invoke("reveal", { path }),
  fileOpen: (path) => invoke("file_open", { path }),
  notify: (title, body, chat) => invoke("notify", { title, body, chat }),
  setBadge: (count) => invoke("notify_badge", { count }),
  onOpenChat: (cb) => listen<string>("open-chat", (e) => cb(e.payload)),
  onFocus: async (cb) => {
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    return getCurrentWindow().onFocusChanged((e) => cb(e.payload));
  },
  openUrl: async (url) => {
    const { openUrl } = await import("@tauri-apps/plugin-opener");
    await openUrl(url);
  },
  pickFolder: async (title) => {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const picked = await open({ directory: true, title });
    return typeof picked === "string" ? picked : null;
  },
  pickFiles: async (title, extensions) => {
    const { open } = await import("@tauri-apps/plugin-dialog");
    const filters = extensions ? [{ name: extensions.join(", "), extensions }] : undefined;
    const picked = await open({ multiple: true, title, filters });
    return Array.isArray(picked) ? picked : picked ? [picked] : [];
  },
  pickSavePath: async (title, name, filters) => {
    const { save } = await import("@tauri-apps/plugin-dialog");
    return save({ title, defaultPath: name, filters });
  },
};

export let api: Backend = tauri;

/** Picks the backend: the app's, or the sample one in a plain browser. */
export async function connect(): Promise<void> {
  if (!isTauri()) {
    const { mockBackend } = await import("./mock");
    api = mockBackend();
  }
}

/** The message in an error from a command. */
export function errorText(e: unknown): string {
  if (typeof e === "string") return e;
  if (e instanceof Error) return e.message;
  return String(e);
}
