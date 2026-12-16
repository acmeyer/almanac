// Files the assistant wrote: a card to open each one, in a chat and on the Libraries page.

import { api } from "../api";
import { baseName, fail, info, shortPath } from "../store";
import { IconButton } from "./common";
import * as I from "./icons";

// The kinds the app opens in their usual app (it checks again): documents and pictures. Anything
// else, like a script, is only shown in its folder, because opening it could run it.
const OPENABLE = new Set(
  "md markdown txt text log csv tsv json yaml yml toml xml html htm pdf rtf docx xlsx pptx odt ods odp epub png jpg jpeg gif webp heic svg".split(
    " ",
  ),
);

export function openable(path: string): boolean {
  const m = path.match(/\.([^./\\]+)$/);
  return !!m && OPENABLE.has(m[1].toLowerCase());
}

/** What the computer's file manager is called. */
export function fileManager(): string {
  const p = info.value?.platform;
  return p === "macos" ? "Finder" : p === "windows" ? "File Explorer" : "the file manager";
}

function folderOf(path: string): string {
  return shortPath(path.replace(/[/\\][^/\\]*$/, ""));
}

/** A file the assistant wrote: open it, or show it in its folder. */
export function FileCard({ path, note }: { path: string; note?: string }) {
  const name = baseName(path);
  const opens = openable(path);
  const show = () => api.reveal(path).catch(fail);
  return (
    <div class="file-card">
      <button
        type="button"
        class="file-card-main"
        onClick={() => (opens ? api.fileOpen(path).catch(fail) : show())}
        title={opens ? `Open ${name}` : `Show ${name} in ${fileManager()}`}
      >
        <span class="file-card-icon">
          <I.File size={18} />
        </span>
        <span class="file-card-text">
          <span class="file-name">{name}</span>
          <span class="file-card-where">{note ? `${note} · ${folderOf(path)}` : folderOf(path)}</span>
        </span>
      </button>
      {opens && (
        <IconButton label={`Show in ${fileManager()}`} onClick={show}>
          <I.Folder size={15} />
        </IconButton>
      )}
    </div>
  );
}
