// Draws the made-up screens in screens.mjs into screens/*.png, and writes screens/screens.json:
// everything a click can reach on each, with its place in the picture.
//
//   cd app && npm install --no-save puppeteer-core   # once
//   node ../evals/computer/render.mjs                # from app/, with Google Chrome installed
//
// CHROME=/path/to/chrome picks another Chrome.

import { mkdirSync, writeFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { page as html, screens } from "./screens.mjs";

const found = createRequire(join(process.cwd(), "package.json")).resolve("puppeteer-core");
const loaded = await import(pathToFileURL(found).href);
const puppeteer = loaded.default?.launch ? loaded.default : (loaded.default?.default ?? loaded);
const CHROME = process.env.CHROME ?? "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome";
const out = join(dirname(fileURLToPath(import.meta.url)), "screens");
mkdirSync(out, { recursive: true });

const browser = await puppeteer.launch({ executablePath: CHROME, headless: true });
const page = await browser.newPage();
// 1000 by 1000, so a place in thousandths of the picture is also a place in pixels.
await page.setViewport({ width: 1000, height: 1000, deviceScaleFactor: 1 });
const all = {};
for (const [name, body] of Object.entries(screens)) {
  await page.setContent(html(body()), { waitUntil: "load" });
  await page.screenshot({ path: join(out, `${name}.png`) });
  all[name] = await page.evaluate(() => {
    // A dialog in front covers the rest: only what's in it can be clicked.
    const root = document.querySelector("[data-modal]") ?? document;
    return [...root.querySelectorAll("[data-id]")].map((e) => {
      const r = e.getBoundingClientRect();
      const { id, role, name, state } = e.dataset;
      return { id, role, name, state, x: Math.round(r.x), y: Math.round(r.y), w: Math.round(r.width), h: Math.round(r.height) };
    });
  });
  for (const e of all[name]) {
    if (e.x < 0 || e.y < 0 || e.x + e.w > 1000 || e.y + e.h > 1000 || !e.w || !e.h) throw new Error(`${name}: ${e.id} is outside the picture`);
  }
}
await browser.close();
const lines = Object.entries(all).map(([n, es]) => `  ${JSON.stringify(n)}: [\n${es.map((e) => `    ${JSON.stringify(e)}`).join(",\n")}\n  ]`);
writeFileSync(join(out, "screens.json"), `{\n${lines.join(",\n")}\n}\n`);
console.log(`${lines.length} screens`);
