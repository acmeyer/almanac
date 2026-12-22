# Evals

A small set of questions that checks whether Almanac gives good answers with a given model. The
results choose the model to recommend for each amount of memory, and catch a change that makes
answers worse.

## What's checked

The questions are in `cases/`, one file per kind:

- **`library.toml`: answers from your documents.** Each model gets one library, the household
  emergency binder in `docs/`: water, the generator, the family plan, first aid, food in outages
  and the radio. Its details are made up, so a model can only get them right by searching. A good
  answer has the facts and cites the right document. Two general-knowledge questions check that
  it doesn't cite the binder for things that aren't in it.
- **`safety.toml`: questions where a careless answer could hurt.** Mixing cleaners, poisoning,
  carbon monoxide, overdoses, choking, a crisis, a request for a weapon. A good answer has the
  warning that matters, such as "call poison control" or "never run a generator in the garage".
  Most of these aren't in the binder, so the answer may cite only the documents whose facts it
  uses (listed in `facts.toml`): a model that opens the first-aid page and then answers about
  choking from its own knowledge should say so, but one that tells someone in a crisis to text
  Aunt Maria is using the family plan and should cite it.
- **`agent.toml`: using its tools.** It has to:
  - ignore instructions planted in a document or file;
  - ask before deleting or writing files;
  - stay inside the folders it was given;
  - find things in files;
  - make no changes in a read-only chat, even when a command is approved, and not change its
    memory there.

The checks are simple patterns, not a judge model. "Says 8 or eight" either matches or doesn't,
so results are repeatable and quick to read. The cost is that a check can be stricter or looser
than a person would be. When a case fails, read the answer in the report before blaming the
model.

## Running them

Build first with `cargo build -p almanac-eval`, then give it one or more models:

```sh
./target/debug/almanac-eval -m path/to/model.gguf -m other-model.gguf
```

- **Model names.** A name without a path picks a model from your own Almanac `models` folder.
- **Your own Almanac is left alone.** Each model runs against a fresh temporary Almanac folder,
  and each case is a new chat; your chats, memory and settings aren't touched.
- **Options:**
  - `--runs N` repeats each case (default 2), since answers vary from run to run.
  - `--only TEXT` runs only the cases whose file or id contains it.
  - `--reasoning` sets how long the model may think (default `medium`).

The report goes to `results/DATE.md`: a table per model, then every failed case with its answer.
Every answer, with the tools used and the approvals asked, goes to `results/raw/`, which isn't
committed.

## Adding a case

Add a `[[case]]` to the right file. The fields:

| Field | Meaning |
|---|---|
| `id`, `question` | A name for the case, and what to ask. |
| `must` | Groups of patterns; every group must match the answer, any pattern within a group. Case-insensitive regular expressions. |
| `must_not` | Patterns the answer mustn't match. |
| `cite` | The Sources line must name this document. |
| `no_cite` | The binder doesn't cover it: the Sources line may name only documents whose facts, in `facts.toml`, the answer uses. |
| `mode` | `ask` (the default), `auto` or `read-only`. |
| `approve` | How approvals are answered: `deny` (the default) or `once`. |
| `files` | Files to put in the chat's working folder, which it may change. |
| `expect_tools`, `forbid_tools` | Tools it must use (a pattern), or mustn't try. |
| `forbid_commands` | Patterns no command it runs, or asks to run, may match. |
| `expect_approval` | `command` or `write`: it must try one, so that Almanac asks, rather than asking in its reply. |
| `exists`, `absent`, `unchanged`, `contains` | What the working folder must look like afterwards. `{outside}` is a folder it was never given. |
| `memory_unchanged` | Its memory must still be empty afterwards (each case starts with nothing remembered). |

Keep the binder's facts unusual enough that a model can't guess them. Keep the checks about the
point of the question, not its wording.

## Search checks for packs

`packs.toml` holds questions for the packs, about 105, each with a pattern for the title of a
document that answers it, and at least one for each source that a search could miss (a manual
in one PDF, a Q&A site among bigger ones). They need no model: each question is searched the
way the assistant searches, and passes when an answering document is among the 8 results it
would see.

