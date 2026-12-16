// Settings, Voice: what writes down what you say, what reads answers aloud, and the speech
// models that can do either.

import { useEffect, useState } from "preact/hooks";

import { api, type VoiceCatalogModel, type VoiceInfo, type VoiceSettings as Prefs, type VoiceUsing } from "../api";
import { bytes, downloadVoice, fail, packJobs, shortPath, showToast, voiceChanged } from "../store";
import { languageName, loadVoice, pickVoice, readAloud, reading, stopReading, systemVoices, voice } from "../voice";
import { Button, confirm, Spinner, Toggle } from "./common";
import { JobProgress } from "./Libraries";
import * as I from "./icons";

const SPEEDS = [0.75, 0.9, 1, 1.1, 1.25, 1.5];

/** Languages offered for "The language you speak": those the suggested models and Apple share. */
const LANGUAGES = ["en", "es", "fr", "de", "it", "pt", "nl", "sv", "da", "fi", "pl", "cs", "ru", "tr", "ar", "hi", "zh", "ja", "ko", "vi", "th", "id"];

const SAMPLE = "This is how answers sound when Almanac reads them aloud.";

export function VoiceSection() {
  const v = voice.value;
  useEffect(() => {
    void loadVoice(true);
  }, [voiceChanged.value]);
  if (!v) {
    return (
      <section class="settings-section">
        <h2>Voice</h2>
        <div class="card">
          <Spinner />
        </div>
      </section>
    );
  }
  const set = async (key: keyof Prefs, value: string | number | boolean) => {
    try {
      voice.value = await api.voiceSet(key, value);
    } catch (e) {
      fail(e);
    }
  };
  return (
    <section class="settings-section" id="voice">
      <h2>Voice</h2>
      <div class="card rows">
        <Listening v={v} set={set} />
        <Speaking v={v} set={set} />
        <div class="setting">
          <div>
            <strong>Read each answer aloud</strong>
            <p class="muted small">Reads every answer as soon as it's done. Any answer has a button to read it, either way.</p>
          </div>
          <Toggle checked={v.settings.read_aloud} onChange={(on) => set("read_aloud", on)} label="Each answer" />
        </div>
        <div class="setting">
          <div>
            <strong>The language you speak</strong>
            <p class="muted small">
              {v.settings.language
                ? `Speech is written down as ${languageName(v.settings.language)}.`
                : "This computer's language, unless a speech model can tell what's spoken."}
            </p>
          </div>
          <select class="select" value={v.settings.language} onChange={(e) => set("language", e.currentTarget.value)}>
            <option value="">This computer's</option>
            {[...new Set([...LANGUAGES, ...(v.settings.language ? [v.settings.language] : [])])].map((code) => (
              <option value={code}>{languageName(code)}</option>
            ))}
          </select>
        </div>
      </div>
      <SpeechModels v={v} />
    </section>
  );
}

type Set = (key: keyof Prefs, value: string | number | boolean) => void;

function using(u: VoiceUsing, apple: string, system: string, v?: VoiceInfo): string {
  switch (u.kind) {
    case "apple":
      return apple;
    case "model":
      // The name it has in the list of suggestions, when it came from there.
      return v?.catalog.find((c) => c.installed === u.name)?.name ?? u.name;
    case "system":
      return system;
    default:
      return "";
  }
}

