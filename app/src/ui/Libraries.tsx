// Libraries: collections of documents the assistant searches and cites.

import { useEffect, useState } from "preact/hooks";

import { api, type CatalogPack, type LibraryView, type SyncReport, type WorkspaceFile } from "../api";
import { bytes, downloadPack, fail, installPackFile, packJobs, packsChanged, shortPath, showToast, type PackJob } from "../store";
import { Button, confirm, Modal, Spinner } from "./common";
import { FileCard } from "./Files";
import * as I from "./icons";

const DOC_TYPES = ["pdf", "docx", "epub", "html", "htm", "md", "markdown", "txt"];

interface Progress {
  reading?: string;
  done: number;
  failed: number;
}

export function Libraries() {
  const [libs, setLibs] = useState<LibraryView[] | null>(null);
  const [catalog, setCatalog] = useState<CatalogPack[] | null>(null);
  const [creating, setCreating] = useState(false);
  const [syncing, setSyncing] = useState<Record<string, Progress>>({});
  const [reports, setReports] = useState<Record<string, SyncReport>>({});

  const load = () => Promise.all([api.librariesList().then(setLibs, fail), api.packsCatalog().then(setCatalog, fail)]);
  useEffect(() => {
    load();
  }, [packsChanged.value]);

  const sync = async (slug: string) => {
    setSyncing((s) => ({ ...s, [slug]: { done: 0, failed: 0 } }));
    try {
      const report = await api.librarySync(slug, (e) =>
        setSyncing((s) => {
          const p = s[slug] ?? { done: 0, failed: 0 };
          return {
            ...s,
            [slug]: e.type === "reading" ? { ...p, reading: e.path, done: e.done } : { ...p, failed: p.failed + 1 },
          };
        }),
      );
      setReports((r) => ({ ...r, [slug]: report }));
    } catch (e) {
      fail(e);
    }
    setSyncing((s) => {
      const rest = { ...s };
      delete rest[slug];
      return rest;
    });
    load();
  };

  const installFromFile = async () => {
    const picked = await api.pickFiles("Choose a pack file, or one part of a downloaded pack");
    if (picked[0]) installPackFile(picked[0]);
  };

  const mine = libs?.filter((l) => l.kind === "files") ?? [];
  const packs = libs?.filter((l) => l.kind === "pack") ?? [];
  const own = libs?.find((l) => l.kind === "workspace");

  return (
    <div class="page">
      <header class="page-head" data-tauri-drag-region>
        <div data-tauri-drag-region>
          <h1>Libraries</h1>
          <p class="muted">Collections of documents the assistant searches when it answers, and cites as sources.</p>
        </div>
        <Button kind="primary" onClick={() => setCreating(true)}>
          <I.Plus size={15} /> New library
        </Button>
      </header>
      <div class="page-body">
        {!libs && <Spinner />}
        {libs && (
          <>
            <h2 class="section-title">Your files</h2>
            {mine.length === 0 && (
              <div class="placeholder">
                <p>
                  Make a library from a folder of your documents (PDF, Word, EPUB, web pages, Markdown or text) and the
                  assistant can answer from them.
                </p>
                <Button onClick={() => setCreating(true)}>
                  <I.Plus size={15} /> New library
                </Button>
              </div>
            )}
            {mine.map((l) => (
              <LibraryCard lib={l} progress={syncing[l.slug]} report={reports[l.slug]} onSync={() => sync(l.slug)} onChanged={load} />
            ))}
            <div class="section-head">
              <h2 class="section-title">Packs</h2>
              <Button small kind="ghost" onClick={installFromFile} title="Install a pack you downloaded or were given">
                <I.File size={14} /> Install from a file…
              </Button>
            </div>
            {packs.map((l) => (
              <LibraryCard lib={l} entry={catalog?.find((c) => c.slug === l.slug)} onChanged={load} />
            ))}
            {Object.entries(packJobs.value)
              .filter(([key]) => !key.startsWith("model:") && !catalog?.some((c) => c.slug === key))
              .map(([key, job]) => (
                <div class="card library" key={key}>
                  <h3>{job.name}</h3>
                  <JobProgress job={job} />
                </div>
              ))}
            {catalog && catalog.some((c) => !c.installed) && (
              <>
                <h3 class="subsection-title">{packs.length ? "More packs" : "Get packs"}</h3>
                <p class="muted small section-note">
                  Ready-made libraries built from open sources. Each downloads once from Almanac's releases on GitHub;
                  after that the assistant searches it offline.
                </p>
                <div class="card catalog">
                  {catalog
                    .filter((c) => !c.installed)
                    .map((c) => (
                      <CatalogRow pack={c} />
                    ))}
                </div>
              </>
            )}
            {own && (
              <>
                <h2 class="section-title">Almanac's own notes</h2>
                <LibraryCard lib={own} onChanged={load} />
              </>
            )}
          </>
        )}
      </div>
      {creating && (
        <NewLibrary
          onClose={() => setCreating(false)}
          onCreated={(slug) => {
            setCreating(false);
            load().then(() => sync(slug));
          }}
        />
      )}
    </div>
  );
}