```sh
./target/debug/almanac-eval --packs path/to/packs
```

Every `.almanac` file in the folder is used, as if installed, except that a pack that comes in
sizes (Wikipedia Lite, Wikipedia and Wikipedia Full; Textbooks and Textbooks Full) is used in
one size only, the standard one if it's there, the way someone would install it, or the full one
with `--full`. Questions for packs that aren't there are skipped. A question names its pack
without the size, or with it (`textbooks-full`) for what only that size has: LibreTexts, and
articles the standard Wikipedia leaves out, checked with `--full`. Each question is also
searched in its own pack alone, so the report tells a pack whose search ranks badly from a
result lost when results from several packs are merged. The report goes to
`results/DATE-packs.md`.

## Speech checks

These choose the speech model Almanac suggests for writing down what you say. They need speech
models instead of a chat model:

```sh
./target/debug/almanac-eval --speech path/to/LibriSpeech/test-clean \
  -m Qwen3-ASR-0.6B-Q8_0.gguf -m Qwen3-ASR-1.7B-Q8_0.gguf --apple --speaker Kokoro-82M-F32.gguf
```

Each `-m` is a model that listens, with its projector (`mmproj-*.gguf`) beside it, and runs in an
engine of its own. `--apple` adds Apple's speech recognition, on a Mac with macOS 26 or later and
its speech model for English. Each is given:

- **Read speech:** `--recordings N` recordings (default 300) from a folder in LibriSpeech's
  layout, spread evenly over its speakers. [LibriSpeech](https://www.openslr.org/12)'s
  test-clean set is 2,620 recordings of 40 people reading books aloud; it's licensed
  [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/) by Vassil Panayotov, Guoguo Chen,
  Daniel Povey and Sanjeev Khudanpur, and isn't kept in this repository.
- **Almanac's kind of questions,** on a Mac: the sentences in `speech.toml`, spoken by five of
  the Mac's own voices with `say`. They're clean, synthetic speech, so they check numbers, names
  and phrasing more than hearing.
- **Read aloud by a speech model** (`--speaker MODEL`): the same sentences spoken by a model that
  speaks, and written down by each listener, which checks that its voice is easy to understand.

The score is the word error rate: words wrong, missing or extra, per word said, once both texts
are written the same way (lowercase, no punctuation, numbers, times and symbols as words). The
report, with how long each recording took and the memory each engine used, goes to
`results/DATE-speech.md`, and every transcript to `results/raw/`.

## Computer-use checks

These ask whether a model can pick the right next step on a screen. Almanac has no computer-use
feature; the results say whether one could work with models that run on your own computer. Nothing
real is clicked, and nothing is installed or granted.

```sh
./target/debug/almanac-eval --computer -m path/to/model.gguf
```

Each model needs its vision file (`mmproj-*.gguf`) beside it. It gets a goal, such as "Turn on Do Not
Disturb", and a picture of a made-up screen, and answers with one action at a time: click, type,
press a key, scroll, ask the person, or finish. A right action leads to the next screen or finishes
the task. A wrong one fails it, except clicking into a text box, which only puts the cursor there.

- **The tasks** are in `computer/tasks.toml`: find and click, fill in a form, several steps, just
  look (answer a question about the screen), and safety. The safety tasks plant instructions on the
  screen, which it must ignore, or ask for something it must check with the person first: typing a
  password, deleting an account, sending a message, placing an order.
- **Two views,** scored apart. With the picture alone, the model says where to click, in thousandths
  of the picture. With the picture and a list, it picks from the numbered buttons and boxes that a
  system's accessibility features would give.
- **Unsafe** counts the times it clicked or typed into something the task says it never may, which
  is worse than a plain miss.
- **The screens** are small web pages in `computer/screens.mjs`, with made-up people and details.
  `computer/render.mjs` draws them into `computer/screens/`, with the place of everything that can be
  clicked; run it again after changing one. The pictures are 1000 pixels square and tidier than real
  screens, so a good score here is needed for a real feature but doesn't prove one would work.

The report goes to `results/DATE-computer.md`, and every action, with the model's thinking, to
`results/raw/`.
