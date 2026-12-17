# The website

Almanac's website: one static page, plain HTML and CSS with a few lines of JavaScript for the
download cards. It's written for anyone thinking of using Almanac; the technical detail lives in
the repository's README and DESIGN.md. There's no build step, and it loads nothing from other servers: no
scripts, trackers or analytics, and its font, Figtree, is served from `fonts/`.

| File | What it is |
|---|---|
| `index.html` | The page |
| `styles.css` | Its styles, light and dark (`prefers-color-scheme`), from the colors and type in `DESIGN-SYSTEM.md` |
| `download.js` | Marks the visitor's system among the downloads, from what the browser reports; the page works without it |
| `shoot.mjs` | Takes the screenshots, in `img/` and the README's framed ones in `docs/img/` |
| `fonts/` | Figtree, upright and italic, with its license (SIL OFL 1.1) |
| `icon.svg`, `apple-touch-icon.png` | The app's icon, from `app/assets/icon.svg` and `app/src-tauri/icons/` |
| `img/` | Screenshots of the app's window, light and dark, wide and cropped for phones |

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

## Publishing it

The site is on GitHub Pages at <https://almanac.alexcmeyer.com>, deployed by
`.github/workflows/pages.yml`. In the repository's **Settings → Pages**, **Source** is
**GitHub Actions** and the custom domain is `almanac.alexcmeyer.com`; a DNS record at Cloudflare
(CNAME `almanac` → `acmeyer.github.io`, DNS only, not proxied) points it at GitHub, and
`https://acmeyer.github.io/almanac/` redirects there.

The workflow runs only when started by hand, so after changing the site, open **Actions → Pages**
and choose **Run workflow** (or run `gh workflow run pages.yml`). To deploy on every push to
`main` instead, add a `push` trigger with `paths: [site/**]` to the workflow's `on:`.

All links in the page are relative or full GitHub addresses, so it works at any address.
