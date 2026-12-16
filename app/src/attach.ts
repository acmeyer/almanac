// Files and photos attached to the message being written. Each is staged with the backend as
// it's added, so it's ready when the message is sent; photos are made into JPEGs of a sensible
// size first, since the engine can't read HEIC or WebP and a full-size photo would fill much of
// the model's context.

import { signal } from "@preact/signals";

import { api, errorText, type AttachmentKind } from "./api";

/** An attachment on the message being written. */
export interface Pending {
  key: string;
  name: string;
  kind: AttachmentKind | null;
  bytes: number;
  /** Its staged id, once it's ready. */
  id?: string;
  /** For a photo: a URL to show it by. */
  preview?: string;
  error?: string;
}

/** The most attachments one message can have (as in the backend). */
export const MAX_ATTACHMENTS = 10;
/** Photos are made at most this many pixels wide and high. */
const MAX_SIDE = 1568;

const PHOTO = /\.(jpe?g|png|gif|webp|heic|heif|bmp|tiff?|avif)$/i;

/** Attachments on each chat's message being written, by chat id ("" for a new chat). */
export const pending = signal<Record<string, Pending[]>>({});

let counter = 0;

function change(chat: string, fn: (list: Pending[]) => Pending[]) {
  pending.value = { ...pending.value, [chat]: fn(pending.value[chat] ?? []) };
}

function set(chat: string, key: string, patch: Partial<Pending>) {
  change(chat, (list) => list.map((p) => (p.key === key ? { ...p, ...patch } : p)));
}

function room(chat: string): number {
  return MAX_ATTACHMENTS - (pending.value[chat] ?? []).length;
}

/** Attaches files on disk: chosen, or dropped on the window. */
export function addPaths(chat: string, paths: string[], onFull: () => void) {
  if (paths.length > room(chat)) onFull();
  for (const path of paths.slice(0, Math.max(0, room(chat)))) {
    const name = path.split(/[\\/]/).pop() || path;
    const key = `a${++counter}`;
    change(chat, (list) => [...list, { key, name, kind: PHOTO.test(name) ? "image" : null, bytes: 0 }]);
    const staged = PHOTO.test(name)
      ? api.attachmentReadPhoto(path).then((buf) => stagePhoto(chat, key, name, new Blob([buf])))
      : api.attachmentStageFile(path).then((s) => set(chat, key, { id: s.id, name: s.name, kind: s.kind, bytes: s.bytes }));
    staged.catch((e) => set(chat, key, { error: errorText(e) }));
  }
}

/** Attaches files pasted in (or chosen without a path, in a browser). */
export function addFiles(chat: string, files: File[], onFull: () => void) {
  if (files.length > room(chat)) onFull();
  for (const file of files.slice(0, Math.max(0, room(chat)))) {
    const key = `a${++counter}`;
    const name = file.name || "Pasted image.png";
    const photo = file.type.startsWith("image/") || PHOTO.test(name);
    change(chat, (list) => [...list, { key, name, kind: photo ? "image" : null, bytes: file.size }]);
    const staged = photo
      ? stagePhoto(chat, key, name, file)
      : file
          .arrayBuffer()
          .then((buf) => api.attachmentStage(name, new Uint8Array(buf)))
          .then((s) => set(chat, key, { id: s.id, name: s.name, kind: s.kind, bytes: s.bytes }));
    staged.catch((e) => set(chat, key, { error: errorText(e) }));
  }
}

async function stagePhoto(chat: string, key: string, name: string, data: Blob) {
  const { blob, renamed } = await toJpeg(data, name);
  const preview = URL.createObjectURL(blob);
  set(chat, key, { preview, name: renamed, bytes: blob.size });
  const s = await api.attachmentStage(renamed, new Uint8Array(await blob.arrayBuffer()));
  set(chat, key, { id: s.id, name: s.name, kind: s.kind, bytes: s.bytes });
  // Shown from the same picture once it's sent, without reading it back.
  previews.set(previewKey(chat, s.name), preview);
}

/** Takes an attachment off the message. */
export function remove(chat: string, key: string) {
  const p = (pending.value[chat] ?? []).find((x) => x.key === key);
  change(chat, (list) => list.filter((x) => x.key !== key));
  if (p?.id) api.attachmentUnstage(p.id).catch(() => {});
}

/** The attachments ready to send with the message, taken off it; null while any is still
 *  being read. Ones that couldn't be read are left out. */
export function take(chat: string): Pending[] | null {
  const list = pending.value[chat] ?? [];
  if (list.some((p) => !p.id && !p.error)) return null;
  change(chat, () => []);
  return list.filter((p) => p.id);
}

/** Puts attachments back on the message (it couldn't be sent). */
export function restore(chat: string, list: Pending[]) {
  change(chat, (now) => [...list, ...now]);
}

/** A photo as a JPEG at most MAX_SIDE pixels wide and high, on white (for transparent PNGs).
 *  A PNG or JPEG that's already small enough is kept as it is. */
async function toJpeg(data: Blob, name: string): Promise<{ blob: Blob; renamed: string }> {
  const url = URL.createObjectURL(data);
  try {
    const img = new Image();
    img.src = url;
    try {
      await img.decode();
    } catch {
      throw new Error(`Couldn't open ${name} as a photo.`);
    }
    const scale = Math.min(1, MAX_SIDE / Math.max(img.naturalWidth, img.naturalHeight));
    const small = /\.(jpe?g|png)$/i.test(name) && scale === 1 && data.size <= 4e6;
    if (small) return { blob: data, renamed: name };
    const canvas = document.createElement("canvas");
    canvas.width = Math.max(1, Math.round(img.naturalWidth * scale));
    canvas.height = Math.max(1, Math.round(img.naturalHeight * scale));
    const ctx = canvas.getContext("2d")!;
    ctx.fillStyle = "#fff";
    ctx.fillRect(0, 0, canvas.width, canvas.height);
    ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
    const blob = await new Promise<Blob | null>((done) => canvas.toBlob(done, "image/jpeg", 0.86));
    if (!blob) throw new Error(`Couldn't open ${name} as a photo.`);
    return { blob, renamed: name.replace(/\.[^.]+$/, "") + ".jpg" };
  } finally {
    URL.revokeObjectURL(url);
  }
}

// Photos in chats, loaded once each.

const previews = new Map<string, string>();
const loading = new Map<string, Promise<string>>();

function previewKey(chat: string, name: string) {
  return `${chat}/${name}`;
}

/** A URL to show one of a chat's photos by. */
export function photoUrl(chat: string, name: string): Promise<string> {
  const k = previewKey(chat, name);
  const known = previews.get(k);
  if (known) return Promise.resolve(known);
  let p = loading.get(k);
  if (!p) {
    p = api.attachmentBytes(chat, name).then((buf) => {
      const url = URL.createObjectURL(new Blob([buf], { type: "image/jpeg" }));
      previews.set(k, url);
      return url;
    });
    p.finally(() => loading.delete(k)).catch(() => {});
    loading.set(k, p);
  }
  return p;
}

/** Notes that a new chat's photos are now its own (their previews move with them). */
export function movePreviews(from: string, to: string) {
  for (const [k, url] of [...previews]) {
    if (k.startsWith(`${from}/`)) previews.set(`${to}/${k.slice(from.length + 1)}`, url);
  }
}
