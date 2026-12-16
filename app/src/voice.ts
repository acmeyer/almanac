// Voice in the window: recording what's said for the microphone button, and reading answers
// aloud, with the computer's own voices (the Web Speech API, only voices that run on the computer)
// or a speech model (through the backend). See app/src-tauri/src/voice.rs.

import { signal } from "@preact/signals";

import { api, errorText, type VoiceInfo } from "./api";
import { splitSources } from "./markdown";

export const voice = signal<VoiceInfo | null>(null);

/** Reads how voice is set up again; `fresh` checks Apple's speech recognition again too. */
export async function loadVoice(fresh = false): Promise<VoiceInfo | null> {
  try {
    voice.value = await api.voiceInfo(fresh);
  } catch {
    // Keeps what it had: voice is optional.
  }
  return voice.value;
}

/** A language's name, such as "American English" for en-US. */
export function languageName(code: string | null | undefined): string {
  if (!code) return "your language";
  try {
    return new Intl.DisplayNames([navigator.language || "en"], { type: "language" }).of(code) ?? code;
  } catch {
    return code;
  }
}

// Recording

/** The longest recording: the speech engine's context holds about ten minutes. */
const MAX_SECONDS = 5 * 60;
const RATE = 16000;

export const recording = signal<{ started: number; level: number } | null>(null);

let rec: {
  stream: MediaStream;
  ctx: AudioContext;
  node: ScriptProcessorNode;
  chunks: Float32Array[];
  timer: number;
} | null = null;

/** Starts recording from the microphone. `onLimit` is called if it reaches the longest allowed. */
export async function startRecording(onLimit: () => void): Promise<void> {
  if (rec) return;
  if (!navigator.mediaDevices?.getUserMedia) throw new Error("This window can't use the microphone.");
  const stream = await navigator.mediaDevices.getUserMedia({
    audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true, autoGainControl: true },
  });
  const ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  // A ScriptProcessor works in every webview Almanac runs in, without loading a worklet.
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  node.onaudioprocess = (e) => {
    const data = e.inputBuffer.getChannelData(0);
    chunks.push(new Float32Array(data));
    let peak = 0;
    for (let i = 0; i < data.length; i += 8) peak = Math.max(peak, Math.abs(data[i]));
    if (recording.value) recording.value = { ...recording.value, level: peak };
  };
  source.connect(node);
  node.connect(ctx.destination); // It runs only when connected; it outputs silence.
  rec = { stream, ctx, node, chunks, timer: window.setTimeout(onLimit, MAX_SECONDS * 1000) };
  recording.value = { started: Date.now(), level: 0 };
  // Loads the model that will write it down while the person is still speaking.
  api.voicePrepare().catch(() => {});
}

function finish(): { chunks: Float32Array[]; rate: number } | null {
  const r = rec;
  rec = null;
  recording.value = null;
  if (!r) return null;
  window.clearTimeout(r.timer);
  r.node.disconnect();
  r.stream.getTracks().forEach((t) => t.stop());
  const rate = r.ctx.sampleRate;
  void r.ctx.close();
  return { chunks: r.chunks, rate };
}

/** Stops recording; the recording as a 16 kHz mono WAV file, or null if it's too short. */
export function stopRecording(): Uint8Array | null {
  const got = finish();
  if (!got) return null;
  const samples = resample(got.chunks, got.rate, RATE);
  return samples.length < RATE / 4 ? null : wav(samples, RATE);
}

export function cancelRecording() {
  finish();
}

/** Joins the chunks and resamples them, averaging the samples that fall into each new one. */
export function resample(chunks: Float32Array[], from: number, to: number): Float32Array {
  const total = chunks.reduce((n, c) => n + c.length, 0);
  const all = new Float32Array(total);
  let at = 0;
  for (const c of chunks) {
    all.set(c, at);
    at += c.length;
  }
  if (from === to) return all;
  const ratio = from / to;
  const out = new Float32Array(Math.floor(total / ratio));
  for (let i = 0; i < out.length; i++) {
    const start = i * ratio;
    const end = Math.min(total, (i + 1) * ratio);
    let sum = 0;
    let n = 0;
    for (let j = Math.floor(start); j < end; j++) {
      sum += all[j];
      n++;
    }
    out[i] = n ? sum / n : 0;
  }
  return out;
}