function LibraryCard({
  lib,
  entry,
  progress,
  report,
  onSync,
  onChanged,
}: {
  lib: LibraryView;
  /** For a pack, its entry in the catalog. */
  entry?: CatalogPack;
  progress?: Progress;
  report?: SyncReport;
  onSync?: () => void;
  onChanged: () => void;
}) {
  const files = lib.kind === "files";
  const busy = !!progress;
  const addFolder = async () => {
    const dir = await api.pickFolder(`Add a folder to ${lib.name}`);
    if (!dir) return;
    try {
      await api.libraryAddFolder(lib.slug, dir);
      onChanged();
      onSync?.();
    } catch (e) {
      fail(e);
    }
  };
  const addFiles = async () => {
    const picked = await api.pickFiles(`Add files to ${lib.name}`, DOC_TYPES);
    if (!picked.length) return;
    try {
      const n = await api.libraryImport(lib.slug, picked);
      showToast(`Added ${n} file${n === 1 ? "" : "s"} to ${lib.name}.`);
      onSync?.();
    } catch (e) {
      fail(e);
    }
  };
  const pack = lib.kind === "pack";
  const job = pack ? packJobs.value[lib.slug] : undefined;
  const newer = entry && entry.installed && entry.installed !== entry.version ? entry : null;
  const remove = async () => {
    const ok = await confirm(
      `Remove ${lib.name}?`,
      pack
        ? `The pack is deleted from this computer${entry ? `; you can download it again from the list below (${bytes(entry.download)})` : ""}.`
        : "Its index and any files you added to it directly are deleted. The folders it follows are left as they are.",
      "Remove",
      true,
    );
    if (!ok) return;
    try {
      await api.libraryRemove(lib.slug);
      onChanged();
    } catch (e) {
      fail(e);
    }
  };
  const kind = lib.kind === "pack" ? "Pack" : lib.kind === "workspace" ? "Notes and artifacts" : "Your files";
  return (
    <div class="card library" data-kind={lib.kind} data-pack={pack ? lib.slug : undefined}>
      <div class="library-head">
        <div>
          <h3>{lib.name}</h3>
          <div class="muted small">
            {kind} · {lib.docs.toLocaleString()} document{lib.docs === 1 ? "" : "s"}
          </div>
        </div>
        {newer && !job && (
          <Button small onClick={() => downloadPack(newer.slug, newer.name)} title={`Download the ${newer.version} edition`}>
            <I.Refresh size={14} /> Update ({bytes(newer.download)})
          </Button>
        )}
        {files && (
          <div class="row-gap">
            <Button small onClick={addFolder} disabled={busy}>
              <I.Folder size={14} /> Add folder…
            </Button>
            <Button small onClick={addFiles} disabled={busy}>
              <I.File size={14} /> Add files…
            </Button>
            <Button small onClick={onSync} disabled={busy} title="Read new and changed files">
              <I.Refresh size={14} /> Update
            </Button>
          </div>
        )}
      </div>
      {lib.description && lib.kind !== "workspace" && <p class="library-desc">{lib.description}</p>}
      {lib.kind === "workspace" && (
        <>
          <p class="library-desc">What the assistant writes in notes/ and artifacts/, so it can find it again.</p>
          <OwnFiles files={lib.files} />
        </>
      )}
      {files && (lib.folders.length > 0 || lib.files_dir) && (
        <ul class="folders">
          {lib.folders.map((f) => (
            <li>
              <I.Folder size={13} />
              <span class="mono">{shortPath(f)}</span>
              <button type="button" class="link-btn" onClick={() => api.reveal(f).catch(fail)}>
                Show
              </button>
            </li>
          ))}
        </ul>
      )}
      {progress && (
        <div class="progress-line">
          <Spinner size={12} />
          <span>
            {progress.reading ? `Reading ${shortPath(progress.reading)}` : "Looking for new and changed files…"}
            {progress.done > 0 && ` · ${progress.done} so far`}
          </span>
        </div>
      )}
      {report && !progress && <ReportLine report={report} />}
      {job && <JobProgress job={job} onStop={() => api.packCancel(lib.slug).catch(fail)} />}
      {(files || pack) && (
        <div class="library-foot">
          {pack && entry && <span class="muted small">Edition {entry.installed}{entry.noncommercial && " · parts for non-commercial use only"}</span>}
          <button type="button" class="link-btn danger" onClick={remove} disabled={busy || !!job}>
            {pack ? "Remove pack" : "Remove library"}
          </button>
        </div>
      )}
    </div>
  );
}

