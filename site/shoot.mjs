// Takes the screenshots of the app's window for the website (site/img/) and the README
// (docs/img/), in light and dark, from the window's sample data.
//
//   cd app && npm run dev                      # the window in a browser, on port 1420
//   npm install --no-save puppeteer-core       # once, in app/
//   node ../site/shoot.mjs                     # from app/, with Google Chrome installed
//
// CHROME=/path/to/chrome picks another Chrome, ALMANAC_URL=http://localhost:1430 another dev server,
// and SCENES=settings,updates takes only those (SCENES=card, the picture for shared links, needs no
// dev server). site/img/ gets the window as it is (the page
// draws the window's frame) and, for phones, the main pane alone (`-narrow`); docs/img/ gets
// the window with its frame and shadow drawn in, since a README can't style images.

import { mkdirSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// puppeteer-core is installed where this is run from (app/), not beside this file.
const found = createRequire(join(process.cwd(), "package.json")).resolve("puppeteer-core");
const loaded = await import(pathToFileURL(found).href);
const puppeteer = loaded.default?.launch ? loaded.default : (loaded.default?.default ?? loaded);

const here = dirname(fileURLToPath(import.meta.url));
const SITE = join(here, "img");
const DOCS = join(here, "..", "docs", "img");
const URL = process.env.ALMANAC_URL ?? "http://localhost:1420";
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const WIDTH = 1120;
const NARROW = 760; // the narrowest window, where the sidebar takes the first 211 pixels
const SIDEBAR = 211;
mkdirSync(SITE, { recursive: true });
mkdirSync(DOCS, { recursive: true });

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });
const errors = [];

/** A fresh window of this size and look, with the sample data (`?fresh`: a new computer, no model
 *  yet; `?windows`: a Windows computer, which has no sandbox). */
async function open(scheme, width, height, query = "") {
  const page = await browser.newPage();
  await page.setViewport({ width, height, deviceScaleFactor: 2 });
  await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
  page.on("pageerror", (e) => errors.push(String(e)));
  page.on("console", (m) => m.type() === "error" && !m.text().startsWith("Failed to load resource") && errors.push(m.text()));
  page.on("response", (r) => r.status() >= 400 && !r.url().endsWith("/favicon.ico") && errors.push(`${r.status()} ${r.url()}`));
  await page.goto(URL + query, { waitUntil: "networkidle0" });
  // The app lays itself out for macOS, leaving room for the window buttons.
  if (!query.includes("windows")) await page.evaluate(() => (document.documentElement.dataset.platform = "macos"));
  if (query.includes("fresh")) await page.waitForSelector(".model-catalog .catalog-row", { timeout: 10_000 });
  else await page.waitForFunction(() => document.querySelector(".pill .dot.ok"), { timeout: 10_000 });
  return page;
}

async function clickText(page, selector, text) {
  const handles = await page.$$(selector);
  for (const h of handles) {
    if ((await h.evaluate((e) => e.textContent.trim())).includes(text)) return h.click();
  }
  throw new Error(`no ${selector} saying ${text}`);
}

/** Scrolls the page body so this element's top is `offset` pixels below the header. */
async function scrollTo(page, selector, text, offset = 0) {
  await page.evaluate(
    (selector, text, offset) => {
      const body = document.querySelector(".page-body");
      const el = [...document.querySelectorAll(selector)].find((e) => e.textContent.includes(text));
      body.scrollTop += el.getBoundingClientRect().top - body.getBoundingClientRect().top - offset;
    },
    selector,
    text,
    offset,
  );
  await sleep(150);
}