/** 16-bit PCM WAV. */
export function wav(samples: Float32Array, rate: number): Uint8Array {
  const buf = new ArrayBuffer(44 + samples.length * 2);
  const v = new DataView(buf);
  const text = (at: number, s: string) => [...s].forEach((c, i) => v.setUint8(at + i, c.charCodeAt(0)));
  text(0, "RIFF");
  v.setUint32(4, 36 + samples.length * 2, true);
  text(8, "WAVE");
  text(12, "fmt ");
  v.setUint32(16, 16, true);
  v.setUint16(20, 1, true); // PCM
  v.setUint16(22, 1, true); // mono
  v.setUint32(24, rate, true);
  v.setUint32(28, rate * 2, true);
  v.setUint16(32, 2, true);
  v.setUint16(34, 16, true);
  text(36, "data");
  v.setUint32(40, samples.length * 2, true);
  for (let i = 0; i < samples.length; i++) {
    const s = Math.max(-1, Math.min(1, samples[i]));
    v.setInt16(44 + i * 2, s < 0 ? s * 0x8000 : s * 0x7fff, true);
  }
  return new Uint8Array(buf);
}

// Reading aloud

/** What's being read aloud: the key it was given. */
export const reading = signal<string | null>(null);

let readToken = 0;
let playing: { ctx: AudioContext; source: AudioBufferSourceNode | null; done: () => void } | null = null;

export function stopReading() {
  readToken++;
  reading.value = null;
  if (typeof speechSynthesis !== "undefined") speechSynthesis.cancel();
  if (playing) {
    try {
      playing.source?.stop();
    } catch {
      // Already stopped.
    }
    playing.done();
    void playing.ctx.close();
    playing = null;
  }
}

/** Reads an answer aloud (its Markdown), stopping anything being read. `key` names it, for
 *  `reading`. */
export async function readAloud(key: string, markdown: string): Promise<void> {
  stopReading();
  const chunks = speakable(markdown);
  if (!chunks.length) return;
  const token = ++readToken;
  reading.value = key;
  try {
    const v = voice.value ?? (await loadVoice());
    if (v?.speak.kind === "model") await readWithModel(chunks, token);
    else await readWithSystem(chunks, token, v);
  } catch (e) {
    if (token === readToken) throw new Error(errorText(e));
  } finally {
    if (token === readToken) {
      reading.value = null;
      playing = null;
    }
  }
}

async function readWithModel(chunks: string[], token: number) {
  const ctx = new AudioContext();
  playing = { ctx, source: null, done: () => {} };
  // Each part is made while the one before it plays.
  let next = api.voiceSpeak(chunks[0]);
  for (let i = 0; i < chunks.length; i++) {
    const audio = await next;
    if (token !== readToken) return;
    if (i + 1 < chunks.length) {
      next = api.voiceSpeak(chunks[i + 1]);
      next.catch(() => {}); // Handled when it's its turn, unless reading stops first.
    }
    const buffer = await ctx.decodeAudioData(audio);
    if (token !== readToken) return;
    await new Promise<void>((resolve) => {
      const source = ctx.createBufferSource();
      source.buffer = buffer;
      source.connect(ctx.destination);
      source.onended = () => resolve();
      playing = { ctx, source, done: resolve };
      source.start();
    });
    if (token !== readToken) return;
  }
  void ctx.close();
}

/** The computer's voices that run on it: none that send the text anywhere. */
export async function systemVoices(): Promise<SpeechSynthesisVoice[]> {
  if (typeof speechSynthesis === "undefined") return [];
  let voices = speechSynthesis.getVoices();
  if (!voices.length) {
    // Some webviews list them only after a moment.
    await new Promise<void>((resolve) => {
      const done = () => resolve();
      speechSynthesis.addEventListener("voiceschanged", done, { once: true });
      setTimeout(done, 1000);
    });
    voices = speechSynthesis.getVoices();
  }
  return voices.filter((v) => v.localService);
}