function CatalogRow({ pack }: { pack: CatalogPack }) {
  const job = packJobs.value[pack.slug];
  const resume = pack.partial > 0 && !job;
  return (
    <div class="catalog-row" data-pack={pack.slug}>
      <div class="catalog-main">
        <div class="catalog-title">
          <strong>{pack.name}</strong>
          <span class="muted small">
            {pack.docs.toLocaleString()} documents · {bytes(pack.download)} download · {bytes(pack.size)} installed
          </span>
        </div>
        <p class="small">{pack.description}</p>
        <p class="muted small" title={pack.sources.join(", ")}>
          {pack.sources.length > 5
            ? `${pack.sources.slice(0, 4).join(", ")} and ${pack.sources.length - 4} more`
            : pack.sources.join(", ")}
          {pack.noncommercial && <span class="tag">Parts non-commercial only</span>}
        </p>
        {job && <JobProgress job={job} onStop={() => api.packCancel(pack.slug).catch(fail)} />}
        {resume && (
          <p class="muted small">
            {bytes(pack.partial)} of {bytes(pack.download)} downloaded before; it picks up from there.
          </p>
        )}
      </div>
      {!job && (
        <Button small onClick={() => downloadPack(pack.slug, pack.name)}>
          <I.Download size={14} /> {resume ? "Resume" : "Download"}
        </Button>
      )}
    </div>
  );
}

export function JobProgress({ job, onStop }: { job: PackJob; onStop?: () => void }) {
  const pct = job.total ? Math.floor((job.done / job.total) * 100) : 0;
  const what =
    job.stage === "downloading"
      ? `Downloading… ${bytes(job.done)} of ${bytes(job.total)}`
      : job.stage === "checking"
        ? "Checking the download…"
        : job.stage === "unpacking"
          ? "Unpacking…"
          : "Starting…";
  return (
    <div class="job">
      <div class="job-line">
        <span class="small">{what}</span>
        <span class="spacer" />
        {job.stage === "downloading" && onStop && (
          <button type="button" class="link-btn" onClick={onStop}>
            Stop
          </button>
        )}
      </div>
      <div class="bar" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
        <span style={{ width: `${pct}%` }} />
      </div>
    </div>
  );
}

