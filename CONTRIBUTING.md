# Contributing

Thanks for helping. This file says how to help, how to build Almanac and run its checks, and
how to send a change, add a pack or suggest a model. [DESIGN.md](DESIGN.md) explains how it's
built and what's planned.

## Ways to help

- **Report a problem.** [Open an issue](https://github.com/acmeyer/almanac/issues): what you
  did, what happened and what you expected, with your platform and `almanac --version`. For a
  wrong or unsafe answer, give the question, the model, and the sources it cited. Leave out
  anything personal: a made-up example that shows the problem is best.
- **Suggest a source.** Open an issue with the source, where to download it, and its license.
  Only sources that allow copies to be passed on can go in a pack.
- **Add a pack**, from a recipe: see [Adding a pack](#adding-a-pack).
- **Suggest a model**, with eval results: see [Suggesting a model](#suggesting-a-model).
- **Add eval cases.** A question Almanac gets wrong makes a good one: see
  [evals/README.md](evals/README.md).
- **Fix a bug or build a feature.** A bug fix can go straight to a pull request. For a feature
  or a larger change, open an issue first, so the idea and its design can be agreed before you
  spend time on it.
- **Improve the docs.** Corrections and clearer wording are welcome in a pull request.

Security problems go to [SECURITY.md](SECURITY.md), privately, not to a public issue.

## Sending a change

1. Fork the repository and make a branch from `main`.
2. Make the change, with tests for what it does. Keep the docs that describe it current:
   `README.md`, `DESIGN.md`, `packs/README.md`, `evals/README.md` and `models/README.md` say
   what Almanac does now, so a change that alters what they say updates them too.
3. Run the [checks](#checks).
4. Open a pull request that says what changed and why. Include a screenshot for a change to
   the window, and the eval report for a change to the system prompt, the agent or the
   citation check. CI runs on every pull request.

Keep a pull request to one change: a fix and an unrelated cleanup are easier to review apart.

## Building

You need Rust (stable), CMake and Git, plus Xcode on macOS (for Metal). On Linux and Windows
the engine builds with Vulkan; `ALMANAC_VULKAN=OFF engine/build.sh` builds it for the CPU only.

```sh
engine/build.sh          # builds llama.cpp's llama-server and fetches PDFium into engine/bin/
cargo build              # builds almanac and almanac-eval into target/debug/
```

`engine/build.sh --clean` starts again from a fresh llama.cpp checkout. `engine/fetch-pdfium.sh`
fetches PDFium alone, which is all the tests need. On an Apple Silicon Mac,
`engine/build.sh --target x86_64-apple-darwin` builds the engine for Intel Macs, as the release
does. It replaces `engine/bin/libpdfium.dylib` with the Intel build, so run `engine/fetch-pdfium.sh`
again before working on the Apple Silicon app.

The desktop app also needs Node.js, and on Linux WebKitGTK and a few libraries:
`libwebkit2gtk-4.1-dev libxdo-dev libssl-dev librsvg2-dev`.

```sh
cd app
npm ci
npm run tauri dev        # runs the app
npm run dev              # the window in a browser, with sample data instead of a model
npm run selftest         # works the real window against the real model, printing each check
```

On a Mac, `node scripts/apple-speech.mjs` builds the small Swift helper that lets the app use
Apple's speech recognition, into `engine/bin/`; it needs Xcode 26 or later (the macOS 26 SDK).
Without it, a development build uses a downloaded speech model instead. `npm run bundle` builds it
for you.

`npm run selftest` requires a separate `ALMANAC_HOME` with a tool-capable model and
a library of the sample files from `evals/docs`. Start with a fresh disposable folder.
Copy only the test models and sample libraries into it. The launcher refuses an existing
`settings.toml` or a nonempty `chats/` folder. Each run creates settings, changes memory
and starts and deletes chats, so use a fresh test workspace for each run.
Set the path in the same shell before running the command. For example, use
`export ALMANAC_HOME="$HOME/Almanac-test"` on macOS or Linux, or
`$env:ALMANAC_HOME = "$HOME\Almanac-test"` in PowerShell.

`node --test scripts/selftest.test.mjs` from `app/` checks the launcher and approval
rules without a model (Node.js 24 or later).

## Checks

Before you send a change, run:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets   # no warnings
cargo test --workspace
cd app && npm run check                  # when you change the window (app/src)
```

`--workspace` includes the desktop app, which needs an engine to bundle:
`engine/bin/llama-server-<target triple>` (`.exe` on Windows), and PDFium:
`engine/bin/libpdfium.dylib`, `libpdfium.so` or `pdfium.dll`. `engine/build.sh` makes both, and
`engine/fetch-pdfium.sh` the second, along with `engine/bin/PDFIUM_LICENSES.txt`.
**Run `engine/fetch-pdfium.sh` again if your checkout has PDFium but lacks that license file.**
The desktop build, development window and workspace checks need both files. For checks alone,
you can use an empty file in place of the engine, as CI does.

`npm run bundle` in `app/` builds the installable app. It adds `tauri.bundle.conf.json`, which builds
the `almanac` command first (`app/scripts/cli.mjs`) and bundles it beside the engine. Other builds
leave it out: Tauri copies each bundled program into `target/<profile>/` under its plain name, so
bundling it there would put an old copy over the `almanac` cargo just built. On a Mac it adds
`tauri.bundle.macos.conf.json` too, which builds and bundles `apple-speech`
(`app/scripts/apple-speech.mjs`). A release passes the same configs to `tauri build`.

Some tests skip themselves when what they need is missing: the PDF tests without PDFium
(`engine/fetch-pdfium.sh`), and on Linux the sandbox tests unless `ALMANAC_SANDBOX_HELPER` is set
to `target/debug/almanac` (build it first).

CI (`.github/workflows/ci.yml`) runs on Linux and Windows: formatting, `cargo build --locked`,
`cargo test --locked` with PDFium, and a debug build of the desktop app's installer (a `.deb` on
Linux, NSIS on Windows), checked for PDFium. macOS is built and tested locally.

### OneDrive on Windows

Windows CI uses a temporary local Cloud Files provider to test editing an online-only
file, overwriting a pinned file and undoing both changes. It also checks that a failed
download leaves the original intact. It runs without a OneDrive account.

For a separate check with the OneDrive client, sign in, enable Files On-Demand and point
`ALMANAC_TEST_ONEDRIVE` at an existing OneDrive test folder. Run in PowerShell from the
repository root.

```powershell
$env:ALMANAC_TEST_ONEDRIVE = $env:OneDrive
cargo test --locked -p almanac-core --test windows_cloud_files live_onedrive -- --ignored --nocapture
```

This uploads synthetic text files in new temporary subfolders. The test waits for OneDrive
to report each change and Undo in sync, then removes the subfolders. OneDrive may retain
versions or deleted items. Use a test account or folder where that is OK.

If you change the system prompt, the agent or the citation check, run the evals with a model
and compare the report with the latest one in `evals/results/`. See
[evals/README.md](evals/README.md).

## Conventions

- **Formatting**: `rustfmt.toml` sets lines of up to 120 characters and
  `use_small_heuristics = "Max"`. Run `cargo fmt --all`.
- **Lints**: clippy with no warnings. TypeScript is strict, with unused locals and parameters
  as errors (`app/tsconfig.json`).
- **Dependencies**: `Cargo.lock` and `app/package-lock.json` are committed, CI builds with
  `--locked`, and npm packages are pinned to exact versions.
- **Writing**: messages, help text, the window's text, docs and comments use plain words and
  short sentences, and say what happens rather than how it's implemented. Read some of the
  existing ones before writing new ones.
- **Commits**: a summary line that says what changed, then a body that says why.
- **Nothing personal**: no names, paths, keys or documents of your own in code, tests or
  examples. Test data is made up, like the household binder in `evals/docs/`.

## Adding a pack

A pack is built from a recipe in `packs/recipes/`. [packs/README.md](packs/README.md) describes
every field and what's left out of packs and why.

1. Find sources that may be passed on: public domain, or an open license that allows copies.
   A source that may only be read, or that asks to be asked first, doesn't go in. Note each
   source's license, and mark `noncommercial = true` where it applies.
2. Write `packs/recipes/<slug>.toml`, with each download pinned by its SHA-256.
3. Work out the filters with `almanac pack inspect FILE.zim`, and `--page PATH` to see one page
   as the pack would have it.
4. Try it with `almanac pack build packs/recipes/<slug>.toml --limit 50 --out DIR`, then build
   it whole.
5. Add search checks for it to `evals/packs.toml`, at least one for each source a search could
   miss, and run `almanac-eval --packs DIR`.
6. Add the pack to the table in `packs/README.md`, with its document count and sizes.

Publishing a pack (`almanac pack release`, the GitHub release and `packs/catalog.json`) is done
by the maintainer. A pack only you or your group need can still be built and shared on its own,
as far as its sources' licenses allow: see the README's
[Make your own packs](README.md#make-your-own-packs). The app and the CLI download packs from the catalog they were built with, so a
new pack reaches people with the next release.

## Suggesting a model

The models Almanac offers to download are listed in `models/catalog.json`;
[models/README.md](models/README.md) describes the fields and how a model gets in. In short: a
model joins the list when it does better in the evals than one already there, at the same
amount of memory or less.

1. Run the evals on it and on the listed models it would replace, on the same computer:
   `almanac-eval -m NEW.gguf -m OLD.gguf`.
2. Add it to `models/catalog.json`: its file pinned to a commit of its Hugging Face repository
   (`/resolve/<commit>/<file>`), with its size and SHA-256, the memory it needs, and its eval
   result.
3. Put the eval report in `evals/results/` and the result in the table in `models/README.md`.

## The window's screenshots

The README's and the website's pictures of the window are taken from `npm run dev`, with the
sample data in `app/src/mock.ts`, by `site/shoot.mjs`. Take them again when the window changes;
[site/README.md](site/README.md) says how.

## Releasing

Before making the repository public or publishing an app release, work through the
[release checklist](docs/release-checklist.md).

The app's version is the workspace's, in `Cargo.toml`. To release:

1. Set the new version in `Cargo.toml` (and `Cargo.lock`, with `cargo build`), and commit it.
2. Tag the commit with an annotated tag whose message is the release notes, and push the tag:
   `git tag -a v0.2.0 -m "What's new: …" && git push origin v0.2.0`.
3. `.github/workflows/release.yml` builds the app, with the CLI inside, on macOS, Windows and Linux, signs
   the update files, writes `latest.json` and `SHA256SUMS.txt`, and makes a **draft** release.
4. Download and try the files, then publish the draft. Once it's published, the app's update
   check and the website's download links find it.

Before tagging, create a `release` environment in GitHub Actions. Allow deployments only from
`v*` tags and restrict who can create, change or delete those tags with a tag ruleset.
Keep signing credentials out of the `dry-run` environment. Move both signing secrets out of
repository and organization scope for this repository and into `release`. Workflow conditions
alone cannot protect a repository secret from another workflow.

The update files are signed with Almanac's release key, kept as the environment secrets
`TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD`; its public half is
`plugins.updater.pubkey` in `app/src-tauri/tauri.conf.json`. Keep a backup of the private key
outside the repository: if it's lost, installed copies can't be updated again, and everyone has
to download the next version by hand. A tag build stops if the secret is missing.

The Mac apps are signed with a Developer ID and notarized by Apple, so macOS opens them after a
single confirmation. That takes five more secrets in `release`:

| Secret | What it is |
|---|---|
| `APPLE_CERTIFICATE` | The **Developer ID Application** certificate with its private key and Apple's Developer ID G2 intermediate, as a base64 `.p12` |
| `APPLE_CERTIFICATE_PASSWORD` | The `.p12`'s password |
| `APPLE_API_KEY` | The key ID of an App Store Connect API team key with Developer access, for notarization |
| `APPLE_API_ISSUER` | That key's issuer ID |
| `APPLE_API_KEY_P8` | The key's `.p8` file, as text |

Only the developer team's Account Holder can create a Developer ID certificate. The release
workflow imports it into a keychain made for the run; Tauri signs the app, the helpers inside it
and PDFium with the hardened runtime and `app/src-tauri/Entitlements.plist`, notarizes the app
and staples Apple's ticket to it, and the workflow then signs, notarizes and staples the disk
image and checks that Gatekeeper accepts the app. A tag build stops if any of the five is
missing. Dry runs and local builds sign ad hoc. The certificate expires (the current one on
2028-01-16): apps signed and notarized before then keep opening after it does, but the next
release needs a new certificate, made the same way, in `APPLE_CERTIFICATE`.

Running the workflow by hand (Actions, Release, Run workflow) is a dry run: it builds everything
with a throwaway key and keeps the files as workflow artifacts, without making a release.

Install `minisign` to run `latest_json.py --all` or `--verify` locally. The manual build verifies
each platform with its temporary public key before the workflow finishes.

To try the updater locally, build two versions of the app signed with a test key
(`npx tauri signer generate`), serve a `latest.json` for the newer one
(`.github/scripts/latest_json.py`) on localhost, point the older one's `plugins.updater` at it
with `--config`, and build it with `VITE_SELFTEST_UPDATE=1`: it checks, installs the update and
restarts. Set the variable for the entire Tauri build so the window and Rust backend both
enable test reporting. Run the test build from a terminal with a test `ALMANAC_HOME`.
Normal release builds omit the reporting command.

## Updating the engine or PDFium

- **llama.cpp**: change both lines of `engine/LLAMA_CPP` (the tag and its commit), then run
  `engine/build.sh --clean`. Check `engine/LLAMA_CPP_LICENSE.txt` against the new checkout's `LICENSE`.
  Refresh `engine/LLAMA_CPP_VENDOR_LICENSES.txt` from the paths in its headings and check for
  new dependencies.
- **PDFium**: `engine/PDFIUM` must match the `pdfium_*` feature of the `pdfium-render` crate.
  Change the tag and every platform's SHA-256 together. Fetch PDFium again to regenerate
  `engine/bin/PDFIUM_LICENSES.txt` from the verified download.

Update [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) when a bundled library or a notable
dependency changes.

## Security

Report security problems privately, as [SECURITY.md](SECURITY.md) says, not in a public issue.

## License

Almanac is under the MIT license. Contributions are accepted under the same license.
