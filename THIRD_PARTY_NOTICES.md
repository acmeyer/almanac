# Third-party notices

Almanac's own code is under the MIT license ([LICENSE](LICENSE)). It ships with, and is built
from, software by others, each under its own license. This file highlights the main dependencies.
The licenses were read from each project's license files or package metadata at the
versions Almanac pins.

The content of packs isn't covered here or by Almanac's license. Every pack source has its own
license, given in its recipe (`packs/recipes/`), in `packs/catalog.json` and inside the pack, and
Almanac shows it. See [pack documentation](https://github.com/acmeyer/almanac/blob/main/packs/README.md).

## The engine: llama.cpp

The engine is llama.cpp's `llama-server`, built by `engine/build.sh` from the release pinned in
`engine/LLAMA_CPP` (tag v1.1.1, commit 1579b02545274244eb159d204218d8dfab37baf0). It ships
inside the app next to the main program. The distribution includes its MIT license
in `LLAMA_CPP_LICENSE.txt`. See `LLAMA_CPP_VENDOR_LICENSES.txt` for the bundled notices
for cpp-httplib, nlohmann/json, xxHash, rotate-bits and SHA-256.

- **llama.cpp and ggml**: MIT. Copyright (c) 2023-2026 The ggml authors.
  <https://github.com/ggml-org/llama.cpp>

llama.cpp keeps the libraries below in its `vendor/` folder. Those `llama-server` uses are
compiled into it. Almanac builds it without TLS (`LLAMA_OPENSSL=OFF`), so no TLS library is
included.

| Library | License | Copyright |
|---|---|---|
| cpp-httplib | MIT | Copyright (c) 2017 yhirose |
| nlohmann/json | MIT | Copyright (c) 2013-2025 Niels Lohmann |
| stb_image | MIT or public domain (Unlicense), either | Copyright (c) 2017 Sean Barrett |
| miniaudio | Public domain (Unlicense) or MIT No Attribution, either | Copyright 2026 David Reid |
| subprocess.h (sheredom) | Public domain (Unlicense) | |
| rotate-bits | MIT | Copyright (c) 2021 William Casarin |
| SHA-1 in C | Public domain | Steve Reid |
| SHA-256 | Public domain | Igor Pavlov |
| xxHash | BSD-2-Clause | Copyright (c) 2012-2021 Yann Collet |

## PDFium

Almanac reads PDFs with PDFium, from the prebuilt libraries at
<https://github.com/bblanchon/pdfium-binaries>, pinned in `engine/PDFIUM` (chromium/8179) and
checked against a SHA-256 by `engine/fetch-pdfium.sh`. The desktop app ships it: in its
Frameworks folder on macOS, and with its resources on Linux and Windows.

- **PDFium**: BSD-3-Clause, and Apache License 2.0. Copyright 2014 The PDFium Authors.
  <https://pdfium.googlesource.com/pdfium/>
- **pdfium-binaries** (the build scripts and packaging): MIT. Copyright 2014-2025 Benoit
  Blanchon.

PDFium is built with these libraries. Their full license texts are in the `licenses/` folder of
every pdfium-binaries download. Almanac includes those texts and the archive's own
license in `PDFIUM_LICENSES.txt`, alongside this file in the desktop resources and the CLI folder.

| Library | License |
|---|---|
| Abseil | Apache License 2.0 |
| Anti-Grain Geometry 2.3 | AGG license (permissive: copies must keep its copyright notice). Copyright (C) 2002-2005 Maxim Shemanarev |
| Dragonbox | Apache License 2.0 with LLVM Exceptions, or Boost Software License 1.0 |
| fast_float | MIT. Copyright (c) 2021 The fast_float authors |
| FreeType | The FreeType Project License |
| HarfBuzz | "Old MIT" license. Copyright © 2010-2022 Google, Inc. and others |
| Highway | Apache License 2.0 |
| ICU | Unicode License v3. Copyright © 2016-2025 Unicode, Inc. |
| Little CMS | MIT. Copyright (c) 1998-2026 Marti Maria Saguer |
| libjpeg-turbo | IJG License and BSD-3-Clause (its SIMD code: zlib License) |
| libpng | PNG Reference Library License version 2 |
| LLVM libc | Apache License 2.0 with LLVM Exceptions |
| OpenJPEG | BSD-2-Clause |
| simdutf | MIT. Copyright 2021 The simdutf authors |
| zlib | zlib License. Copyright (C) 1995-2026 Jean-loup Gailly and Mark Adler |

## Rust crates

The `almanac` command, `almanac-eval` and the desktop app are built from Rust crates listed in
`Cargo.lock`. Nearly all are under MIT, Apache 2.0, or a choice of the two. `cargo metadata`
gives each one's license. These are worth naming, for what they bring in or for their license:

| Crate | What for | License |
|---|---|---|
| tauri, wry, tao | The desktop app's window | Apache-2.0 OR MIT (tao: Apache-2.0) |
| tauri-plugin-updater, minisign-verify | The desktop app's updates, and checking their signatures | Apache-2.0 OR MIT; minisign-verify: MIT |
| tauri-plugin-notification, notify-rust, tauri-winrt-notification, zbus | The desktop app's notifications on Windows and Linux | Apache-2.0 OR MIT; zbus: MIT |
| objc2, block2, objc2-user-notifications | The desktop app's notifications on a Mac | MIT; objc2-user-notifications: Zlib OR Apache-2.0 OR MIT |
| rusqlite, libsqlite3-sys | Library indexes; bundles SQLite 3.55.0 | MIT; SQLite itself is public domain |
| zstd, zstd-safe, zstd-sys | Pack compression; bundles Zstandard | BSD-3-Clause (zstd-sys: BSD-3-Clause AND BSD-2-Clause) |
| pdfium-render | Calls PDFium | MIT OR Apache-2.0 |
| html2text | Turns web pages into text for packs | MIT |
| cssparser, selectors | CSS selectors for what pack recipes drop | MPL-2.0 |
| reqwest, rustls | Downloading packs, their sources and updates | MIT OR Apache-2.0; rustls: Apache-2.0 OR ISC OR MIT |
| aws-lc-rs, aws-lc-sys | TLS cryptography for those downloads; bundles AWS-LC | ISC AND Apache-2.0, with code from BoringSSL and OpenSSL under their own licenses (see its LICENSE) |
| webpki-root-certs | Root certificates for TLS | CDLA-Permissive-2.0 |
| landlock | The Linux sandbox's file rules | MIT OR Apache-2.0 |
| seccompiler | The Linux sandbox's network filter | Apache-2.0 OR BSD-3-Clause |
| zip, with bzip2 and libbz2-rs-sys | Reading EPUB and Word files | zip: MIT; bzip2: MIT OR Apache-2.0; libbz2-rs-sys: bzip2-1.0.6 |
| lzma-rust2 | Reading ZIM archives' xz clusters | Apache-2.0 |
| ICU4X crates (icu_*, zerovec and others) | Unicode handling for web addresses | Unicode-3.0 |
| tokio, clap, rustyline, serde, regex | Runtime, command line, data, patterns | MIT, or MIT OR Apache-2.0 |

## JavaScript packages

The desktop app's window is built from these npm packages (versions in `app/package-lock.json`).
Only these are bundled into the app; the build tools (Vite, TypeScript, the Tauri CLI) aren't.

| Package | License |
|---|---|
| preact | MIT |
| @preact/signals, @preact/signals-core | MIT |
| marked | MIT |
| dompurify | MPL-2.0 OR Apache-2.0 |
| @tauri-apps/api, @tauri-apps/plugin-dialog, @tauri-apps/plugin-opener | Apache-2.0 OR MIT |

## Fonts and images

The app and the website ship one typeface, **Figtree**: SIL Open Font License 1.1. Copyright
2022 The Figtree Project Authors. <https://github.com/erikdkennedy/figtree>, at commit
032dfa7fe219ef3a02890d6d3add84eacc9aebfe: the variable WOFF2 files, upright and italic, in
`app/src/fonts/` and `site/fonts/`, each next to the license as `Figtree-OFL.txt`. Code is set in
the system's monospace font.

The app's icon (`app/assets/icon.svg`, and the PNG,
ICNS and ICO files made from it) and the line icons in `app/src/ui/icons.tsx` are Almanac's own,
under its MIT license.

## Ideas

Almanac's library search, passage splitting and citation checking follow
[survival-llm](https://github.com/anonnerdfrenzy/survival-llm): MIT, Copyright (c) 2026 Ronny
Fernandez.
