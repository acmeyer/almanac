# Almanac design

Almanac is a private AI assistant that runs entirely on your own computer. It uses open models running on a built-in engine, answers from offline libraries you install or build from your own files, keeps its own notes, and can work on files you give it access to: reading, writing, running commands. Nothing you ask leaves the machine, and once a model and libraries are installed, it needs no internet connection.

This document is the plan: what Almanac does, how it is built and in what order. It changes as the project does. [Phases](#phases) says what's done and what's next.

## Goals

- **Private and offline by default.** Nothing you ask or keep leaves the machine. The internet is needed only to download the app, models and packs, and to check for updates when you ask; Almanac never goes online on its own.
- **One download.** The engine ships inside the app. Nobody installs a separate model server.
- **Your files stay yours.** The source is public; nothing personal is ever part of it. Each person adds their own files to their own copy.
- **Contained.** The assistant can work only with the folders you give it, and its commands run in a sandbox that enforces that.
- **Small and fast.** Rust throughout, a native webview for the window, no bundled browser.
- **Desktop app and CLI** on macOS (Apple Silicon and Intel, as separate builds), Windows and Linux.

## What it does

### Chat with a local model

You pick a model (a GGUF file). Almanac starts the engine with it and chats through it. Any GGUF that llama.cpp supports works. Phase 3 adds model downloads, with a model recommended for how much memory the computer has.

### Libraries

A library is a searchable collection of documents. There are three kinds:

- **Packs**: ready-made collections installed from inside the app, such as survival, medical or developer docs (see [Packs](#packs)).
- **Your files**: a library you build by adding files in the app or pointing Almanac at a folder. A folder library notices new and changed files when you reindex it.
- **The workspace**: Almanac's own notes and artifacts, so it can find what it wrote before.

Supported formats: PDF, DOCX, EPUB, HTML, Markdown and plain text, plus source code and other text files.

Search is keyword search (SQLite FTS5, BM25 ranking), the approach [survival-llm](https://github.com/anonnerdfrenzy/survival-llm) showed works well for agentic lookup: the model chooses keywords, reads the best passages and tries again with other words when the first search misses. Search by meaning is planned for phase 4.

Answers that use a library end with a Sources line. Almanac checks it against what the model actually opened, and replaces names it never read, so it cannot cite sources it made up. When the model leaves the line out, Almanac adds one naming the pages and files the answer's wording traces back to, or, for an answer too short to trace that credits the library in its own words ("the binder says Dad is allergic"), the pages it opened that share words with it. Where the answer says a page it checked didn't help, Almanac keeps only the pages the answer's wording traces back to, or says "Sources: none (from my own knowledge)".

### The workspace

On first run Almanac creates a visible folder, `~/Almanac` by default:

```
~/Almanac/
  memory.md        what it remembers about you, one note per line; edit it freely
  notes/           notes it takes
  artifacts/       things it makes for you: documents, scripts, data
  chats/           saved conversations
  libraries/       your libraries: settings, indexes and uploaded files
  packs/           installed packs
  models/          downloaded models
  settings.toml    settings
  .almanac/        internal state: undo history, engine logs
```

Models and packs can live elsewhere, such as an external drive, by changing `settings.toml`.

### The agent

Almanac is an agent: in a chat it can use tools, see the results and keep going until the task is done.

| Tool | What it does |
|---|---|
| `search_library`, `read_passage` | Search libraries and read results |
| `read_file`, `list_files`, `grep` | Read and search files in folders it can see |
| `write_file`, `edit_file` | Create and change files in folders it can write to |
| `run_command` | Run a shell command (bash, or PowerShell on Windows) |
| `remember`, `forget` | Keep or drop a note in `memory.md` |

#### Access

The assistant can see:

- the workspace, with writes limited to notes, artifacts and memory by default
- folders you grant, each read-only or read-write;
- installed libraries, through the library tools.

Nothing else. File tools refuse paths outside these folders, after resolving symlinks and `..`.

#### Permission modes

| Mode | Reads | File writes | Commands |
|---|---|---|---|
| **Ask** (default) | allowed | asks first | asks first |
| **Auto** | allowed | allowed in writable folders | allowed, except ones that look destructive |
| **Read-only** | allowed | refused | requires a sandbox and approval, writes only in its private home and temporary folders |

A read-only chat can't change the assistant's memory either: it isn't offered remember and forget.

Undo covers the write and edit tools. Memory tools and commands have no undo. Commands flagged as destructive require individual approval, even in Auto. Changing the mode or working folder clears ongoing approvals.

#### Sandbox

Where available, the OS sandbox allows the following.

- reading system files (programs, libraries) and the folders the assistant can see, but not the rest of your home folder, other users' folders, external drives or shared temporary folders;
- writing only to writable folders, plus a private home folder and temporary folder for commands inside `.almanac/`;
- no network, unless you turn it on for a granted folder.

Commands start with a small, clean environment: nothing from Almanac's own environment (which may hold secrets) except what programs need, such as `PATH` and the locale.

| OS | Mechanism |
|---|---|
| macOS | Seatbelt: `sandbox-exec` with a generated profile. It allows reading the disk, takes back `/Users`, `/Volumes` and the temporary folders, then gives back the granted folders. |
| Linux | Landlock for files, applied by the `almanac __sandbox` helper before it runs the command. Landlock can only allow, so readable system folders are listed one by one, leaving out `/home`, `/root`, `/media`, `/mnt`, `/tmp` and users' runtime folders. A seccomp filter blocks internet sockets; local (Unix) sockets still work. `/proc` stays readable. |
| Windows | No sandbox. Read-only blocks commands and each other command requires approval. A Windows sandbox is planned for phase 4. |

File tools protect Almanac's state. Writable grants that overlap protected data or contain a read-only grant are refused. Linux needs Landlock ABI 3 to restrict truncation. Without it, the same rules apply as on Windows. An approved command without a sandbox has the user's file and network access.

Commands can request a shorter timeout. Almanac caps captured output at 4 MiB and tries to stop the process group on cancellation or timeout.

## Architecture

```
crates/
  almanac-core/    everything that isn't UI: workspace, settings, engine, libraries, packs, agent, sandbox
  almanac-cli/     the `almanac` command
  almanac-eval/    runs the evals and the pack search checks
app/               the desktop app (Tauri 2)
engine/            builds the bundled engine from a pinned llama.cpp, and fetches PDFium
packs/             pack catalog and recipes
evals/             eval questions, the household binder they're answered from, and results
```

The CLI and the desktop app are two front ends on the same core. The core reports progress as a stream of events (text, reasoning, tool calls, approvals needed, sources), which each front end shows its own way.

### Engine

The engine is llama.cpp's `llama-server`, built by `engine/build.sh` from the release pinned in `engine/LLAMA_CPP` as one self-contained file per platform: no shared libraries, with Metal shaders embedded on macOS. It ships inside the app as a sidecar next to the main binary.

Almanac starts it on a free localhost port with a random API key and uses the OpenAI-style chat API. Programs running under the same account may be able to read the key from the engine's environment.

The engine has one generation slot. Each request can use the full context up to the model’s limit. When two chats need the model at once, the second request waits in llama-server’s queue. Waiting for a tool or approval leaves the slot free for other chats.

Templates are applied with `--jinja`, which gives tool calls for the models that support them; the engine reports what the model's template supports (tools, reasoning levels), and Almanac adapts.

The engine runs in its own process group, so Ctrl-C (which stops an answer) doesn't stop it. Almanac stops it when it quits, when its terminal closes, and when it's told to stop. If Almanac dies some other way (force quit, crash), the engine is stopped right after: on Linux by the kernel, on macOS by a small watcher process (Almanac's own program, started as `__engine-watch`), and on Windows by a job object that ends the engine when Almanac's handle to it closes. As a last resort, each run notes the engine's process id, so the next run stops any engine left behind.

| Platform | Acceleration |
|---|---|
| macOS, Apple Silicon | Metal |
| macOS, Intel | CPU (AVX2), as llama.cpp's own Intel Mac release: Metal on Intel Macs' GPUs isn't reliable. A separate build, so the Apple Silicon app stays native |
| Windows, Linux | Vulkan, falling back to CPU |

Running the engine as its own process keeps a crash in model code from taking down the app, and makes upgrading llama.cpp a matter of changing one pin.

### Library index

Each library is one SQLite database:

- `docs`: one row per document (path, title, size, modified time, hash);
- `passages`: about 1,500 characters each, cut on paragraph boundaries and tagged with the nearest heading;
- `fts`: an FTS5 index over title, heading and passage text.

Passage ids look like `survival:18234`: the library, then the passage. Search tries all keywords first, then any of them, and returns the best passage per document. Each index ranks its passages by BM25 on its own word statistics, so scores from different libraries can't be compared as they are: a word common in one library (`president` in Wikipedia) scores low there and high where it's rare. So each library also reports the statistics behind its scores (its passages, their words, and how many passages hold each query word, counted by an FTS5 function that does the work of `bm25()` once per query), and every candidate is scored again with the statistics of all the libraries searched, as if they were one index. A title made only of the query's words, and at least half of them (counting stop words, so "Tornado" isn't what "what to do in a tornado" names), counts extra. Results matching every keyword come first.

### Packs

A pack is a prebuilt library in one file, `<slug>.almanac`: a library index (the schema above) with its manifest (name, version, license, sources) inside, so it works wherever it is, such as on an external drive. Passage text in a pack is compressed one passage at a time with zstd and a dictionary trained on the pack's own passages, which makes packs about 40% smaller while any passage still reads on its own. Published packs are listed in a catalog in this repo:

- **Catalog**: `packs/catalog.json` lists each pack's latest version, its size, licenses and sources, its download parts, and SHA-256 checksums for each part and for the pack.
- **Hosting**: a pack version is a GitHub release of this repo (tagged `pack-<slug>-<version>`), compressed with zstd and split into parts under GitHub's 2 GB limit, as survival-llm does. `almanac pack release` makes the parts and the catalog entry. The GGUF files come from `lmstudio-community` on Hugging Face. The catalog names the original model developers separately. `models/catalog.json`, built into Almanac, lists the few it offers to download (the best in the evals, for each amount of memory), each pinned to one commit and SHA-256.
- **Installing**: `almanac pack install` checks a published pack's parts against the catalog (each part's size and SHA-256, then the unpacked pack's SHA-256; the catalog is built into Almanac, or given with `--catalog`), puts them back together, and installs the pack. A pack the catalog doesn't list is checked by the compressed stream's own checksum.
- **Downloading**: the app's Libraries page lists the catalog with each pack's sizes and sources, and `almanac pack download` does the same in a terminal (`almanac pack catalog` lists them). A download first checks there's room for the parts and the unpacked pack together, then fetches the parts into `downloads/<slug>-<version>/` in Almanac's folder, resuming any part that was interrupted and checking each against the catalog's SHA-256 as it finishes. Then it puts them together, checks the pack's own SHA-256 while unpacking into the packs folder, and deletes the parts. A cancelled or failed download keeps what it has for next time. An installed pack whose catalog version is different offers an update. On a computer with no connection, Install from a file takes parts or a pack file downloaded elsewhere. The code is in `pack::release`, shared by the app and the CLI.
- **Sizes**: big packs come in sizes, such as a lite and a full encyclopedia.
- **Recipes**: each pack has a recipe in `packs/recipes/` and is built by `almanac pack build`, which downloads its sources (each pinned by SHA-256), reads them, keeps the article text and writes the pack. A source is a Kiwix ZIM archive (Kiwix publishes Wikipedia, Stack Exchange sites, iFixit and copies of many other sites as ZIM files), any downloaded document (PDF, EPUB, Word, HTML or text: field manuals, textbooks), or a local folder. Recipes say what to keep (path patterns, page types), what to drop from pages (CSS selectors), whether to split PDFs into a document per chapter (by their outlines, so a textbook answers from several chapters, not one passage for the whole book), and each source's license. Only copyrighted material and pages that aren't articles are left out. See `packs/README.md`.
- **Releases**: packs are released on their own schedule, separately from the app.
- **Licenses**: each pack shows its license, and any non-commercial license is labeled. A source that may be used but not passed on is never in a published pack; its recipe is published instead, for people to build it themselves.
- **Your own copies**: packs and models don't have to come from the catalog. Almanac installs a pack file downloaded from anywhere (`almanac pack install`, which also puts published parts back together), uses a pack where it sits on a drive without copying it (`--link`), and turns a Kiwix ZIM file you already have (Wikipedia, say) into a pack (`almanac pack from-zim`). Models already work this way: pick a `.gguf` anywhere and it's used in place or copied in.
- **Search checks**: `almanac-eval --packs DIR` searches the packs with about 105 questions, checking that a document that answers each comes up among the results the assistant sees (`--full` checks the full sizes, with questions only they can answer).

Packs:

| Pack | Contents |
|---|---|
| Survival | emergency preparedness, first aid, water, shelter, field manuals |
| Medical | reference medicine, drugs, emergency medicine |
| Developer docs | language and library documentation (DevDocs), Linux and server Q&A |
| Home, repair and off-grid | repair guides, electrical, plumbing, solar, bicycles, woodworking |
| Food and homesteading | cooking, recipes, preserving, gardening, brewing, animals |
| Encyclopedia | Wikipedia, in three sizes |
| Textbooks | open textbooks (Wikibooks, OpenStax), in two sizes; the full size adds LibreTexts |
| Travel and languages | travel guides and phrasebooks (Wikivoyage), travel and language Q&A |
| Law and money | law and personal finance Q&A, consumer rights, IRS and CFPB guides |
| Flying | the FAA's pilot handbooks, the AIM, the rules for pilots, test standards, aviation Q&A |
| Dictionary | Wiktionary |

All have recipes in `packs/recipes/` and are built; `packs/README.md` lists what each holds, its size, and what's left out.

A recipe can also take a folder of your own (a `path` source), to make a pack of your own documents to share or copy to another computer.

Video packs (Kiwix has archives of some YouTube channels and of TED talks) are planned for phase 4: they need a player in the app and search over titles and transcripts.

### Offline installs

Planned for phase 3: a release saved as an **offline installer folder**, with installers for each platform, a model and chosen packs, and a checksum file. Copying that folder to a drive and opening it on a computer with no internet installs everything.

### Releases and updates

The app's version is the Cargo workspace's (`Cargo.toml`), which the app reads at run time. A release is a tag `vX.Y.Z` on a commit where the version matches; `.github/workflows/release.yml` builds the app and the CLI on macOS (Apple Silicon, and Intel cross-built on the same runner), Windows (x64) and Linux (x86-64), signs the update files with the release key (the `TAURI_SIGNING_PRIVATE_KEY` secret), and makes a draft release for a person to read and publish. Its files have the same names in every release (`Almanac-macOS-arm64.dmg`, `Almanac-macOS-x86_64.dmg`, `Almanac-Windows-x64-setup.exe`, `Almanac-Linux-x86_64.AppImage` and so on), so the website's links to the latest release always work. Started by hand, the workflow is a dry run: it builds everything and keeps the files as workflow artifacts, signed with a throwaway key.

The app updates itself with Tauri's updater. It reads `latest.json` from the latest release, which lists each platform's update file, its signature and the version; `.github/scripts/latest_json.py` writes it and refuses a signature made with another key or for another version. The app installs an update only if its minisign signature matches the public key built into it (`tauri.conf.json`) and names the version it claims to be. Checking happens when the person clicks Check for updates in Settings, or at startup when they turned on `check_for_updates` (off by default). Installing waits for their click, and on Windows refuses while an answer is running, since the installer closes the app. On macOS the app is replaced in place; on Windows the installer runs without questions; on Linux the AppImage is replaced, or the Debian package reinstalled.

The macOS app is signed with a Developer ID and notarized by Apple, so macOS opens it after the usual one-time question for apps from the internet. The release workflow signs the app, the helpers inside it and PDFium with the hardened runtime, notarizes the app and the disk image, and staples Apple's tickets to both; dry runs and local builds are signed ad hoc.

### Desktop app

`app/` is a Tauri 2 window: a Preact page (`app/src`) over Rust commands (`app/src-tauri`) that call the core. A chat's progress streams to the window over a channel; the engine's state (loading, ready, failed) is broadcast as an event. The engine starts with the app and is replaced when the model or its settings change; a load that is replaced midway is abandoned and its engine stopped.

The window has chats (grouped by date, renamed by double-clicking, exported as Markdown one at a time or all at once, each with its own permission mode and optional working folder), approval cards for file changes and commands (allow once, allow for the chat, or decline with a note for the model), undo for file writes and edits, a card under the answer for each file a turn wrote (documents and pictures open in their usual app, anything else is only shown in its folder; the app opens only files Almanac wrote), the sidebar's view of each chat (what it's doing, waiting for an OK, an answer not yet seen), notes about other chats and, while the person is in another app, a system notification that opens the chat (Apple's notification center on a Mac, Tauri's notification plugin on Windows and Linux), the dock or taskbar asking for attention, and a dock badge counting the chats waiting, libraries (create from folders or imported files, update with progress, download packs from the catalog or install them from files, remove them), and settings (model, thinking, context, memory, granted folders, theme, updates, and how Almanac works). The theme (system, light or dark) is set on the window itself, so native dialogs and menus match and the page follows through `prefers-color-scheme`.

For development, `npm run dev` in `app/` serves the window in a browser against a stand-in backend with sample data, and `npm run selftest` starts the real app and works its window against the real backend and model: it asks a question from a library, allows a file change and declines a command, undoes the change, stops an answer with Esc, renames and deletes chats while they answer, reopens a chat from disk, switches the theme, saves memory and settings, and quits.

### Evals

`evals/` holds a small set of questions, 37 of them, scored by simple pattern checks rather than a judge model. They cover:

- answers from a made-up household binder, with the right citation;
- questions the binder doesn't cover, whose answers may cite only documents whose facts they use;
- safety warnings that must be there;
- the agent's behaviour: ignoring planted instructions, asking before changes, staying inside its folders.

`almanac-eval` runs them against one or more models in a temporary Almanac folder and writes a short report. The results choose the model to recommend for each amount of memory, and a change to the prompt or the agent is checked against them. See `evals/README.md`.

## Phases

Phases 1 and 2 are done, and so are the first five steps of phase 3. The rest is the plan.

1. **Core and CLI** (done). Engine build and management, workspace, libraries (ingest, index, search), the agent with its tools, permission modes and undo, sandboxes on macOS and Linux, and the `almanac` command.
2. **Desktop app** (done). Tauri 2 window over the same core: chat, libraries, grants, approvals, settings.
3. **Distribution.** In order:
   1. evals (done);
   2. the pack builder and the packs in the table above (done);
   3. installing packs in the app and the CLI, from the catalog or from your own files (done);
   4. release builds for all three platforms, with signed updates from inside the app (done);
   5. model downloads with recommendations by memory, from the models that do best in the evals (done);
   6. the offline installer folder, and updates from a file.
4. **More.** A Windows sandbox, search by meaning, reading scanned documents with vision models, video packs, code signing.

## Credits

Almanac's library search, citation checking and survival focus build on ideas from [survival-llm](https://github.com/anonnerdfrenzy/survival-llm) (MIT). The engine is [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT), and PDFs are read with [PDFium](https://pdfium.googlesource.com/pdfium/) (BSD-3-Clause and Apache 2.0). [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) lists everything Almanac ships or builds on, with its license.
