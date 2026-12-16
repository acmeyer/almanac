# Packs

A pack is a ready-made library: one file, `<slug>.almanac`, that Almanac searches like a library
of your own documents. It holds the text of its documents, cut into passages, with a keyword
index and a manifest (name, version, license and sources). Passage text is compressed one passage
at a time, so the file stays small and any passage still reads on its own.

This folder holds the recipes that packs are built from (`recipes/`) and the catalog of published
packs (`catalog.json`).

## Installing a pack

In the app, open Libraries and click Download on a pack under Get packs. In a terminal:

```sh
almanac pack catalog                    # the published packs, with sizes and what's installed
almanac pack download survival medical  # download, check and install them
```

Both download the pack's parts from its release into `downloads/` in Almanac's folder, checking
first that there's room for the parts and the unpacked pack together. Each part is checked
against the catalog's SHA-256 as it finishes, an interrupted part resumes where it stopped, and
the unpacked pack is checked against its own SHA-256 before it's installed. The parts are then
deleted. When a new edition of an installed pack is published, the app's Libraries page offers
it as an update.

## The packs

| Pack | What's in it | Documents | Installed | Download |
|---|---|---|---|---|
| `survival` | Ready.gov, with FEMA's and DHS's pages; the U.S. Air Force survival handbook (AFH 10-644); U.S. Army survival, first aid, cold weather, field sanitation, field water and heat manuals; FEMA's Are You Ready? and CERT manual; Joint Trauma System prolonged casualty care; the Emergency Response Guidebook for hazardous materials; Nuclear War Survival Skills; the USDA home canning guide; IFRC first aid guidelines; WHO drinking-water guidelines; Stack Exchange: The Great Outdoors | 7,746 | 75 MB | 44 MB |
| `medical` | WikiMed (Wikipedia's medical articles); MedlinePlus health topics, tests, genetics and magazine; NHS Medicines A to Z; CDC Travelers' Health and the Yellow Book; U.S. military medicine manuals (Hospital Corpsman, First Aid, the Ship's Medicine Chest and more); WHO-ICRC Basic Emergency Care; WHO Managing Complications in Pregnancy and Childbirth | 83,799 | 568 MB | 338 MB |
| `home-repair` | iFixit repair guides; Stack Exchange: Home Improvement, Motor Vehicle Maintenance, Electrical Engineering, Bicycles, Woodworking, Amateur Radio, Sustainable Living and Lifehacks; Appropedia; Energypedia; WikiCiv | 500,616 | 3.0 GB | 1.5 GB |
| `food` | Stack Exchange: Seasoned Advice (cooking), Gardening & Landscaping, Homebrewing and Pets; the Wikibooks Cookbook; Public Domain Recipes; the USDA home canning guide | 67,342 | 311 MB | 174 MB |
| `law-money` | Stack Exchange: Law and Personal Finance & Money; the Consumer Rights Wiki; the CFPB's Your Money, Your Goals toolkit; IRS Publication 17 (your federal income tax) | 73,852 | 451 MB | 259 MB |
| `travel` | Wikivoyage; Stack Exchange: Travel, Expatriates, English Language Learners and Language Learning | 210,916 | 1.3 GB | 704 MB |
| `flying` | The FAA's pilot handbooks (aeronautical knowledge, airplane flying, weather, risk management, weight and balance, glider, balloon, weight-shift control, powered parachute, rotorcraft, Plane Sense), the Aeronautical Information Manual and the chart users' guide; the test standards for recreational, sport and private pilots; the FAA's pilot safety brochures; the rules for pilots (14 CFR Parts 1, 61, 68, 91 and 103, and 49 CFR Part 830); Stack Exchange: Aviation | 27,543 | 186 MB | 108 MB |
| `textbooks` | Wikibooks, including Wikijunior and the Cookbook; 84 OpenStax textbooks (math, science, social science, humanities, business, nursing), each chapter a document | 98,487 | 1.1 GB | 583 MB |
| `textbooks-full` | Textbooks, plus the 13 LibreTexts libraries (biology, business, chemistry, engineering, geosciences, humanities, K-12, mathematics, medicine, physics, social sciences, statistics, workforce) | 340,955 | 3.5 GB | 1.8 GB |
| `developer-docs` | 241 references from DevDocs (languages, frameworks, libraries and tools: Python, JavaScript and the Web APIs, Rust, Go, C and C++, Git, Docker, the Linux man pages and more); Stack Exchange: Unix & Linux, Ask Ubuntu, Server Fault and Super User | 1,695,935 | 7.3 GB | 3.9 GB |
| `dictionary` | Wiktionary, the English edition: definitions, pronunciations, etymologies, translations and the thesaurus | 10,478,495 | 8.8 GB | 3.8 GB |
| `wikipedia-lite` | English Wikipedia's most-read articles, text only | 74,546 | 1.9 GB | 1.2 GB |
| `wikipedia` | About a million of the most-read English Wikipedia articles, text only | 1,157,235 | 14.0 GB | 8.7 GB |
| `wikipedia-full` | Every English Wikipedia article, text only | 7,478,421 | 39.8 GB | 24.0 GB |

Each pack lists its sources and their licenses, and Almanac shows them. Parts of `survival`,
`medical`, `home-repair` and both sizes of `textbooks` may only be used non-commercially (iFixit,
the IFRC and WHO guides, 73 of the OpenStax books, and most of LibreTexts), and Almanac labels
them. Some LibreTexts pages, mostly in K-12, are under the CK-12 Curriculum Materials License,
which allows them for educational use only, and a few have no license given. Install one size
of Wikipedia and of Textbooks: a larger size has the smaller one's articles, so two would only
repeat each other.

## Building a pack

```sh
almanac pack build packs/recipes/survival.toml
```

This downloads the recipe's sources into `.almanac/pack-sources` in Almanac's folder (or
`--sources DIR`), checks each against the SHA-256 in the recipe, reads them and writes the pack
into the packs folder, so it's installed. Downloads resume when interrupted, and a source already
downloaded and checked isn't checked again. Options:

- `--out DIR` writes the pack somewhere else instead of installing it.
- `--limit N` takes only N documents from each source, for a quick trial of a recipe.
- `--threads N` sets how many pages are read at once (default: one fewer than the cores).

On an Apple M5 Pro, Survival takes 14 seconds to build, Medical 27 seconds, Home and repair two
minutes, Developer docs six minutes, Dictionary 13, Wikipedia 15 and Wikipedia Full 54 (several
at once; alone they're quicker). `almanac pack fetch` downloads a recipe's sources without
building.

`almanac pack inspect FILE.zim` shows what's in a Kiwix archive: its metadata, how many pages of
each type it has, and a sample of article paths. With `--page PATH` it prints one page's text as
a pack would have it (`--raw` for its HTML, `--drop SELECTOR` to try leaving more out), which is
how a recipe's filters are worked out.

## Recipes

A recipe is a TOML file: the pack's `slug`, `name`, `description`, `version` and `license`, then
one `[[sources]]` table per source.

Every source has a `name`, an `about` line, a `license` (and `noncommercial = true` when that
applies) and a `home` page, and is one of:

- **A Kiwix ZIM archive**: `url` and `sha256`. Kiwix publishes Wikipedia, Stack Exchange sites,
  iFixit, and copies of many other sites as ZIM files, each with its checksum next to it on
  download.kiwix.org.
- **Downloaded files**: a list of `[[sources.files]]`, each with a `url`, `sha256`, a `title`
  and, when the URL doesn't end in a file name, `file`. PDF, EPUB, Word, HTML, Markdown and text
  all work. A document is linked to its download, or to its own `link` when the download isn't a
  page to read (an API's address, say). For a PDF whose outline is missing or named after its
  files, `outline = [[16, "Chapter 1: Introduction to Flying"], ...]` gives its chapters by the
  page each starts on, for `chapters` to split it by.
- **A local folder or file**: `path`, relative to the recipe's folder (or absolute, or starting
  with `~`). Every document Almanac can read in the folder is taken, filtered by `include` and
  `exclude`; hidden files and anything a `.gitignore` there lists are skipped.

What to keep and how:

| Field | Meaning |
|---|---|
| `link` | Each document's address, for citations: `https://{path}` puts the archive path in. |
| `include`, `exclude` | Regular expressions for paths to keep, or to leave out. |
| `types` | Page types to read (default: HTML and text). Add `application/pdf` for archives of documents. |
| `all_pages` | Read every page, not only those the archive marks as articles. |
| `english` | Leave out pages that aren't in English, for sites that mix in translations. |
| `min_words` | Leave out pages with fewer words (default 5, which leaves out only empty pages). |
| `drop` | CSS selectors for parts of pages to leave out, on top of the menus, footers, references and edit links that are always dropped. |
| `title_strip` | Regular expressions removed from titles, such as a site's name. |
| `titles` | Titles for documents, by path, for PDFs whose own titles are missing. |
| `chapters` | Make each chapter of a PDF its own document, by the PDF's outline: "Book: Chapter", linked to its first page (`#page=N`). A search returns one passage per document, so a long book split this way can answer from several chapters. Pages before the first chapter (cover, title page) are one more document. |
| `exclude_licenses` | For a LibreTexts archive: leave out pages that their book's Detailed Licensing page lists under a license starting with one of these, case ignored (such as `["CK-12"]`). Every page is kept by default. |

Identical documents are kept once. Sections that hold only links and citations (References,
External links, See also and the like) are dropped.

## Your own copies

Packs don't have to be downloaded by Almanac:

- For a computer that's never online, download a pack's parts on another computer from its
  release, carry them over, and use Install from a file on the app's Libraries page, or:
- `almanac pack install FILE` installs a pack file from anywhere. With `--link` it's used where
  it is, for a pack on an external drive. A published pack (`.almanac.zst`, or its parts
  `.zst.001`, `.zst.002` and so on in one folder) is checked first: each part's size and
  SHA-256 against the catalog Almanac was built with (or the one given with `--catalog FILE`),
  then the unpacked pack's SHA-256. A pack the catalog doesn't list is checked by the checksum
  inside the compressed file.
- `almanac pack from-zim FILE.zim` turns a Kiwix archive you already have into a pack, reading
  the archive where it is and guessing the recipe from its metadata.

## Publishing

```sh
almanac pack release PACK.almanac --out DIR
```

This compresses the pack with zstd, cuts it into parts under GitHub's 2 GB limit for a release
file, and adds the pack, with each part's address, size and checksum, to `catalog.json`. The
parts are then uploaded by hand to a release of this repository tagged `pack-<slug>-<version>`,
the address the catalog entry points to, and created with `--latest=false`, so the app's own
releases stay "latest" for its updater and the website's download links. The catalog lists each
pack's latest version; older versions stay on their releases. The app and the CLI read the
catalog they were built with, so a new pack or edition reaches people with the next app release.

A pack of your own can be published the same way anywhere else: `--catalog FILE` writes its
entry to a catalog of your own, and `--base-url URL` gives the address the parts will be
uploaded to. People download it with `almanac pack download SLUG --catalog FILE`, or download
the parts and install them with Install from a file. See the README's
[Make your own packs](../README.md#make-your-own-packs).

## Search checks

`almanac-eval --packs DIR` searches the packs in a folder with the questions in
`../evals/packs.toml` and reports whether a document that answers each one comes up among the
results the assistant sees. Run it after changing a recipe or the builder, and with `--full` too
for the full sizes. See `../evals/README.md`.

## What's left out, and why

The packs keep every page of their sources, with three kinds of exception.

**Copyright.** Only material that may be passed on is in a pack. Sources that allow only
non-commercial use are in, and labeled: Almanac and its packs are free. These are left out
because their owners don't allow copies to be shared at all, commercially or not, without their
permission:

- **The A.D.A.M. medical encyclopedia and the ASHP and Natural Medicines drug pages** in
  MedlinePlus: the National Library of Medicine licenses them from their publishers, so they
  aren't public domain like the rest of the site.
- **Military Dermatology, War Psychiatry and FM 21-11 (1988)** from the military medicine
  archive: they reprint copyrighted figures and text. FM 4-25.11, which replaced FM 21-11, is in.
- **The POSIX man pages** (sections 0p, 1p and 3p) in the Linux man pages: they reprint the
  IEEE/Open Group standard by permission given to the man-pages project, which doesn't extend
  to others (Debian ships them as non-free for the same reason).
- **Gnuplot's and Tailwind CSS's documentation** from DevDocs: gnuplot's license withholds the
  right to distribute modified versions, and Tailwind's documentation isn't under an open
  license.
- **Other websites' pages** that a site crawl picked up (embedded videos, a few Medscape
  articles in the CDC crawl): they belong to other publishers. Pages of other U.S. government
  sites are kept.
- **Hesperian** books (*Where There Is No Doctor*): Hesperian allows free copies for
  non-commercial use, but asks to be asked first for any digital copy.
- **MSF's medical guides and the American Red Cross's manuals**: all rights reserved, so they
  can't be copied without the publisher's permission.
- **WikEM** (emergency medicine): no longer published as an archive.

Anyone may still read these, and add their own copies to a library of their own files in
Almanac.

**Pages that aren't articles.** These hold no information of their own:

- Stack Exchange's user profiles, tag listings and other site pages: only questions, with their
  answers and comments, are kept.
- iFixit's user profiles, which list what someone did on the site.
- LibreTexts' title pages, tables of contents, indexes and licensing lists, which it makes for
  every book.
- Wiki pages that aren't articles: talk pages, user pages, templates and the sites' own pages
  (such as Wikibooks' deletion requests and votes), and pages that only list others: category
  pages (1.6 million of them in the Kiwix archive of Wikipedia's top million articles),
  portals, and Wikibooks' shelf and subject pages. `almanac pack from-zim` leaves category
  pages out too.
- Copies: identical documents are kept once.
- On every page, menus, page footers, edit links and share buttons, and sections that hold only
  links and citations (References, External links, See also, Further reading).
- Pages with fewer than five words: titles over empty pages.

**Scanned documents.** Documents with no text layer, such as eight of the military medicine
manuals and two Ready.gov coloring pages, need text recognition. Reading them with vision models
is planned (see `../DESIGN.md`).

**Two manuals to download by hand.** Survival has AFH 10-644 (the U.S. Air Force survival
handbook) and the Emergency Response Guidebook, but their official sites refuse downloads that
don't come from a browser. To build Survival yourself, download them in a browser first:

- AFH 10-644: <https://static.e-publishing.af.mil/production/1/af_a3/publication/afh10-644/afh10-644.pdf>
- Emergency Response Guidebook 2024: <https://www.phmsa.dot.gov/sites/phmsa.dot.gov/files/2024-04/ERG2024-Eng-Web-a.pdf>

then save them in the sources folder as `manuals/afh10-644.pdf` and `manuals/erg2024.pdf`. A
file that's already in the sources folder with the checksum the recipe gives isn't downloaded.
The Air Force updates AFH 10-644 in place, so a newer edition needs the recipe's checksum
changed (`shasum -a 256`).
