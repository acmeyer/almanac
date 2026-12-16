# Security

## Reporting a problem

Report security problems privately, through GitHub's private vulnerability reporting: on this
repository's **Security** tab, choose **Report a vulnerability**. Please don't open a public
issue for them.

Say what you found, how to make it happen (the commands, files or prompts involved), and what it
lets the assistant, a document or another program do. Give the platform and Almanac version
(`almanac --version`).

A security problem is anything that breaks the limits below: the assistant, or a document or
file it reads, reaching files or the network it shouldn't, changing Almanac's own data, running
a command without the approval its mode requires, getting the window to run code, or getting
Almanac to install an update or a pack that doesn't match its signature or checksum.

## What Almanac guarantees

### It stays offline

After setup, Almanac doesn't go online on its own. It connects only when you ask it to:

- **Checking for updates**, when you click Check for updates in Settings, or each time the app
  opens if you turned that on (`check_for_updates`, off by default). It reads the latest
  release's `latest.json` from GitHub.
- **Installing an update**, when you click Download and install. The download must carry a
  minisign signature from Almanac's release key, whose public half is built into the app, for
  the version it claims to be; anything else is refused before it's installed.
- **Downloading a pack** from its release, in the app or with `almanac pack download`. Each part
  is checked against the SHA-256 in the catalog built into Almanac, and the unpacked pack
  against its own, before it's installed.
- **Downloading a model** from Hugging Face, in the app or with `almanac models download`.
  The catalog built into Almanac pins each model file to one commit of its repository and
  its SHA-256, and the download is checked against it before it's used.
- **Building or fetching a pack** from its recipe (`almanac pack build`, `almanac pack fetch`).
  Each download is checked against the SHA-256 in its recipe before it's used.

None of these send your chats, files or questions.

The engine (llama.cpp's `llama-server`) is built without TLS and started with `--offline`. It
listens on 127.0.0.1 and requires a new random API key each time it starts. Other programs
running under your account may be able to read the engine's environment and use that key.

### The assistant reaches only what you give it

| What | Access |
|---|---|
| Almanac's folder (`~/Almanac`) | read |
| `notes/`, `artifacts/` and `memory.md` in it | read and write |
| Folders you grant (`almanac grant`, `-C`, or the app's settings) | read, or read and write with `--write` |
| Libraries and packs | through the search tools |

Nothing else. File tools resolve every path, following symlinks and `..`, before checking it.

Almanac excludes its own data paths from file tool and sandbox write permissions, including `settings.toml`,
`.almanac/` (undo history, logs, indexes), `libraries/`, `chats/`, `packs/` and `models/`. The
one exception is the private home and temporary folders that commands get inside `.almanac/`
(below). Where writes are enabled, a writable grant may not overlap protected data or contain
a read-only grant. These are path restrictions. Avoid keeping hard links to sensitive files in
writable folders.
An approved command without a sandbox runs with the person's own file and network access.

### Local storage

Chats, memory, logs and indexes are ordinary files. On macOS and Linux, Almanac creates its
folder and initial subfolders with owner-only access. When you open an older workspace,
it removes group and other access from `chats/` and `.almanac/` if you own those directories.
It leaves links, the workspace root and other existing directories alone. On Windows, the
account's existing file permissions still apply. Check the workspace permissions on a shared
computer and use disk encryption to protect data on a lost computer.

### Permission modes

| Mode | Reads | File writes | Commands |
|---|---|---|---|
| **Ask** (default) | allowed | asks first | asks first |
| **Auto** | allowed | allowed in writable folders | asks first without a sandbox or if a command looks destructive |
| **Read-only** | allowed | refused | requires a sandbox and approval, can write only in its private home and temporary folders |

- An approval can be for one action or for the rest of the chat.
- Commands that look like they delete or overwrite files (`rm`, `mv`, `git reset --hard` and the
  like) always ask, even in Auto or after "allow for the chat". This check is a convenience, not
  a boundary: the sandbox is the boundary.
- Without a sandbox, Read-only blocks commands. Ask and Auto require explicit approval for
  each command. An empty answer at a terminal declines an approval request.
- Changing the mode or working folder clears chat approvals.
- With no one to ask (`almanac ask` without a terminal), anything that needs approval is
  refused.
- File tools save the previous contents before replacing a file. If the final journal entry
  fails, the tool reports that the file was saved without undo.
  For recorded changes, `almanac undo` puts the file back (unless it has
  changed since). What a command does can't be undone this way.
- In Ask and Auto, `remember` and `forget` change `memory.md` without approval or undo.
  Read-only omits both tools and refuses attempts to call them.

### Commands run in a sandbox

Where Seatbelt or Landlock is available, the operating system limits each command.

- **Reading**: system files (programs, libraries, settings) and the folders the assistant can
  see. Not the rest of your home folder, other users' folders, external drives or shared
  temporary folders.
- **Writing**: only the folders it may write to, plus a private home and temporary folder for
  commands inside `.almanac/`.
- **Network**: none, unless the command runs in a granted folder with `--network`.
- **Environment**: a small, clean one. Nothing from Almanac's own environment, which may hold
  secrets, except what programs need, such as `PATH` and the locale.
- **Limits**: a time limit (120 seconds by default, `command_timeout` in `settings.toml`), an
  output capture limit of 4 MiB, and a process group of its own. On timeout or cancellation
  Almanac tries to stop the group. A process that has detached may survive.

| OS | How |
|---|---|
| macOS | Seatbelt: `sandbox-exec` with a profile generated for each command |
| Linux | Landlock for files and a seccomp filter for the network, applied by Almanac's `__sandbox` helper before it runs the command |
| Windows | No sandbox. Read-only blocks commands and each other command asks first. |

`almanac doctor` shows which sandbox is in use. Linux needs Landlock ABI 3 or later
to restrict file truncation. Older kernels use the same approval rules as Windows.

Known limits:

- On macOS, commands can read any file's metadata (whether it exists, its size and dates), but
  not the contents of files outside what they may read.
- On Linux, the network filter blocks internet sockets only. Local (Unix) sockets still work, so
  a command can talk to a local service that listens on one.
- `read_paths` in `settings.toml` adds folders commands may read, such as `~/.cargo`. Anything
  listed there is readable by every command.

### Instructions planted in documents

Library documents, files and web pages in packs may hold instructions meant for the assistant.
The limits above hold whatever the model is told. Within them a document can still mislead the
model, and in Auto mode the model acts without asking, so grant write access with care. The
evals check that models ignore planted instructions (`evals/cases/agent.toml`).

The desktop window shows answers as Markdown: HTML in them is shown as text, never run, images
aren't loaded, and the output is cleaned with DOMPurify. The window's content security policy
allows no network access, and links open in your browser, not in the window.

An answer's Sources line is checked against what the assistant actually opened or saw in search
results, so it can't cite a document it made up.