/** The system voice to read with: the one chosen, else the default for the language. */
export function pickVoice(voices: SpeechSynthesisVoice[], chosen: string, language: string): SpeechSynthesisVoice | null {
  const lang = (language || navigator.language || "en").toLowerCase();
  const base = lang.split("-")[0];
  return (
    voices.find((v) => v.name === chosen) ??
    voices.find((v) => v.default && v.lang.toLowerCase().startsWith(base)) ??
    voices.find((v) => v.lang.toLowerCase() === lang) ??
    voices.find((v) => v.lang.toLowerCase().startsWith(base)) ??
    null
  );
}

async function readWithSystem(chunks: string[], token: number, v: VoiceInfo | null) {
  const voices = await systemVoices();
  const chosen = pickVoice(voices, v?.settings.voice ?? "", v?.settings.language ?? "");
  if (!chosen) {
    throw new Error("This computer has no voices to read with. Download a voice in Settings, under Voice.");
  }
  for (const text of chunks) {
    if (token !== readToken) return;
    await new Promise<void>((resolve, reject) => {
      const u = new SpeechSynthesisUtterance(text);
      u.voice = chosen;
      u.lang = chosen.lang;
      u.rate = v?.settings.speed || 1;
      u.onend = () => resolve();
      u.onerror = (e) => (e.error === "interrupted" || e.error === "canceled" ? resolve() : reject(new Error(e.error)));
      speechSynthesis.speak(u);
    });
  }
}

/** An answer as text to read: no code, links as their words, tables row by row, no Sources line;
 *  in parts of a few sentences, the first short so reading starts quickly. */
export function speakable(markdown: string): string[] {
  let t = splitSources(markdown).body;
  t = t.replace(/```[\s\S]*?(```|$)/g, "\n\n");
  t = t.replace(/<[^>]+>/g, " ");
  const lines: string[] = [];
  for (let line of t.split("\n")) {
    line = line.trim();
    if (/^\|?\s*:?-{2,}/.test(line)) continue; // A table's rule.
    if (line.startsWith("|")) line = line.replace(/^\||\|$/g, "").split("|").map((c) => c.trim()).filter(Boolean).join(", ") + ".";
    line = line
      .replace(/^#{1,6}\s+/, "")
      .replace(/^>\s?/, "")
      .replace(/^[-*+]\s+/, "")
      .replace(/!\[([^\]]*)\]\([^)]*\)/g, "$1")
      .replace(/\[([^\]]+)\]\([^)]*\)/g, "$1")
      .replace(/`([^`]*)`/g, "$1")
      .replace(/(\*\*|\*|~~)(?=\S)([^*~]+?)\1/g, "$2")
      // Underscores only around words, so file_name keeps its own.
      .replace(/(^|\W)(__?)(?=\S)([^_]+?)\2(?=\W|$)/g, "$1$3");
    lines.push(line);
  }
  const paragraphs = lines
    .join("\n")
    .split(/\n{2,}/)
    .map((p) =>
      p
        .split("\n")
        .map((l) => l.trim())
        .filter(Boolean)
        // A line of a list without its own full stop ends there all the same.
        .map((l, i, all) => (i < all.length - 1 && !/[.!?:;,]$/.test(l) ? `${l}.` : l))
        .join(" ")
        .replace(/\s+/g, " ")
        .trim(),
    )
    .filter((p) => /[\p{L}\p{N}]/u.test(p));
  const parts: string[] = [];
  for (const p of paragraphs) {
    // A sentence ends at a full stop, ! or ? before a space, so 3.5 stays one number.
    const sentences = p.split(/(?<=[.!?]["')\]]?)\s+/).map((x) => `${x} `);
    let part = "";
    for (const s of sentences) {
      // The first part is one sentence; the rest up to about 300 characters.
      const limit = parts.length === 0 ? 1 : 300;
      if (part && (part.length + s.length > limit)) {
        parts.push(part.trim());
        part = "";
      }
      part += s;
    }
    if (part.trim()) parts.push(part.trim());
  }
  return parts;
}