// Each scene: a window size, and the steps that set it up.
const scenes = {
  async chat(page) {
    await clickText(page, ".chat-link", "Disinfecting water");
    await sleep(500);
  },
  // A photo and a document attached to a question, and the answer's button to read it aloud.
  async photos(page) {
    await clickText(page, ".chat-link", "creek water");
    await page.waitForFunction(() => document.querySelector(".sent-photo img")?.naturalWidth > 0, { timeout: 8000 });
    await sleep(500);
  },
  // Settings, Voice: Apple's speech recognition, a voice model, and speech models to download.
  async voice(page) {
    await clickText(page, ".nav-item", "Settings");
    await page.waitForSelector("#voice .setting");
    await sleep(600);
    await scrollTo(page, ".settings-section h2", "Voice", 4);
  },
  async agent(page) {
    await clickText(page, "button", "Work in a folder");
    await sleep(200);
    await page.type("textarea", "Write a script that prints the bleach dose for 1 to 5 gallons, and run it");
    await page.keyboard.press("Enter");
    await page.waitForSelector(".approval", { timeout: 8000 });
    await page.click(".approval .btn-primary");
    await page.waitForFunction(() => document.querySelector(".approval")?.textContent.includes("Run this command"), {
      timeout: 8000,
    });
    await sleep(400);
  },
  async libraries(page) {
    await clickText(page, ".nav-item", "Libraries");
    await page.waitForSelector(".catalog-row");
    await clickText(page, ".catalog-row button", "Download");
    await sleep(1500);
    await scrollTo(page, ".library h3", "Medical", 16);
  },
  async settings(page) {
    await clickText(page, ".nav-item", "Settings");
    await page.waitForSelector(".model-list");
    await sleep(300);
  },
  // The welcome screen on a new computer: the models to download, the best fit marked.
  async welcome(page) {
    await sleep(300);
  },
  async updates(page) {
    await clickText(page, ".nav-item", "Settings");
    await page.waitForSelector(".model-list");
    await clickText(page, "button", "Check for updates");
    await page.waitForFunction(() => document.body.textContent.includes("is available"), { timeout: 5000 });
    await scrollTo(page, ".settings-section h2", "Updates", 4);
  },
};

const only = process.env.SCENES?.split(",");
// Scenes that start on a new computer.
const queries = { welcome: "/?fresh", voice: "/?voice=models" };
const sizes = {
  chat: [760, 800],
  photos: [660, 720],
  agent: [660, 640],
  libraries: [760, 800],
  settings: [760, 800],
  voice: [840, 960],
  updates: [560, 640],
  welcome: [860, 1000],
};

/** The window drawn as macOS shows it: rounded, outlined, with its buttons and a shadow. */
async function framed(png, scheme, out) {
  const page = await browser.newPage();
  await page.setViewport({ width: WIDTH + 80, height: 1200, deviceScaleFactor: 2 });
  const dark = scheme === "dark";
  await page.setContent(`<!doctype html><style>
    html, body { margin: 0; background: transparent; }
    .pad { display: inline-block; padding: 16px 40px 56px; }
    .window { position: relative; width: ${WIDTH}px; border-radius: 12px; overflow: hidden;
      outline: 1px solid ${dark ? "rgba(255,255,255,0.14)" : "rgba(0,0,0,0.14)"}; outline-offset: -1px;
      box-shadow: 0 18px 48px rgba(0,0,0,${dark ? 0.5 : 0.22}), 0 2px 8px rgba(0,0,0,0.12); }
    img { display: block; width: 100%; }
    .lights { position: absolute; top: 17px; left: 20px; display: flex; gap: 8px; }
    .lights i { width: 12px; height: 12px; border-radius: 50%; box-shadow: inset 0 0 0 0.5px rgba(0,0,0,0.18); }
    .lights i:nth-child(1) { background: #ff5f57; } .lights i:nth-child(2) { background: #febc2e; }
    .lights i:nth-child(3) { background: #28c840; }
  </style><div class="pad"><div class="window"><img src="data:image/png;base64,${Buffer.from(png).toString("base64")}"><span class="lights"><i></i><i></i><i></i></span></div></div>`);
  await page.waitForFunction(() => document.querySelector("img").complete);
  const el = await page.$(".pad");
  await el.screenshot({ path: out, omitBackground: true });
  await page.close();
}

