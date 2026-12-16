// The recommended models Almanac can download, best first, with the one that suits this
// computer marked. Shown on the welcome screen and from Settings. Any other model file can
// still be added from disk.

import { useEffect, useState } from "preact/hooks";

import { api, type CatalogModel, type ModelCatalog as Catalog } from "../api";
import { bytes, downloadModel, engine, fail, modelsChanged, packJobs } from "../store";
import { JobProgress } from "./Libraries";
import { Button } from "./common";
import * as I from "./icons";

export function ModelCatalog() {
  const [catalog, setCatalog] = useState<Catalog | null>(null);
  useEffect(() => {
    api.modelsCatalog().then(setCatalog, fail);
  }, [modelsChanged.value]);
  if (!catalog) return null;
  const fit = catalog.models.filter((m) => m.fits);
  const big = catalog.models.filter((m) => !m.fits);
  return (
    <div class="model-catalog">
      {catalog.memory && (
        <p class="muted small">
          This computer has {catalog.memory} GB of memory.{" "}
          {fit.length === 0 && "None of these will run well on it; a smaller model file of your own may."}
        </p>
      )}
      <div class="card catalog">
        {fit.map((m) => (
          <ModelRow model={m} suggested={m.id === catalog.suggested} />
        ))}
      </div>
      {big.length > 0 && (
        <details class="model-catalog-more">
          <summary class="small">
            {big.length === 1 ? "1 model needs" : `${big.length} models need`} more memory than this computer has
          </summary>
          <div class="card catalog">
            {big.map((m) => (
              <ModelRow model={m} suggested={false} />
            ))}
          </div>
        </details>
      )}
    </div>
  );
}

function ModelRow({ model: m, suggested }: { model: CatalogModel; suggested: boolean }) {
  const job = packJobs.value[`model:${m.id}`];
  const resume = m.partial > 0 && !job && !m.installed;
  const e = engine.value;
  const inUse = !!m.installed && e?.model === m.installed && e.state !== "error";
  return (
    <div class="catalog-row">
      <div class="catalog-main">
        <div class="catalog-title">
          <strong>{m.name}</strong>
          {suggested && <span class="tag tag-good">Best fit for this computer</span>}
          <span class="muted small">
            {m.maker} · {bytes(m.size)} download · needs {m.memory} GB of memory · {m.license}
          </span>
        </div>
        <p class="small">{m.description}</p>
        <ModelInputs photos={!m.photos ? "no" : m.installed && m.vision_missing ? "later" : "yes"} />
        <p class="muted small">
          {m.evals}{" "}
          <button type="button" class="link-btn" onClick={() => api.openUrl(m.page).catch(fail)}>
            About this model
          </button>
        </p>
        {m.installed && m.vision_missing && !job && (
          <p class="muted small vision-missing">
            <I.Photo size={14} /> It can't see photos yet: downloaded before Almanac got its image support.{" "}
            <button type="button" class="link-btn" onClick={() => downloadModel(m.id, m.name, true)}>
              Add image support ({bytes(m.vision_missing)})
            </button>
          </p>
        )}
        {job && <JobProgress job={job} onStop={() => api.modelCancel(m.id).catch(fail)} />}
        {resume && (
          <p class="muted small">
            {bytes(m.partial)} of {bytes(m.size)} downloaded before; it picks up from there.
          </p>
        )}
      </div>
      {m.installed ? (
        inUse ? (
          <span class="muted small">In use</span>
        ) : (
          <Button small onClick={() => api.modelUse(m.installed!).catch(fail)}>
            Use
          </Button>
        )
      ) : (
        !job && (
          <Button small kind={suggested ? "primary" : "secondary"} onClick={() => downloadModel(m.id, m.name)}>
            <I.Download size={14} /> {resume ? "Resume" : "Download"}
          </Button>
        )
      )}
    </div>
  );
}

/** Whether a model sees photos, so it's clear before downloading: it does when it has a vision
 *  projector. "later": a model downloaded before it had its projector, where the line offering
 *  it says so instead. */
export function ModelInputs({ photos }: { photos: "yes" | "no" | "later" }) {
  if (photos === "later") return null;
  return (
    <span class="model-inputs">
      {photos === "yes" ? (
        <span class="model-input yes">
          <I.Photo size={13} /> Sees photos
        </span>
      ) : (
        <span
          class="model-input no"
          title="A model file of your own sees photos when its projector, an mmproj .gguf file, is in the same folder"
        >
          <I.Photo size={13} /> No photos
        </span>
      )}
    </span>
  );
}