function ReportLine({ report }: { report: SyncReport }) {
  const parts: string[] = [];
  if (report.added) parts.push(`${report.added} added`);
  if (report.updated) parts.push(`${report.updated} updated`);
  if (report.removed) parts.push(`${report.removed} removed`);
  if (!parts.length) parts.push("Up to date");
  return (
    <div class="report">
      <span>
        <I.Check size={13} /> {parts.join(", ")}
      </span>
      {report.failed.length > 0 && (
        <details>
          <summary>
            {report.failed.length} file{report.failed.length === 1 ? "" : "s"} couldn't be read
          </summary>
          <ul>
            {report.failed.map(([path, err]) => (
              <li>
                <span class="mono">{shortPath(path)}</span>: {err}
              </li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

function NewLibrary({ onClose, onCreated }: { onClose: () => void; onCreated: (slug: string) => void }) {
  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [folders, setFolders] = useState<string[]>([]);
  const [busy, setBusy] = useState(false);
  const add = async () => {
    const dir = await api.pickFolder("Choose a folder of documents");
    if (dir && !folders.includes(dir)) {
      setFolders([...folders, dir]);
      if (!name) setName(dir.split(/[/\\]/).filter(Boolean).pop() ?? "");
    }
  };
  const create = async (e: Event) => {
    e.preventDefault();
    setBusy(true);
    try {
      onCreated(await api.libraryCreate(name, description, folders));
    } catch (err) {
      fail(err);
      setBusy(false);
    }
  };
  return (
    <Modal title="New library" onClose={onClose}>
      <form class="form" onSubmit={create}>
        <label>
          <span>Name</span>
          <input class="input" value={name} onInput={(e) => setName(e.currentTarget.value)} placeholder="Manuals" required />
        </label>
        <label>
          <span>What's in it</span>
          <input
            class="input"
            value={description}
            onInput={(e) => setDescription(e.currentTarget.value)}
            placeholder="Manuals for things around the house"
          />
          <small class="muted">The assistant reads this to decide when to search it.</small>
        </label>
        <div>
          <span class="label">Folders</span>
          <ul class="folders">
            {folders.map((f) => (
              <li>
                <I.Folder size={13} />
                <span class="mono">{shortPath(f)}</span>
                <button type="button" class="link-btn" onClick={() => setFolders(folders.filter((x) => x !== f))}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
          <Button small onClick={add}>
            <I.Plus size={14} /> Add a folder…
          </Button>
          <small class="muted block">
            Changes in these folders are picked up when you update the library. You can also add files one by one
            later.
          </small>
        </div>
        <div class="modal-actions">
          <Button kind="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button kind="primary" type="submit" disabled={busy || !name.trim()}>
            {busy ? <Spinner /> : "Create"}
          </Button>
        </div>
      </form>
    </Modal>
  );
}

/** When a file was last changed, briefly. */
function when(secs: number): string {
  const d = new Date(secs * 1000);
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const days = Math.floor((today.getTime() - d.getTime()) / 86_400_000) + 1;
  if (d >= today) return d.toLocaleTimeString(undefined, { hour: "numeric", minute: "2-digit" });
  if (days === 1) return "Yesterday";
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric", year: days > 300 ? "numeric" : undefined });
}

/** Almanac's own notes and artifacts, newest first. */
function OwnFiles({ files }: { files: WorkspaceFile[] }) {
  const [all, setAll] = useState(false);
  if (files.length === 0) {
    return <p class="muted small">Nothing here yet. Files the assistant saves for you will show up here.</p>;
  }
  const shown = all ? files : files.slice(0, 6);
  return (
    <>
      <div class="written-files own-files">
        {shown.map((f) => (
          <FileCard path={f.path} note={when(f.modified)} />
        ))}
      </div>
      {files.length > 6 && (
        <button type="button" class="link-btn" onClick={() => setAll(!all)}>
          {all ? "Show fewer" : `Show all ${files.length}`}
        </button>
      )}
    </>
  );
}