// The picture shown when someone shares a link to the site (`og:image` in index.html): its
// headline and pack covers, in its own styles and font. It needs no dev server.
if (!only || only.includes("card")) {
  const page = await browser.newPage();
  await page.setViewport({ width: 1200, height: 630, deviceScaleFactor: 2 });
  await page.emulateMediaFeatures([{ name: "prefers-color-scheme", value: "light" }]);
  await page.goto(pathToFileURL(join(here, "index.html")).href, { waitUntil: "load" });
  await page.evaluate(() => {
    const keep = (selector) => document.querySelector(selector).outerHTML;
    const title = document.querySelector("#hero-title").innerHTML;
    document.body.innerHTML = `${keep(".sprite")}
      <div class="card">
        <div class="card-text">
          <p class="card-name"><img src="icon.svg" alt="">Almanac</p>
          <h1>${title}</h1>
          <p class="card-line">${document.querySelector(".hero-kicker").textContent}</p>
        </div>
        ${keep(".hero-shelf")}
      </div>`;
    const style = document.createElement("style");
    // Big and few words: in a feed or a chat the card is often 300 to 500 pixels wide. The words
    // sit high because X prints the page's title over the bottom left corner.
    style.textContent = `
      body { margin: 0; overflow: hidden; }
      .card { display: grid; grid-template-columns: 540px 1fr; column-gap: 34px; align-items: center;
        box-sizing: border-box; width: 1200px; height: 630px; padding: 0 42px 0 60px; background: var(--paper); }
      .card p, .card h1 { margin: 0; }
      .card-text { align-self: start; padding-top: 48px; }
      .card-name { display: flex; align-items: center; gap: 14px; font-size: 38px; font-weight: 700; letter-spacing: -0.02em; }
      .card-name img { width: 68px; height: 68px; margin-left: -6px; }
      .card h1 { margin: 28px 0 30px; font-size: 80px; line-height: 1.03; letter-spacing: -0.035em; }
      .card-line { width: fit-content; padding: 10px 24px; border-radius: 99px; background: var(--accent-soft);
        color: var(--accent-ink); font-size: 27px; font-weight: 600; line-height: 1.3; white-space: nowrap; }
      .card .hero-shelf { grid-column: 2; grid-row: 1; margin: 0; gap: 12px; }
      .card .cover { min-height: 0; height: 176px; padding: 18px 14px 16px 16px; border-radius: 24px; }
      .card .cover .icon { width: 50px; height: 50px; }
      .card .cover b { font-size: 20.5px; line-height: 1.12; letter-spacing: -0.015em; }
      .card .cover small { display: none; }`;
    document.head.append(style);
  });
  await page.evaluate(() => Promise.all([document.fonts.ready, ...[...document.images].map((i) => i.decode())]));
  const spills = await page.$$eval(".card-line, .card h1, .card .cover b", (els) =>
    els.filter((e) => e.scrollWidth > e.clientWidth + 1 || e.getBoundingClientRect().height > 260).map((e) => e.textContent));
  if (spills.length) errors.push(`The card's text doesn't fit: ${spills.join(", ")}`);
  await page.screenshot({ path: join(SITE, "card.png") });
  await page.close();
  console.log("card");
}

// README only. Use the Windows mock without the macOS window frame.
if (!only || only.includes("command-without-sandbox")) {
  const page = await open("light", WIDTH, 740, "?windows");
  await scenes.agent(page);
  await page.waitForSelector(".approval.danger", { timeout: 8000 });
  await page.screenshot({ path: join(DOCS, "command-without-sandbox.png") });
  await page.close();
}

for (const scheme of ["light", "dark"]) {
  for (const [name, setup] of Object.entries(scenes).filter(([n]) => !only || only.includes(n))) {
    const [height, narrowHeight] = sizes[name];
    const wide = await open(scheme, WIDTH, height, queries[name]);
    await setup(wide);
    const png = await wide.screenshot({ path: join(SITE, `${name}-${scheme}.png`) });
    await framed(png, scheme, join(DOCS, `${name}-${scheme}.png`));
    await wide.close();

    const narrow = await open(scheme, NARROW, narrowHeight, queries[name]);
    await setup(narrow);
    await narrow.screenshot({
      path: join(SITE, `${name}-narrow-${scheme}.png`),
      clip: { x: SIDEBAR, y: 0, width: NARROW - SIDEBAR, height: narrowHeight },
    });
    await narrow.close();
    console.log(`${name} (${scheme})`);
  }
}

await browser.close();
if (errors.length) {
  console.error("Errors in the window:\n" + errors.join("\n"));
  process.exit(1);
}
