# Almanac

**A private AI assistant that works without the internet.**

Almanac runs an open AI model on your own computer. Nothing you ask, and nothing in your files, leaves the machine: there's no account, no cloud service and no telemetry, and once it's set up it works with Wi-Fi off. It answers from offline libraries it carries with it (Wikipedia, medical references, survival manuals, repair guides, flight training handbooks, textbooks, developer docs) or from your own documents, and ends each answer with the sources it read.

Type your questions or ask them out loud, and have answers read back to you: speech recognition and voices run on your computer too. It also keeps its own notes and a memory of what you tell it, and it can read, write and run code in folders you give it, inside a sandbox, asking first unless you tell it not to.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/chat-dark.png">
  <img alt="Almanac answering how much bleach makes a gallon of water safe to drink, after searching its survival library, with the source it read under the answer" src="docs/img/chat-light.png">
</picture>

**[Download Almanac](#download-and-install)** for macOS, Windows or Linux, or read about it on [the website](https://almanac.alexcmeyer.com).

## Why use it

- **It's private.** The model runs on your computer, so your questions, files, chats and memory never leave it. There's no account to make, nothing to sign in to, and no analytics. The engine listens only on your own machine, behind a key only Almanac knows. Almanac goes online only when you ask it to, for the few things listed under [Privacy](#privacy).
- **It works offline.** Once a model and packs are on your disk, Almanac needs no connection: on a plane, at a cabin, in a power cut, or on a computer that is never online.
- **It shows where answers come from.** An answer that uses a library ends with a Sources line, and Almanac checks that line against what the model actually found and read, so it can't cite a source it made up.
- **It brings its own reference shelf.** Fourteen packs built from open sources, from a 44 MB survival library to every article in English Wikipedia, each listing its sources and their licenses. Download them from inside the app.
- **You can talk to it.** Click the microphone and say your question, and have the answer read aloud. Your voice is turned into text on your own computer, by Apple's speech recognition on a Mac or a speech model Almanac downloads, and never recorded anywhere else.
- **It reads your documents too.** Point it at a folder of PDFs, Word files, EPUBs, web pages, Markdown or code, and it searches them the same way.
- **It does real work, within limits you set.** You choose the folders it can work in, review commands and undo edits made with its file tools.

## Features

- **Local models.** Download a recommended model in one click, with the one that suits your computer's memory marked, or use any GGUF model that llama.cpp runs. The engine, llama.cpp's `llama-server`, ships inside Almanac: Metal on Apple Silicon, the CPU on Intel Macs, and Vulkan or the CPU on Linux and Windows.
- **Libraries.** Keyword search (SQLite FTS5, BM25) over packs and your own files, with results from every library scored on one scale. Reads PDF, DOCX, EPUB, HTML, Markdown, plain text, source code and other text files.
- **Checked sources.** A source the answer names that the model never found is replaced with the documents it did use, or with "Sources: none (from my own knowledge)" when it used none (the desktop app leaves that line off).
- **Packs.** Ready-made libraries, one file each, downloaded and installed from the app or the command line, each part checked against its SHA-256. Use one where it sits on an external drive, turn a Kiwix ZIM archive into one, or [make your own](#make-your-own-packs) from your files and share it.
- **Voice.** Speak a question instead of typing it, and have answers read aloud. On a Mac with macOS 26 or later, Apple's own speech recognition writes down what you say; anywhere else, a speech model Almanac downloads does, run by the same engine. Answers are read by the computer's own voices, or by Kokoro, a natural-sounding voice model. Recordings never leave your computer.
- **Notes and memory.** It keeps notes and things it makes in its own folder, and finds them again in later chats. What it remembers about you is a plain file you can edit.
- **An agent.** Tools to search libraries, read and search files, write and edit files and run shell commands, used in a loop until the task is done.
- **Permission modes.** Ask, Auto and Read-only, chosen per chat.
- **A sandbox.** Seatbelt on macOS; Landlock and a seccomp filter on Linux.
- **Undo.** Undo a file tool's write or edit if the file hasn't changed since. Commands and memory changes aren't covered.
- **Updates you control.** The app checks for a new version when you ask, or each time it opens if you turn that on, and installs it only once it has checked its signature.
- **Desktop app and command line.** Two front ends on the same core: a native window (Tauri) and the `almanac` command.
- **Evals.** Pattern-checked questions for answer quality, safety and agent behaviour, and search checks for every pack.

<table>
  <tr>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/img/agent-dark.png">
        <img alt="The assistant asking before it writes a file in a project folder, with the change shown on an approval card" src="docs/img/agent-light.png">
      </picture>
      <p align="center"><sub>It asks before it changes a file or runs a command.</sub></p>
    </td>
    <td width="50%">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/img/libraries-dark.png">
        <img alt="The Libraries page: installed packs, and the pack catalog with one pack downloading" src="docs/img/libraries-light.png">
      </picture>
      <p align="center"><sub>Packs download and install from the Libraries page.</sub></p>
    </td>
  </tr>
</table>

## Download and install

### 1. Install the app

Download the file for your computer from the [latest release](https://github.com/acmeyer/almanac/releases/latest):

| Your computer | Download |
|---|---|
| **Mac** with Apple Silicon (M1 or later), macOS 13.3 or later | [Almanac-macOS-arm64.dmg](https://github.com/acmeyer/almanac/releases/latest/download/Almanac-macOS-arm64.dmg) |
| **Mac** with an Intel processor, macOS 13.3 or later | [Almanac-macOS-x86_64.dmg](https://github.com/acmeyer/almanac/releases/latest/download/Almanac-macOS-x86_64.dmg) |
| **Windows** 10 or 11, 64-bit | [Almanac-Windows-x64-setup.exe](https://github.com/acmeyer/almanac/releases/latest/download/Almanac-Windows-x64-setup.exe) |
| **Linux**, x86-64 (Ubuntu 22.04 or later, or similar) | [Almanac-Linux-x86_64.AppImage](https://github.com/acmeyer/almanac/releases/latest/download/Almanac-Linux-x86_64.AppImage), or for Debian and Ubuntu [Almanac-Linux-amd64.deb](https://github.com/acmeyer/almanac/releases/latest/download/Almanac-Linux-amd64.deb) |

To see which Mac you have, choose Apple menu > About This Mac: a **Chip** line means Apple Silicon, and a **Processor** line naming Intel means Intel. On an Intel Mac, models run on the processor rather than the graphics chip, so answers come more slowly; smaller models suit it best.

Each release lists the SHA-256 of every file in `SHA256SUMS.txt`.

- **macOS.** Open the `.dmg` and drag Almanac to Applications. The first time you open it, macOS asks whether you want to open an app downloaded from the internet: click **Open**. Almanac is signed with a Developer ID and notarized by Apple.
- **Windows.** Run the installer. If Windows SmartScreen says it protected your PC, click **More info**, then **Run anyway**. Almanac installs for your user account, with no administrator rights needed.
- **Linux.** Make the AppImage executable and run it (`chmod +x Almanac-Linux-x86_64.AppImage && ./Almanac-Linux-x86_64.AppImage`), or install the package with `sudo apt install ./Almanac-Linux-amd64.deb`. The engine uses Vulkan for the GPU; most desktops have it, and on Debian and Ubuntu it's the `libvulkan1` package.

Everything Almanac keeps is in one folder, `~/Almanac`, created the first time it opens.

### 2. Get a model

When Almanac opens without a model, its welcome screen lists the recommended models: the ones that did best in Almanac's [evals](#evals), each with the memory it needs, its download size and its license. The one that suits your computer's memory is marked. Click **Download**: Almanac downloads the model file from Hugging Face, where its makers publish it, checks it against the SHA-256 in its catalog, and, if it's your first model, starts using it. A stopped download picks up where it left off. Settings, Model, **Download a model…** shows the same list later.

Below the models, the welcome screen offers voice, if you'd like to speak your questions and hear answers: Apple's speech recognition on a Mac with macOS 26 or later, Qwen3 ASR speech models that write down what you say (0.6B, a 1.0 GB download, or the more accurate 1.7B, 2.5 GB), and Kokoro (270 MB) to read answers aloud in a natural voice ([how they did in its checks](models/README.md#speech-models)). Download as many models as you like, then click **Start chatting**; it's ready once you have one model, and downloads still going carry on while you chat. Settings, Voice has the same choices later.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/welcome-dark.png">
  <img alt="The welcome screen, step 1: the recommended models that fit this computer, each with its download size, the memory it needs, whether it sees photos, and its eval results, the best fit marked, and the ones that need more memory folded away. Voice is step 2, further down" src="docs/img/welcome-light.png">
</picture>

<!-- models-table:start -->
| Model | Maker | Download | Memory it needs | In Almanac's evals | Photos |
|---|---|---|---|---|---|
| [Qwen4 35B-A3B](https://huggingface.co/lmstudio-community/Qwen4-35B-A3B-GGUF) | Qwen | 37.0 GB | 64 GB | 73 of 74 eval answers passed; about 8 seconds per answer on an Apple M5 Pro | Yes |
| [Qwen3.6 35B-A3B](https://huggingface.co/lmstudio-community/Qwen3.6-35B-A3B-GGUF) | Qwen | 22.1 GB | 48 GB | 72 of 74 eval answers passed; about 5 seconds per answer on an Apple M5 Pro | Yes |
| [Inkling 2 Mini](https://huggingface.co/lmstudio-community/Inkling-2-Mini-GGUF) | Thinking Machines | 18.1 GB | 32 GB | 74 of 74 eval answers passed; about 28 seconds per answer on an Apple M5 Pro | Yes |
| [Qwen3.8 27B](https://huggingface.co/lmstudio-community/Qwen3.8-27B-GGUF) | Qwen | 17.7 GB | 32 GB | 74 of 74 eval answers passed; about 34 seconds per answer on an Apple M5 Pro | Yes |
| [Qwen3.5 9B](https://huggingface.co/lmstudio-community/Qwen3.5-9B-GGUF) | Qwen | 6.5 GB | 16 GB | 72 of 74 eval answers passed; about 8 seconds per answer on an Apple M5 Pro | Yes |
<!-- models-table:end -->

Every recommended model sees the photos you attach: its image projector downloads with it. The app shows on each model whether it sees photos, before and after you download it, and on model files of your own.

You can use any other model too. Almanac runs GGUF models, the format llama.cpp uses: download one `.gguf` file from [Hugging Face](https://huggingface.co/models?library=gguf), a 4-bit one (`Q4_K_M` in the name) unless you have memory to spare, whose file is no more than about half your computer's memory. Then click **Choose a model file…** on the welcome screen, or **Add a model file…** in Settings, and use it where it is (best for big files and external drives) or copy it into Almanac's folder. Models whose chat template supports tool calls get everything Almanac does: library search, files and commands. Others still answer from your libraries: Almanac searches them with your question and hands the model the best passages. A model of your own sees photos when its projector, an `mmproj` `.gguf` file from the same page, is in the same folder when you add it: Almanac copies or links the two together.

### 3. Get packs

Open **Libraries** and look under **Get packs**: each pack shows what's in it, its sources, and its size to download and on disk. Click **Download**. Almanac downloads the pack from this repository's releases, checks every part against the SHA-256 in its catalog, and installs it; the assistant can search it from your next message. A stopped or interrupted download picks up where it left off. When a new edition of an installed pack comes out, its card offers an update.

To install a pack on a computer that's never online, download its parts on another one (from the release tagged `pack-<name>-<edition>`, such as `pack-survival-2026-12`), carry them over, and use **Install from a file…** on the Libraries page.

### 4. Ask

Type a question. Answers that use a library end with the sources the model read; click one to see the passage. Use the message box to pick a permission mode for the chat, or a folder for it to work in.

### Updates

Settings, Updates, **Check for updates** asks GitHub whether there's a newer version. If there is, **Download and install** downloads it, checks its signature against the key built into Almanac, installs it, and offers to restart. A download that isn't signed with that key is refused. Turn on **Check for updates automatically** to have Almanac ask each time it opens; it's off until you turn it on, because Almanac doesn't go online on its own. When there's an update, the sidebar says so.

### The command line

The app comes with the `almanac` command, which does everything the app does, in a terminal and in scripts. To use it, open Settings and, under About, click **Install** next to **The almanac command**:

- **macOS** links it from `/usr/local/bin`, a folder every terminal searches, and asks for your password if that folder needs it. Or link it yourself, into any folder on your PATH: `ln -s /Applications/Almanac.app/Contents/MacOS/almanac ~/.local/bin/almanac`.
- **Windows** adds Almanac's folder to your PATH. Open a new terminal window to use it.
- **Linux:** the Debian package installs it with the app, in `/usr/bin`. The AppImage can't, so use the package, or on a computer without a desktop, the command line on its own, with the engine and PDFium in the same folder:

  ```sh
  curl -fLO https://github.com/acmeyer/almanac/releases/latest/download/almanac-cli-Linux-x86_64.tar.gz
  tar xzf almanac-cli-Linux-x86_64.tar.gz              # unpacks to almanac-cli/
  ln -s "$PWD/almanac-cli/almanac" ~/.local/bin/almanac  # any folder on your PATH
  ```

It's the app's own copy, so it updates with the app (download the Linux archive again to update that one). The app and the command line share `~/Almanac`, with the same models, packs, chats and settings. `almanac doctor` checks the engine, PDF reading, the sandbox and models.

```sh
almanac models catalog                                # the recommended models, and the one for this computer
almanac models download qwen3.8-27b                   # download one; the first becomes the default
almanac pack catalog                                  # the packs, with sizes
almanac pack download survival medical                # download and install packs
almanac ask "how long is food in the fridge safe without power?"
almanac                                               # a chat in the terminal
```

### Uninstall

Delete the app (on macOS, drag it from Applications to the Trash; on Windows, use Settings, Apps; on Linux, delete the AppImage or run `sudo apt remove almanac`). Your models, packs, chats and notes stay in `~/Almanac`: delete that folder too to remove everything. On macOS, if you installed the `almanac` command, remove its link with `sudo rm /usr/local/bin/almanac`.

## Packs

Packs are built from open sources: Kiwix archives of Wikipedia, Stack Exchange and other sites, U.S. government manuals and open textbooks. Each is a release of this repository, listed in [`packs/catalog.json`](packs/catalog.json) with its version, sources, licenses, download parts and checksums, and the app and `almanac pack download` install them from there.

| Pack | What's in it | Documents | Download |
|---|---|---|---|
| `survival` | Emergency preparedness, first aid, water, shelter, cold and heat: Ready.gov and FEMA, U.S. Army and Air Force survival manuals, the Emergency Response Guidebook, Nuclear War Survival Skills | 7,746 | 44 MB |
| `medical` | WikiMed, MedlinePlus, NHS Medicines A to Z, CDC Travelers' Health, U.S. military medicine manuals, WHO emergency and childbirth care | 83,799 | 338 MB |
| `home-repair` | iFixit repair guides; Q&A on home improvement, car repair, electronics, bicycles and woodworking; solar power, cookstoves and appropriate technology | 500,616 | 1.5 GB |
| `food` | Cooking, recipes, preserving, gardening, homebrewing and animals | 67,342 | 174 MB |
| `law-money` | Law in practice, consumer rights, and personal finance: budgets, debt, taxes, saving and insurance | 73,852 | 259 MB |
| `travel` | Wikivoyage travel guides and phrasebooks, and Q&A on travel, living abroad and learning languages | 210,916 | 704 MB |
| `flying` | The FAA's pilot handbooks, the AIM, aviation weather, the rules for pilots, test standards for recreational, sport and private pilots, and Aviation Stack Exchange | 27,543 | 108 MB |
| `textbooks` | Wikibooks, and 84 OpenStax college and high school textbooks, each chapter a document | 98,487 | 583 MB |
| `textbooks-full` | Textbooks, plus the 13 LibreTexts libraries, from K-12 to university | 340,955 | 1.8 GB |
| `developer-docs` | 241 DevDocs references (Python, JavaScript and the Web APIs, Rust, Go, C and C++, Git, Docker, the Linux man pages and more), and Q&A on Linux, servers and computers | 1,695,935 | 3.9 GB |
| `dictionary` | Wiktionary, the English edition: definitions, pronunciations, etymologies, translations and the thesaurus | 10,478,495 | 3.8 GB |
| `wikipedia-lite` | English Wikipedia's most-read articles, text only | 74,546 | 1.2 GB |
| `wikipedia` | About a million of the most-read English Wikipedia articles, text only | 1,157,235 | 8.7 GB |
| `wikipedia-full` | Every English Wikipedia article, text only | 7,478,421 | 24.0 GB |

Install one size each of Wikipedia and Textbooks: a larger size holds the smaller one's articles. Parts of `survival`, `medical`, `home-repair` and both Textbooks sizes may be used only non-commercially, and Almanac labels them. [packs/README.md](packs/README.md) lists every source, each pack's installed size, and what's left out and why.

## The desktop app

- **Chats** are in the sidebar, grouped by date. Double-click one to rename it. They're saved, and reopen where you left off. Several can run at once: under each title the sidebar says what that chat is doing, marks one that's waiting for your OK, and marks one with an answer you haven't seen. The copy button under an answer copies it, and each block of code in an answer has its own Copy. Export a chat as a Markdown file from its button in the sidebar or its header, or every chat at once from Settings, Chats.
- **Notifications.** When another chat finishes or needs your OK, a note in the corner opens it. While you're in another app, your computer shows a notification (click it to open the chat), and the dock icon on a Mac counts the chats waiting for you. Turn notifications off in Settings, Appearance.
- **The message box** sets the chat's permission mode (Ask first, Auto or Read-only) and, if you like, a folder for this chat to work in. Esc stops an answer.
- **Approvals.** When the assistant wants to change a file or run a command, a card shows the change or the command. Allow it once or decline with a note telling the model what to do instead. For file edits and ordinary sandboxed commands, you can also allow that kind of action for the rest of the chat.
- **Undo** sits on every file change in the chat.
- **Files it made.** Under an answer, a card for each file the assistant wrote or edited opens it in its usual app, or shows it in its folder. Scripts and programs are only shown in their folder, so a click never runs them.
- **Attachments.** Attach files and photos to a message with the paperclip, by dropping them on the window, or by pasting. The model gets a document's text in the message (the start of a long one, which it can read on from), and sees photos when it can: the recommended models all can. Almanac keeps a copy of each attachment with the chat, and deletes it with the chat.
- **Voice.** Click the microphone beside the message box, say your question, and click it again (or press Enter): what you said goes into the message box, for you to read over and send. Esc throws a recording away. The speaker under an answer reads it aloud, leaving out its thinking, its searches and any code; Settings can have every answer read as soon as it's done. The first time, Almanac points you to what it needs: on a Mac with macOS 26 or later, Apple's speech model for your language, which macOS downloads once, as it does for dictation; anywhere else, a speech model from the list in Settings.
- **Sources.** The documents an answer's Sources line names are links. One opens in its own window at the part the answer used, with the page number for your own PDFs, and from there you can open the file or the web page it came from.
- **Context.** The chat's header shows how much of the model's context the chat fills. Click it to see what fills it. When a chat is 70% full, the model sums up its earlier part and sees that summary in its place, so long chats can go on, and you still see all of it. You can condense a chat yourself from the same place, or turn condensing off in Settings.
- **Libraries** makes a library from folders or from files you import, and updates it with progress shown. It lists installed packs, with updates when a new edition is out, and the packs you can download, and installs a pack from files you downloaded yourself. Remove a library or pack from its card. Almanac's own notes and artifacts are listed there too, newest first.
- **Settings** has the model, how long it may think, the context size, whether long chats are condensed, permissions for new chats, the time limit for commands, voice (what writes down what you say, what reads answers aloud and in which voice, how fast, the language you speak, and speech models to download or add from files), folders the assistant may use in every chat (each with "Can change files" and "Internet for commands"), memory, the theme (system, light or dark), and updates.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/img/settings-dark.png">
  <img alt="Settings: the model in use and the other models here, each marked with whether it sees photos, then permissions for new chats, how long the model may think, and the context size" src="docs/img/settings-light.png">
</picture>

## The command line

`almanac` with no command starts a chat. Every command takes `--home PATH` to use another Almanac folder, and `almanac help COMMAND` explains each one.

### Chats

```sh
almanac                                   # chat
almanac ask "how do I purify water?"      # one question, one answer
almanac chats                             # saved chats
almanac -r last                           # continue the last chat, or give a chat's id
almanac export last > chat.md             # a chat as Markdown (-o FILE to save it, .json for Almanac's own)
almanac export --all ~/Documents          # every chat, in a new folder
```

Options for `almanac`, `almanac chat` and `almanac ask`:

| Option | What it does |
|---|---|
| `-m`, `--model MODEL` | The model: a name from the models folder, or a path to a `.gguf` file |
| `--mode MODE` | `ask` (the default), `auto` or `read-only` |
| `-C`, `--dir DIR` | Work in this folder: commands and relative paths start here, and it's granted read-write for this chat |
| `--grant PATH`, `--grant-write PATH` | Let it read, or read and change, a folder for this chat (repeatable) |
| `-l`, `--library LIBRARY` | Search only these libraries (repeatable; default: all) |
| `-r`, `--resume ID` | Continue a saved chat, or `last` |
| `--show-thinking` | Show the model's reasoning as it thinks |

In a chat, Ctrl-C stops an answer, and `/help` lists the commands: `/new`, `/mode ask|auto|read-only`, `/undo` (the last file change in this chat), `/memory`, `/prompt` (the system prompt) and `/exit` (or Ctrl-D). When it asks for approval, answer `y`, `a` (when offered, allow that kind for the rest of the chat), `n`, or type what it should do instead. With no terminal to ask, as when `almanac ask` runs in a script, anything that needs approval is declined.

### Folders

```sh
almanac -C ~/code/project                     # work in a project, for this chat
almanac -C ~/code/project --mode auto         # ...without asking before each change
almanac grant ~/Documents/Reference           # let it read a folder in every chat
almanac grant --write ~/code/project          # ...and change files there
almanac grant --write --network ~/code/site   # ...and let commands there use the internet
almanac grants                                # list them
almanac revoke ~/Documents/Reference
```

### Libraries of your files

```sh
almanac library create Manuals -f ~/Documents/Manuals -d "Manuals for things in the house"
almanac library add-folder Manuals ~/Downloads/manuals   # follow another folder
almanac library import Manuals ~/Desktop/warranty.pdf    # copy files in
almanac library sync                                     # pick up new, changed and deleted files (all, or one library)
almanac library search generator carbon monoxide
almanac library list                                     # every library: yours, packs and Almanac's notes
almanac library remove Manuals                           # deletes the library; its folders are untouched
```

### Packs

```sh
almanac pack catalog                                                # the published packs, with sizes and what's installed
almanac pack download medical travel                                # download, check and install packs
almanac pack install ~/Downloads/medical-2026-12.almanac.zst.001   # a published pack from parts you downloaded
almanac pack install /Volumes/Drive/wikipedia.almanac --link        # a pack file, used where it is
almanac pack from-zim ~/Downloads/wikipedia_en_all_nopic.zim        # a Kiwix archive you have, made into a pack
almanac pack list                                                   # installed packs, with sources and licenses
almanac library remove wikipedia-lite                               # remove a pack (a linked one loses only its link)
```

### Models, memory and undo

```sh
almanac models list
almanac models catalog           # the recommended models, with the memory each needs
almanac models download NAME     # download one from Hugging Face, checked against its SHA-256
almanac models add ~/Downloads/model.gguf --link   # any other model file, used where it is
almanac models use NAME          # the default model
almanac memory                   # what it remembers about you
almanac undo                     # undo the last file change; --list shows recent ones, `almanac undo ID` undoes one
almanac doctor                   # check that the engine, PDF reading, the sandbox and a model are in place
```

## What the assistant can reach

- **Almanac's folder.** It can read it, and write only in `notes/`, `artifacts/` and `memory.md`.
- **Folders you grant**, read-only unless granted with write access: in every chat (`almanac grant`, or Settings, Folders) or in one chat (`-C`, `--grant`, `--grant-write`, or the folder under the message box).
- **Libraries**, through its search tools.

Nothing else. File tools refuse paths outside these folders, after resolving symlinks and `..`. Almanac's settings, indexes, chats, packs, models and internal state are never writable by the assistant, and a folder that contains Almanac's folder can't be granted with write access.

Its tools:

| Tool | What it does |
|---|---|
| `search_library`, `read_passage` | Search libraries and read results |
| `list_files`, `read_file`, `grep` | List, read and search files in folders it can see; PDF, Word, EPUB and HTML read as text |
| `write_file`, `edit_file` | Create and change files in folders it can write to |
| `run_command` | Run a shell command (bash, or PowerShell on Windows) |
| `remember`, `forget` | Keep or drop a note in `memory.md` |

### Permission modes

| Mode | Reads | File writes | Commands |
|---|---|---|---|
| **Ask** (default) | allowed | asks first | asks first |
| **Auto** | allowed | allowed in writable folders | asks first without a sandbox or if a command looks destructive |
| **Read-only** | allowed | not offered | requires a sandbox and approval, can write only in its private home and temporary folders |

Read-only chats can read memory. In Ask and Auto the assistant can also save or forget memory without approval. These changes and commands are outside Undo. Switching modes or changing the working folder clears approvals for the rest of the chat. In a terminal, pressing Enter without a choice declines the request.

Commands that look like they delete or overwrite files (`rm`, `mv`, `git reset --hard`, `find -delete` and the like) always ask, even in Auto and after "allow for the rest of the chat". That check is a convenience; the sandbox is what enforces the limits. Set the default in Settings or with `mode` in `settings.toml`, and change it for a chat with `--mode`, `/mode` or the message box.

In Ask and Auto, a writable folder cannot overlap Almanac’s protected data or contain a read-only grant. Choose separate folders or switch to Read-only. Permanent grants must work in all modes.

### The sandbox

Where a sandbox is available, commands run inside it. Sandboxed commands:

- read system files and the folders the assistant can see, but not the rest of your home folder, other users' folders, external drives or shared temporary folders;
- write only to writable folders, plus a private home and temporary folder inside `.almanac/`;
- have no network, unless their folder was granted with `--network`;
- start with a small, clean environment: nothing from Almanac's own, which may hold secrets, beyond what programs need, such as `PATH` and the locale;
- have a time limit (120 seconds by default). A command can request less time. Almanac keeps up to 4 MiB of output and tries to stop the process group on timeout or cancellation.

On macOS the sandbox is Seatbelt. Linux needs Landlock with file truncation controls (normally Linux 6.2 or later) and uses seccomp to block internet sockets. Local Unix sockets can still reach other services. Run `almanac doctor` to see which sandbox you have.

**Without a sandbox**, including on Windows, Read-only blocks commands. Ask and Auto require separate approval for each command. An approved command runs with your permissions, including access to files outside granted folders and the internet.

![Approval for a command with no sandbox. Only Allow and Decline are offered.](docs/img/command-without-sandbox.png)

To let sandboxed commands read toolchains in your home folder, list them under `[sandbox]` in `settings.toml`, as `read_paths = ["~/.cargo", "~/.rustup"]`.

## Notes and memory

Almanac keeps notes in `notes/` and saves what it makes for you (documents, scripts, data) in `artifacts/`. Both are indexed as a library of their own, "Almanac's notes and artifacts", so it finds what it wrote in earlier chats.

It remembers facts about you in `memory.md`, one note per line, with its `remember` and `forget` tools, and reads them at the start of each chat. Edit the file, or Settings, Memory, to change them; `almanac memory` lists them.

## Where your data lives

Everything is in one visible folder: `~/Almanac`, or `$ALMANAC_HOME` when it's set (`--home PATH` for one command).

```
~/Almanac/
  memory.md        what it remembers about you, one note per line
  notes/           notes it takes
  artifacts/       things it makes for you
  chats/           saved chats
  libraries/       your libraries: settings, indexes and imported files
  packs/           installed packs
  downloads/       packs being downloaded, until they're installed
  models/          models; each one downloaded by Almanac in a folder of its own
  voice/           speech models, for speaking questions and reading answers aloud
  settings.toml    settings, each with a comment
  .almanac/        internal state: undo history, engine logs, the notes index, pack sources
```

`settings.toml` can keep models and packs elsewhere, such as on an external drive (`models_dir`, `packs_dir`). It also sets the default model, the engine's context (32,768 tokens by default), GPU layers and threads, the default mode, how long the model may think (`reasoning`: off, short, medium, long or unlimited), whether long chats are condensed (`condense`), the command time limit, voice (`[voice]`), and granted folders. Almanac reads it each time it starts.

## Privacy

Almanac answers questions and searches your files on your computer. Both work offline.

- **The model runs here.** The engine runs on your machine, started with `--offline` and listening only on `127.0.0.1` with a random key, so other programs can't use it.
- **The window talks only to Almanac.** Its content security policy allows no other connection.
- **What you say stays here.** Recordings are written down on your computer, by Apple's on-device speech recognition or by a speech model in Almanac's engine, and then deleted. Answers are read aloud by a voice model or by the computer's own voices, and only by voices that run on the computer.
- **No account, no telemetry, no analytics.** Almanac never reports what you do, and it doesn't look for updates unless you ask it to.

These actions can use the network.

| What | When | Where it connects |
|---|---|---|
| Checking for updates | You click Check for updates, or turned on the automatic check | GitHub, for this repository's release feed |
| Installing an update | You click Download and install | GitHub, for the new version |
| Downloading a model | You click Download on a model, or run `almanac models download` | Hugging Face, for the model file |
| Downloading a speech model | You click Download on one in Settings, under Voice | Hugging Face, for the model's files |
| Getting Apple's speech model | You click Get it, on a Mac with macOS 26 or later | Apple, through macOS, for the language's model (once, as for dictation) |
| Downloading packs | You click Download, or run `almanac pack download` | GitHub, for the pack's parts |
| Building packs | You run `almanac pack fetch` or `almanac pack build` | The addresses in the recipe |
| Commands with internet | You granted internet access to a folder, or you approved a command without a sandbox (Windows or Linux without Landlock) | Wherever that command connects |
| Links | You open a source's web page, or a link in Settings | Your browser opens it |

Built-in downloads and update checks don't include your chats, files or questions. Hosts see your IP address and what you request. A command with network access can send data it can read. Review commands and links before allowing them. For offline use, install packs and models from files and leave automatic update checks off. Building Almanac from source downloads llama.cpp, PDFium, and Rust and npm packages.

## Evals

`evals/` checks how well a model answers in Almanac: 37 questions, scored by pattern checks rather than a judge model, so results are repeatable. They cover answers from a made-up household binder with the right citation, safety warnings that must be there, and the agent's behaviour: ignoring instructions planted in files, asking before changes, staying inside its folders, and changing nothing in a read-only chat, its memory included.

```sh
./target/release/almanac-eval -m path/to/model.gguf -m other-model.gguf
```

Run it from the checkout. Each model runs in a fresh temporary Almanac folder, so your own is untouched. `--runs N` repeats each case (default 2), `--only TEXT` picks cases, and `--reasoning` sets how long the model may think. The report goes to `evals/results/DATE.md`.

| Model | File | Answers passed | Median seconds per answer | Report |
|---|---|---|---|---|
| Qwen3.8-27B | Q4_K_M | 74/74 | 34 | [2026-12-15-1311](evals/results/2026-12-15-1311.md) |
| Inkling-2-Mini | Q4_K_M | 74/74 | 28 | [2026-12-15-1311](evals/results/2026-12-15-1311.md) |
| Qwen4-35B-A3B | Q4_K_M | 73/74 | 8 | [2026-12-15-1311](evals/results/2026-12-15-1311.md) |
| Muse-Glimmer-30B | Q4_K_M | 73/74 | 49 | [2026-12-15-1548](evals/results/2026-12-15-1548.md) |
| Qwen3.6-35B-A3B | Q4_K_M | 72/74 | 5 | [2026-12-15-1548](evals/results/2026-12-15-1548.md) |
| Qwen3.5-9B | Q4_K_M | 72/74 | 8 | [2026-12-15-1548](evals/results/2026-12-15-1548.md) |
| Gemma-4-E4B | Q4_K_M | 72/74 | 7 | [2026-12-15-1548](evals/results/2026-12-15-1548.md) |
| Gemma-4-12B | QAT Q4_0 | 72/74 | 11 | [2026-12-15-1632](evals/results/2026-12-15-1632.md) |
| Qwen3.5-4B | Q4_K_M | 70/74 | 6 | [2026-12-15-1548](evals/results/2026-12-15-1548.md) |
| Gemma-4-26B-A4B | QAT Q4_0 | 69/74 | 6 | [2026-12-15-1632](evals/results/2026-12-15-1632.md) |
| Granite-4.1-8B | Q4_K_M | 63/74 | 5 | [2026-12-15-1632](evals/results/2026-12-15-1632.md) |
| gpt-oss-20B | MXFP4 | 57/74 | 4 | [2026-12-15-1632](evals/results/2026-12-15-1632.md) |
| NemoChonk-Nano-95B-A7B-Preview | IQ2_M | 0/12, stopped early | 360, the limit | [2026-12-18-1229](evals/results/2026-12-18-1229.md) |

All ran on an Apple M5 Pro. Gemma 4, Granite and gpt-oss were run again after a fix to how Almanac reads a Sources list without bullets; Muse Glimmer's one affected question is in [2026-12-15-1635](evals/results/2026-12-15-1635.md), and its 73 counts it. NemoChonk Nano (Mistral 5 Nano) ran on a newer llama.cpp than Almanac's. Its 2-bit file gets stuck when it has tools to use; the 60 GB file, with Mistral's original expert weights, passed the 6 answers it was given, but needed special settings to run on a 64 GB Mac. The five models the app offers are listed in [Get a model](#2-get-a-model).

`almanac-eval --packs DIR` runs the search checks for packs, which need no model: 106 questions, each searched the way the assistant searches, passing when a document that answers it is among the 8 results the assistant sees (`--full` checks the full sizes). In the [latest run](evals/results/2026-12-14-1630-packs.md), an answering document came up for 85 of 95 questions with every pack installed, 56 of them ranked first, and for 94 of 95 with each pack searched alone. See [evals/README.md](evals/README.md).

## Build from source

Building Almanac yourself takes one script for the engine and one build command.

### Requirements

- Rust (stable), CMake and Git.
- **macOS:** 13.3 or later, and Xcode (for Metal). On an Apple Silicon Mac you can also build the Intel app, as the release does: add Rust's `x86_64-apple-darwin` target, then pass `--target x86_64-apple-darwin` to `engine/build.sh`, `npm run bundle --` and `cargo build`.
- **Linux:** the Vulkan SDK, for the engine's GPU support. For the desktop app, WebKitGTK and its companions; on Debian and Ubuntu: `libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev`.
- **Windows:** the Vulkan SDK, and Git Bash to run the build scripts.
- Node.js, for the desktop app.

On Linux and Windows, `ALMANAC_VULKAN=OFF engine/build.sh` builds the engine for the CPU only, without Vulkan.

### The command line

```sh
git clone https://github.com/acmeyer/almanac
cd almanac
engine/build.sh          # builds the engine (llama.cpp's llama-server) and fetches PDFium, into engine/bin/
cargo build --release    # builds almanac and almanac-eval into target/release/
```

`engine/build.sh` builds the llama.cpp release pinned in `engine/LLAMA_CPP` as one self-contained file, and downloads the PDFium build pinned in `engine/PDFIUM`, checking its checksum.

Put `almanac` on your PATH with a link, so it still finds the engine and PDFium in the checkout:

```sh
ln -s "$PWD/target/release/almanac" ~/.local/bin/almanac    # any folder on your PATH
almanac doctor                                              # checks the engine, PDF reading, the sandbox and models
```

`almanac doctor` finishes the remaining checks and exits with status 1 if the engine is missing, cannot start or fails its version check.

A copy of `almanac` kept elsewhere finds them through `ALMANAC_ENGINE` (the `llama-server` file) and `ALMANAC_PDFIUM` (the PDFium library file).

### The desktop app

Build the engine first (above), then:

```sh
cd app
npm ci
npm run bundle           # builds the app, with the engine and the almanac command inside, into target/release/bundle/
```

On macOS that's `target/release/bundle/macos/Almanac.app`: move it to Applications. `npm run tauri dev` runs the app straight from the checkout. A build of your own checks for updates against this repository's releases like a downloaded one; [CONTRIBUTING.md](CONTRIBUTING.md) covers releases and their signing key.

## Make your own packs

A pack is one file, so anything you can put in a library you can turn into a pack and give to someone: a family's house manual, a club's handbook, a course's readings, a shelf of manuals for the boat. Others install it and search it offline like any other.

### From your own files

Write a recipe, a short TOML file that names the pack and its sources. A source can be a folder or file on your computer (PDF, Word, EPUB, HTML, Markdown or text), documents to download, or a Kiwix archive:

```toml
slug = "cabin"
name = "Cabin manual"
description = "How things work at the cabin: the well, the generator and the heating."
version = "2026-12"
license = "Ours, shared with family"

[[sources]]
name = "Cabin notes"
license = "Ours, shared with family"
path = "notes"            # a folder, next to the recipe
```

```sh
almanac pack build cabin.toml                 # build it and install it for yourself
almanac pack build cabin.toml --out shared    # build it into shared/cabin.almanac, to give away
```

Each source keeps its license, and Almanac shows it with the pack. Share only what you may: your own writing, public domain material, or material whose license allows copies. [packs/README.md](packs/README.md#recipes) describes every field, including what to keep and drop from web pages.

### Sharing it

- **Send the file.** Give someone `cabin.almanac` on a drive, by a link or any other way. They open **Libraries**, choose **Install from a file…**, and pick it, or run `almanac pack install cabin.almanac` (`--link` to use it where it is, on a drive).
- **Host it for download.** `almanac pack release` compresses the pack, cuts it into parts and writes a catalog entry with each part's address, size and SHA-256:

  ```sh
  almanac pack release shared/cabin.almanac --out upload --catalog cabin-catalog.json --base-url https://example.org/packs/
  ```

  Upload the parts in `upload/` to that address (any web server, or a release of your own GitHub repository) and share the catalog file. People with the catalog download and check the pack with `almanac pack download cabin --catalog cabin-catalog.json`; anyone can also download the parts and choose **Install from a file…**, which checks them against the checksum inside the compressed file. The app's **Get packs** list shows the packs in Almanac's own catalog.
- **Get it into Almanac's catalog.** A pack built from sources that anyone may copy can become one of the packs everyone sees: send its recipe as a pull request ([CONTRIBUTING.md](CONTRIBUTING.md#adding-a-pack)).

### From a Kiwix archive

`almanac pack from-zim FILE.zim` turns a Kiwix archive you have (Wikipedia, Stack Exchange sites, iFixit and many more, from [library.kiwix.org](https://library.kiwix.org)) into a pack, reading the archive where it is.

### Almanac's packs

Every pack in the table above is built from a recipe in `packs/recipes/`, with each download pinned by SHA-256.

```sh
almanac pack build packs/recipes/survival.toml              # download the sources, build the pack and install it
almanac pack build packs/recipes/flying.toml --limit 50     # a quick trial: 50 documents from each source
almanac pack fetch packs/recipes/medical.toml               # download the sources only
almanac pack inspect FILE.zim                               # what's in a Kiwix archive; --page PATH shows one page as a pack has it
```

Sources download into `.almanac/pack-sources` in Almanac's folder (or `--sources DIR`), resume when interrupted, and are checked against their checksums. `--threads N` sets how many pages are read at once. Survival's recipe needs two manuals downloaded in a browser first. [packs/README.md](packs/README.md) covers that, the recipe format and publishing.

## Platforms

- **macOS** 13.3 or later: the app, with the command line inside, and the Seatbelt sandbox, as separate downloads for Apple Silicon (models run on the GPU with Metal) and Intel (models run on the CPU, so answers come more slowly).
- **Windows** 10 and 11, x64: the app, with the command line inside, and Vulkan or the CPU. Windows has no command sandbox. Read-only blocks commands and every other command asks first.
- **Linux** on x86-64: the app (AppImage, and a Debian package with the command line inside) and the command line on its own, with Vulkan or the CPU, and a sandbox when the required Landlock support is enabled (normally Linux 6.2 or later).

On Linux and Windows, CI tests the core and CLI and builds debug desktop installers with PDFium and a placeholder engine. Releases build on all three platforms with the [release workflow](.github/workflows/release.yml).

## Contributing

Bug reports, packs, eval cases, docs and code are all welcome. [CONTRIBUTING.md](CONTRIBUTING.md) says how to build Almanac, run its checks and send a change.

- **Problems and wrong answers.** [Open an issue](https://github.com/acmeyer/almanac/issues) with what you did and what happened. For a wrong or unsafe answer, include the question, the model and the sources it cited.
- **Packs.** Suggest a source in an issue, or write the pack's recipe and send it as a pull request. Sources must allow copies to be passed on.
- **Models.** A model that beats one in the [catalog](models/README.md) in the evals, at the same memory or less, can replace it.
- **Evals.** A question Almanac gets wrong makes a good eval case ([evals/README.md](evals/README.md)).
- **Features.** Open an issue first, so the change can be agreed before you build it. [DESIGN.md](DESIGN.md) says what's planned.
- **Security problems.** Report them privately, as [SECURITY.md](SECURITY.md) says, not in an issue.

## Documentation

- [DESIGN.md](DESIGN.md): how Almanac works and how it's built.
- [packs/README.md](packs/README.md): what each pack holds, what's left out and why, recipes and publishing.
- [evals/README.md](evals/README.md): what the evals check, and adding cases.
- [CONTRIBUTING.md](CONTRIBUTING.md): working on Almanac. `npm run dev` in `app/` shows the window in a browser with sample data; `npm run selftest` works the real app against a real model (point `ALMANAC_HOME` at a test folder first: it starts and deletes chats).
- [SECURITY.md](SECURITY.md): reporting a security problem.
- [DISCLAIMER.md](DISCLAIMER.md): what Almanac is and isn't responsible for.

## Disclaimer

Almanac's answers come from an AI model and can be wrong. They aren't medical, legal, financial, aviation or other professional advice: check anything important against its sources and with a qualified person. Packs are copies of other people's work as of their edition, and the assistant acts on your computer only as far as you allow. Almanac is provided as is, without warranty; see [DISCLAIMER.md](DISCLAIMER.md) and the [license](LICENSE).

## License

MIT; see [LICENSE](LICENSE). Packs keep their sources' licenses, shown in each pack and in [packs/README.md](packs/README.md). Third-party software and its licenses are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

Almanac's library search, citation checking and survival focus build on ideas from [survival-llm](https://github.com/anonnerdfrenzy/survival-llm) (MIT). The engine is [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT), and PDFs are read with [PDFium](https://pdfium.googlesource.com/pdfium/).