function Listening({ v, set }: { v: VoiceInfo; set: Set }) {
  const [progress, setProgress] = useState<number | null>(null);
  const apple = v.apple;
  const models = v.models.filter((m) => m.task === "listen");
  const appleCan = apple?.available && apple.status !== "unsupported";
  const getApple = async () => {
    setProgress(0);
    try {
      voice.value = await api.voiceAppleInstall(setProgress);
      showToast("macOS has its speech model.");
    } catch (e) {
      fail(e);
    } finally {
      setProgress(null);
    }
  };
  const now = using(v.listen, "Apple's speech recognition writes down what you say, on this Mac.", "", v);
  return (
    <div class="setting">
      <div>
        <strong>Speaking your questions</strong>
        <p class="muted small">
          {v.listen.kind === "model"
            ? `${now} writes down what you say. Click the microphone beside the message box, talk, then click it again.`
            : v.listen.kind === "apple"
              ? `${now} Click the microphone beside the message box, talk, then click it again.`
              : "Nothing can write down what you say yet: download a speech model below" +
                (appleCan ? ", or let macOS get its own." : ".")}
        </p>
        {apple && !apple.available && apple.reason && v.settings.listen === "apple" && (
          <p class="muted small">Apple's speech recognition: {apple.reason}</p>
        )}
        {appleCan && apple.status !== "installed" && (
          <p class="small voice-apple">
            {progress !== null ? (
              <>
                <Spinner size={12} /> Getting macOS's speech model… {Math.round(progress * 100)}%
              </>
            ) : (
              <>
                macOS can write down what you say on this Mac once it has its speech model for{" "}
                {languageName(apple.locale)}, from Apple.{" "}
                <button type="button" class="link-btn" onClick={getApple}>
                  Get it
                </button>
              </>
            )}
          </p>
        )}
      </div>
      <select class="select" value={v.settings.listen} onChange={(e) => set("listen", e.currentTarget.value)} aria-label="What writes down what you say">
        <option value="">Automatic</option>
        {apple?.available && <option value="apple">Apple's, on this Mac</option>}
        {models.map((m) => (
          <option value={m.name}>{m.name}</option>
        ))}
        {v.settings.listen && v.settings.listen !== "apple" && !models.some((m) => m.name === v.settings.listen) && (
          <option value={v.settings.listen}>{v.settings.listen} (not found)</option>
        )}
      </select>
    </div>
  );
}

function Speaking({ v, set }: { v: VoiceInfo; set: Set }) {
  const models = v.models.filter((m) => m.task === "speak");
  const [voices, setVoices] = useState<{ value: string; label: string }[] | null>(null);
  const kind = v.speak.kind;
  useEffect(() => {
    setVoices(null);
    if (kind === "model") {
      api.voiceVoices().then((list) => setVoices(list.map((name) => ({ value: name, label: kokoroLabel(name) }))), fail);
    } else {
      systemVoices().then((list) => setVoices(list.map((x) => ({ value: x.name, label: `${x.name} (${languageName(x.lang)})` }))));
    }
  }, [kind, kind === "model" ? v.speak.name : ""]);
  const sampling = reading.value === "settings-sample";
  const sample = () =>
    sampling ? stopReading() : readAloud("settings-sample", SAMPLE).catch((e) => showToast(String(e.message ?? e), true));
  const [systemDefault, setSystemDefault] = useState("");
  useEffect(() => {
    if (kind !== "model") systemVoices().then((list) => setSystemDefault(pickVoice(list, "", v.settings.language)?.name ?? ""));
  }, [kind, v.settings.language]);
  const current = v.settings.voice || (kind === "model" ? voices?.[0]?.value ?? "" : systemDefault);
  return (
    <>
      <div class="setting">
        <div>
          <strong>Reading answers aloud</strong>
          <p class="muted small">
            {kind === "model"
              ? `${using(v.speak, "", "", v)} reads answers aloud, on this computer.`
              : "This computer's own voices read answers aloud. Only voices that run on the computer are used."}
          </p>
        </div>
        <select class="select" value={v.settings.speak} onChange={(e) => set("speak", e.currentTarget.value)} aria-label="What reads answers aloud">
          <option value="">Automatic</option>
          <option value="system">This computer's voices</option>
          {models.map((m) => (
            <option value={m.name}>{m.name}</option>
          ))}
        </select>
      </div>
      <div class="setting">
        <div>
          <strong>Voice</strong>
          <p class="muted small">
            {voices && !voices.length
              ? kind === "model"
                ? "This speech model has no voices to choose from."
                : "This computer has no voices to read with. Download one below."
              : "Which voice reads, and how fast."}
          </p>
        </div>
        <div class="row-gap">
          {voices === null ? (
            <Spinner size={12} />
          ) : (
            voices.length > 0 && (
              <select class="select" value={current} onChange={(e) => set("voice", e.currentTarget.value)} aria-label="Voice">
                {voices.map((x) => (
                  <option value={x.value}>{x.label}</option>
                ))}
              </select>
            )
          )}
          <select class="select" value={String(v.settings.speed)} onChange={(e) => set("speed", Number(e.currentTarget.value))} aria-label="Speed">
            {[...new Set([...SPEEDS, v.settings.speed])]
              .sort((a, b) => a - b)
              .map((s) => (
                <option value={String(s)}>{s === 1 ? "Normal speed" : `${s}×`}</option>
              ))}
          </select>
          <Button small onClick={sample} disabled={voices !== null && !voices.length}>
            {sampling ? <I.Stop size={12} /> : <I.Speaker size={14} />} {sampling ? "Stop" : "Try it"}
          </Button>
        </div>
      </div>
    </>
  );
}

/** Kokoro's voice names, such as af_heart, as words: "Heart, American English, female". */
export function kokoroLabel(name: string): string {
  const m = /^([ab])([fm])_(.+)$/.exec(name);
  if (!m) return name;
  const who = m[3].charAt(0).toUpperCase() + m[3].slice(1);
  return `${who}, ${m[1] === "a" ? "American" : "British"} English, ${m[2] === "f" ? "female" : "male"}`;
}

function SpeechModels({ v }: { v: VoiceInfo }) {
  const add = async () => {
    const files = await api.pickFiles("Choose a speech model and its projector (two .gguf files)", ["gguf"]);
    if (!files.length) return;
    try {
      voice.value = await api.voiceAdd(files);
      showToast("Added the speech model.");
    } catch (e) {
      fail(e);
    }
  };
  const remove = async (name: string) => {
    const entry = v.catalog.find((c) => c.installed === name);
    const ok = await confirm(
      `Remove ${name}?`,
      `It's deleted from this computer${entry ? `; you can download it again (${bytes(entry.size)})` : ""}.`,
      "Remove",
      true,
    );
    if (!ok) return;
    try {
      voice.value = await api.voiceRemove(name);
    } catch (e) {
      fail(e);
    }
  };
  const suggested = v.catalog.filter((c) => !c.installed);
  return (
    <div class="card voice-models">
      <h3>Speech models</h3>
      {v.models.length > 0 && (
        <ul class="model-list">
          {v.models.map((m) => (
            <li>
              <div class="model-name">
                <strong>{m.name}</strong>
                <span class="muted small">
                  {m.task === "listen" ? "Writes down what you say" : "Reads answers aloud"} · {bytes(m.bytes)}
                </span>
              </div>
              <Button small kind="ghost" onClick={() => remove(m.name)}>
                Remove
              </Button>
            </li>
          ))}
        </ul>
      )}
      {suggested.length > 0 && (
        <ul class="voice-catalog">
          {suggested.map((m) => (
            <VoiceDownload m={m} />
          ))}
        </ul>
      )}
      <div class="card-foot">
        <Button small onClick={add}>
          <I.Plus size={14} /> Add a speech model file…
        </Button>
        <span class="muted small">
          Voice folder: <span class="mono">{shortPath(v.folder)}</span>{" "}
          <button type="button" class="link-btn" onClick={() => api.reveal(v.folder).catch(fail)}>
            Show
          </button>
        </span>
      </div>
    </div>
  );
}

/** Voice on the welcome screen: Apple's speech recognition where a Mac has it, and the speech
 *  models to download. */
export function VoiceSetup() {
  const v = voice.value;
  useEffect(() => {
    void loadVoice(true);
  }, [voiceChanged.value]);
  if (!v) return <Spinner />;
  const apple = v.apple;
  const appleCan = !!apple?.available && apple.status !== "unsupported";
  return (
    <>
      <ul class="card catalog welcome-voice">
        {appleCan && <AppleSpeech v={v} />}
        {v.catalog.map((m) => (
          <VoiceDownload m={m} />
        ))}
      </ul>
      <p class="muted small">
        {appleCan
          ? "One way to write down what you say is enough: Apple's, or a speech model. "
          : "One speech model that writes down what you say is enough. "}
        Without Kokoro, answers are read aloud in this computer's own voices.
      </p>
    </>
  );
}

/** Apple's speech recognition, built into macOS 26 and later: macOS downloads its model once. */
function AppleSpeech({ v }: { v: VoiceInfo }) {
  const [progress, setProgress] = useState<number | null>(null);
  const apple = v.apple!;
  const get = async () => {
    setProgress(0);
    try {
      voice.value = await api.voiceAppleInstall(setProgress);
      showToast("macOS has its speech model.");
    } catch (e) {
      fail(e);
    } finally {
      setProgress(null);
    }
  };
  return (
    <li class="catalog-row">
      <div class="catalog-main">
        <div class="catalog-title">
          <strong>Apple's speech recognition</strong>
          <span class="model-input">Writes down what you say</span>
        </div>
        <div class="muted small">Built into macOS · {languageName(apple.locale)}</div>
        <p class="small">
          Part of macOS, as for dictation. macOS downloads its speech model for your language once, from Apple.
        </p>
        {progress !== null && (
          <p class="muted small">
            <Spinner size={12} /> Getting macOS's speech model… {Math.round(progress * 100)}%
          </p>
        )}
      </div>
      {apple.status === "installed" ? (
        <span class="muted small installed-mark">
          <I.Check size={14} /> Ready
        </span>
      ) : (
        progress === null && (
          <Button small onClick={get}>
            <I.Download size={14} /> Get it
          </Button>
        )
      )}
    </li>
  );
}

function VoiceDownload({ m }: { m: VoiceCatalogModel }) {
  const job = packJobs.value[`voice:${m.id}`];
  return (
    <li class="catalog-row">
      <div class="catalog-main">
        <div class="catalog-title">
          <strong>{m.name}</strong>
          <span class="model-input">{m.task === "listen" ? "Writes down what you say" : "Reads aloud"}</span>
        </div>
        <div class="muted small">
          {m.maker} · {bytes(m.size)} download · {m.languages} · {m.license}
        </div>
        <p class="small">{m.description}</p>
        {m.evals && <p class="muted small">{m.evals}</p>}
        <button type="button" class="link-btn small" onClick={() => api.openUrl(m.page).catch(fail)}>
          About this model
        </button>
        {job && <JobProgress job={job} onStop={() => api.voiceCancel(m.id).catch(fail)} />}
      </div>
      {m.installed ? (
        <span class="muted small installed-mark">
          <I.Check size={14} /> Downloaded
        </span>
      ) : (
        !job && (
          <Button small onClick={() => downloadVoice(m.id, m.name)}>
            <I.Download size={14} /> {m.partial ? "Resume" : "Download"}
          </Button>
        )
      )}
    </li>
  );
}
