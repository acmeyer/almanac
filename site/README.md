# The website

Almanac's website: one static page, plain HTML and CSS with a few lines of JavaScript for the
download cards. It's written for anyone thinking of using Almanac; the technical detail lives in
the repository's README and DESIGN.md. There's no build step, and it loads nothing from other servers: no
scripts or analytics, and its font, Figtree, is served from `fonts/`.

The download buttons go through `alexcmeyer.com/api/download/<name>`, which counts the click and
redirects to the latest release's file on GitHub. What it records is described in the alexcmeyer.com
repository's README.

| File | What it is |
|---|---|
| `index.html` | The page |
| `styles.css` | Its styles, light and dark (`prefers-color-scheme`), from the colors and type in `DESIGN-SYSTEM.md` |
| `download.js` | Marks the visitor's system among the downloads, from what the browser reports, and passes the name of the website they came from to the download count; the page works without it |
| `shoot.mjs` | Takes the screenshots, in `img/` and the README's framed ones in `docs/img/` |
| `fonts/` | Figtree, upright and italic, with its license (SIL OFL 1.1) |
| `icon.svg`, `apple-touch-icon.png` | The app's icon, from `app/assets/icon.svg` and `app/src-tauri/icons/` |
| `img/` | Screenshots of the app's window, light and dark, wide and cropped for phones, and `card.png`, the picture for shared links |

## Previewing it

```sh
python3 -m http.server -d site
```

then open <http://localhost:8000>. Any static file server works.

## Screenshots

The pictures in `img/` are the real window, from `npm run dev` in `app/`, which shows it in a
browser with its sample data (`app/src/mock.ts`). `shoot.mjs` takes them all with Chrome:

```sh
cd app
npm install --no-save puppeteer-core     # once
npm run dev &                            # the window with sample data, on port 1420
node ../site/shoot.mjs                   # set CHROME=/path/to/chrome if it isn't found
```

It captures each scene at 1120 pixels wide, at twice the pixel density, in light and dark:

| Scene | What it shows |
|---|---|
| `chat` | The sample chat "Disinfecting water with bleach" |
| `agent` | A new chat working in a folder, writing a script and asking to run it |
| `libraries` | The Libraries page, with a pack downloading |
| `settings` | Settings |
| `updates` | Settings, Updates, with an update available |
| `welcome` | The first-run screen, choosing a model to download |

The `-narrow` versions, shown on phones, are the main pane alone, cropped from a window 760
pixels wide where the sidebar takes the first 211 pixels. The page draws the window's frame and
buttons itself. The README's copies, in `docs/img/`, have the frame drawn in, since GitHub shows
them as plain images.

## The card for shared links

When someone shares the site's address on social media or in a chat, it shows the title,
description and picture in the `og:` tags at the top of `index.html`. The picture, `img/card.png`,
is made from the page's own headline and pack covers, so make it again when those change:

```sh
cd app
SCENES=card node ../site/shoot.mjs       # needs puppeteer-core, as above, but not the dev server
```

Sites keep their copy of a card for days or longer. To show a new picture sooner, change its
address in `index.html` (the number after `img/card.png?`), or ask for a fresh copy with the
site's own tool, such as LinkedIn's Post Inspector (whose own preview can be blurry when posts
aren't) or Facebook's Sharing Debugger. X has no such tool and keeps a card by the link's address, so a
link with something added, such as `https://almanac.alexcmeyer.com/?1`, gets a new one.

## Publishing it

The site is on GitHub Pages at <https://almanac.alexcmeyer.com>, deployed by
`.github/workflows/pages.yml`. In the repository's **Settings → Pages**, **Source** is
**GitHub Actions** and the custom domain is `almanac.alexcmeyer.com`; a DNS record at Cloudflare
(CNAME `almanac` → `acmeyer.github.io`, DNS only, not proxied) points it at GitHub, and
`https://acmeyer.github.io/almanac/` redirects there.

The workflow runs on every push to `main` that changes `site/` (or the workflow itself), so a
change to the site goes live a minute or so after it's pushed. To deploy without a change, open
**Actions → Pages** and choose **Run workflow** (or run `gh workflow run pages.yml`).

All links in the page are relative or full GitHub addresses, so it works at any address. The
exceptions are the canonical address and the shared link's card, which name
`almanac.alexcmeyer.com`: change them in `index.html` if the site moves.
