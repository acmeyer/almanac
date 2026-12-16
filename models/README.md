# Models Almanac offers to download

`catalog.json` lists the models the app and `almanac models download` offer, built into Almanac when it's compiled. It's short on purpose: the few models that did best in Almanac's [evals](../evals/README.md), with the memory each needs. Any other GGUF model that llama.cpp runs can still be added from a file.

<!-- models-table:start -->
| Model | Maker | Download | Memory it needs | In Almanac's evals | Photos |
|---|---|---|---|---|---|
| [Qwen4 35B-A3B](https://huggingface.co/lmstudio-community/Qwen4-35B-A3B-GGUF) | Qwen | 37.0 GB | 64 GB | 73 of 74 eval answers passed; about 8 seconds per answer on an Apple M5 Pro | Yes |
| [Qwen3.6 35B-A3B](https://huggingface.co/lmstudio-community/Qwen3.6-35B-A3B-GGUF) | Qwen | 22.1 GB | 48 GB | 72 of 74 eval answers passed; about 5 seconds per answer on an Apple M5 Pro | Yes |
| [Inkling 2 Mini](https://huggingface.co/lmstudio-community/Inkling-2-Mini-GGUF) | Thinking Machines | 18.1 GB | 32 GB | 74 of 74 eval answers passed; about 28 seconds per answer on an Apple M5 Pro | Yes |
| [Qwen3.8 27B](https://huggingface.co/lmstudio-community/Qwen3.8-27B-GGUF) | Qwen | 17.7 GB | 32 GB | 74 of 74 eval answers passed; about 34 seconds per answer on an Apple M5 Pro | Yes |
| [Qwen3.5 9B](https://huggingface.co/lmstudio-community/Qwen3.5-9B-GGUF) | Qwen | 6.5 GB | 16 GB | 72 of 74 eval answers passed; about 8 seconds per answer on an Apple M5 Pro | Yes |
<!-- models-table:end -->

Photos: the model has a vision projector (`vision`), so it sees attached photos. The app shows this on each model, before and after it's downloaded.

## How a model is chosen for a computer

Each model lists the memory it needs, in GB as computers are sold: enough for the model file, its context and the rest of the computer. The app reads the computer's memory and suggests the first model in the list that fits, so the list goes from the best model to the smallest. Models that need more memory than the computer has are still offered, under their own heading.

## The fields

| Field | What it is |
|---|---|
| `id` | The name to download it by: `almanac models download qwen3.8-27b`. Lowercase, never changed. |
| `name`, `maker` | How the app shows it. |
| `description` | One or two sentences on what it's good at. |
| `license` | The model's license, as its makers give it. |
| `page` | Its page on Hugging Face. |
| `memory` | The memory it needs, in GB. |
| `evals` | Its result in Almanac's evals, in a few words. |
| `file.name`, `file.size`, `file.sha256` | The GGUF file, its size in bytes, and its SHA-256. |
| `file.url` | Where it's downloaded from, pinned to one commit of its repository (`/resolve/<commit>/<file>`), so the file can't change under the checksum. |
| `vision` | The model's vision projector (an `mmproj` file), which lets it see photos, with the same fields as `file` and from the same commit. |

A download goes into its own folder in the models folder (`models/<id>/<file>`), with the vision projector beside it. It picks up where a stopped one left off, and each file is checked against its `sha256` before Almanac uses it. The Download column counts both files. A model downloaded before its catalog entry had a vision projector shows **Add image support** in Settings, which downloads just the projector.

To add a model, see [CONTRIBUTING.md](../CONTRIBUTING.md#suggesting-a-model).

## Speech models

The `voice` list holds the speech models the app offers in Settings, under Voice: models that
write down what you say, and models that read answers aloud. They run in Almanac's own engine,
each in a small engine of its own that starts when it's first needed and stops after five
minutes unused. On a Mac with macOS 26 or later, Apple's own speech recognition writes down what
you say without any of these, and the computer's own voices can read answers without one.

<!-- voice-table:start -->
| Model | Maker | What it does | Download | Memory in use | Languages | In Almanac's evals |
|---|---|---|---|---|---|---|
| [Qwen3 ASR 0.6B](https://huggingface.co/ggml-org/Qwen3-ASR-0.6B-GGUF) | Qwen | Writes down what you say | 1.0 GB | 3.0 GB | 30 languages and 22 Chinese dialects | 2.1% of words wrong in read speech, 0.9% in spoken questions; writes down a minute of speech in about a second on an Apple M5 Pro |
| [Qwen3 ASR 1.7B](https://huggingface.co/ggml-org/Qwen3-ASR-1.7B-GGUF) | Qwen | Writes down what you say | 2.5 GB | 4.4 GB | 30 languages and 22 Chinese dialects | 1.8% of words wrong in read speech, 0.3% in spoken questions; writes down a minute of speech in about 2 seconds on an Apple M5 Pro |
| [Kokoro 82M](https://huggingface.co/ggml-org/Kokoro-82M-GGUF) | hexgrad | Reads answers aloud | 270 MB | 0.5 GB | English | Both listening models wrote down its speech with no words wrong; it reads 80 seconds aloud in 10 seconds on an Apple M5 Pro |
<!-- voice-table:end -->

Speech models are chosen by the speech checks in [the evals](../evals/README.md#speech-checks).
Their fields are a chat model's, except:

| Field | What it is |
|---|---|
| `task` | `listen`, for a model that writes down what's said, or `speak`, for one that reads text aloud. |
| `languages` | The languages it works in, in a few words. |
| `projector` | Its audio projector (an `mmproj` file), which lets it hear or speak, with the same fields as `file`. Always downloaded with it. |

They have no `memory` field: the table gives the memory each one's engine uses while it's loaded,
with the context Almanac gives it, enough for a five-minute recording. A download goes into
`voice/<id>/` in Almanac's folder. Settings also adds a speech model from files: a model and its
projector, which says whether the model listens or speaks.
