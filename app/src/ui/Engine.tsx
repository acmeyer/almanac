// The model's state: a pill in the chat's header, and the welcome screen when there's no model.

import { useEffect, useState } from "preact/hooks";

import { api } from "../api";
import { engine, fail, info, newChat, onboarding, page, reloadWorkspace, shortPath } from "../store";
import { Button, Modal, Spinner } from "./common";
import { ModelCatalog } from "./ModelCatalog";
import { VoiceSetup } from "./VoiceSettings";
import * as I from "./icons";

function useSeconds(active: boolean) {
  const [start] = useState(() => Date.now());
  const [, tick] = useState(0);
  useEffect(() => {
    if (!active) return;
    const t = setInterval(() => tick((n) => n + 1), 1000);
    return () => clearInterval(t);
  }, [active]);
  return Math.round((Date.now() - start) / 1000);
}

export function EnginePill() {
  const e = engine.value;
  const loading = e?.state === "loading";
  const secs = useSeconds(loading);
  if (!e) return null;
  const go = () => (page.value = "settings");
  switch (e.state) {
    case "ready":
      return (
        <button type="button" class="pill" onClick={go} title={`${e.model}: ${e.context.toLocaleString()} tokens of context`}>
          <span class="dot ok" /> {e.model}
        </button>
      );
    case "loading":
      return (
        <button type="button" class="pill" onClick={go}>
          <Spinner size={11} /> Loading {e.model}
          {secs > 2 ? ` · ${secs}s` : ""}
        </button>
      );
    case "error":
      return (
        <button type="button" class="pill pill-bad" onClick={go} title={e.error ?? ""}>
          <span class="dot bad" /> The model didn't start
        </button>
      );
    default:
      return (
        <button type="button" class="pill" onClick={go}>
          <span class="dot" /> No model
        </button>
      );
  }
}

/** Adding a model file: link it where it is, or copy it in. */
export function AddModel({ path, onClose }: { path: string; onClose: () => void }) {
  const [busy, setBusy] = useState<null | "link" | "copy">(null);
  const add = async (link: boolean) => {
    setBusy(link ? "link" : "copy");
    try {
      await api.modelAdd(path, link);
      onClose();
    } catch (e) {
      fail(e);
      setBusy(null);
    }
  };
  return (
    <Modal title="Add this model" onClose={() => !busy && onClose()}>
      <p class="modal-body mono small">{shortPath(path)}</p>
      <div class="choice-list">
        <button type="button" class="choice" disabled={!!busy} onClick={() => add(true)}>
          <strong>Use it where it is</strong>
          <span>Best for large models or ones on an external drive. Keep the file there.</span>
          {busy === "link" && <Spinner />}
        </button>
        <button type="button" class="choice" disabled={!!busy} onClick={() => add(false)}>
          <strong>Copy it into Almanac's folder</strong>
          <span>The copy stays with Almanac even if the original moves. Takes a while for big files.</span>
          {busy === "copy" && (
            <span class="row-gap">
              <Spinner /> Copying…
            </span>
          )}
        </button>
      </div>
    </Modal>
  );
}

export function Welcome() {
  const [adding, setAdding] = useState<string | null>(null);
  const choose = async () => {
    const files = await api.pickFiles("Choose a model file", ["gguf"]);
    if (files[0]) setAdding(files[0]);
  };
  const root = info.value?.root ?? "";
  const e = engine.value;
  const hasModel = !!e && e.state !== "none";
  const start = () => {
    onboarding.value = false;
    page.value = "chat";
    newChat();
  };
  return (
    <div class="scroller">
      <div class="welcome">
        <div class="empty-mark big">
          <I.Moon size={40} />
        </div>
        <h1>Welcome to Almanac</h1>
        <p>
          Almanac runs AI models on this computer, so nothing you ask leaves it. Choose what to download: each is one
          file, downloaded once, and after that Almanac works offline.
        </p>
        <section class="welcome-step">
          <h2>
            <span class="step-num">1</span> A model to ask
          </h2>
          <p class="muted small">
            It answers your questions, searches your libraries and does the work. One is enough to start; the best
            fit for this computer is marked.
          </p>
          <ModelCatalog />
          <p class="muted small">
            Or use a model file you already have: any GGUF model that llama.cpp runs.{" "}
            <button type="button" class="link-btn" onClick={choose}>
              Choose a model file…
            </button>
          </p>
        </section>
        <section class="welcome-step">
          <h2>
            <span class="step-num">2</span> Voice <span class="tag tag-quiet">Optional</span>
          </h2>
          <p class="muted small">
            Ask your questions out loud, and hear the answers read to you. This works offline too. You can add it later
            in Settings, Voice.
          </p>
          <VoiceSetup />
        </section>
        <div class="welcome-start">
          <Button kind="primary" disabled={!hasModel} onClick={start}>
            Start chatting
          </Button>
          <p class="muted small">
            {hasModel
              ? "Anything still downloading carries on while you chat."
              : "Download a model, or choose a model file, to start."}
          </p>
        </div>
        <p class="muted small">
          Models are kept in Almanac's folder, {shortPath(root)}. Answers come from the model and can be wrong: check
          anything important against its sources.
        </p>
      </div>
      {adding && <AddModel path={adding} onClose={() => setAdding(null)} />}
    </div>
  );
}

export function WorkspaceError() {
  const i = info.value!;
  return (
    <div class="scroller">
      <div class="welcome">
        <div class="empty-mark big bad">
          <I.Alert size={36} />
        </div>
        <h1>Almanac couldn't open its folder</h1>
        <pre class="code-block left">{i.error}</pre>
        <p class="muted">Fix the problem (often a mistake in settings.toml), then try again.</p>
        <div class="row-gap">
          <Button onClick={() => api.reveal(`${i.root}/settings.toml`).catch(fail)}>Show settings.toml</Button>
          <Button kind="primary" onClick={reloadWorkspace}>
            Try again
          </Button>
        </div>
      </div>
    </div>
  );
}

