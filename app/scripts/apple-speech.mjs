// Builds apple-speech, the helper that lets Almanac use the Mac's own speech recognition (Apple's
// SpeechAnalyzer, macOS 26 and later), and puts it where Tauri takes the programs it bundles from:
// engine/bin/apple-speech-<target>, beside the engine.
//
// The Mac bundle config (src-tauri/tauri.bundle.macos.conf.json) runs this before building the
// app. It runs on macOS 13.3 and later, like the app; before macOS 26 it says it can't help, and
// Almanac uses a downloaded speech model instead. Building it needs the macOS 26 SDK or later
// (Xcode 26 or later).
//
// For a development build, run it once: node app/scripts/apple-speech.mjs

import { execFileSync } from "node:child_process";
import { mkdirSync, readdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
const target = process.env.TAURI_ENV_TARGET_TRIPLE || host;
if (!target.endsWith("-apple-darwin")) {
  console.log(`Not building apple-speech: it's only for Macs, and this build is for ${target}.`);
  process.exit(0);
}

const sdkOf = (env) =>
  execFileSync("xcrun", ["--sdk", "macosx", "--show-sdk-version"], { encoding: "utf8", env }).trim();

// The selected Xcode, or else the newest one in /Applications with a new enough SDK (build machines
// often have several).
let env = process.env;
let sdk = sdkOf(env);
if (Number.parseInt(sdk, 10) < 26) {
  const found = readdirSync("/Applications")
    .filter((name) => /^Xcode.*\.app$/.test(name))
    .map((name) => {
      const e = { ...process.env, DEVELOPER_DIR: join("/Applications", name, "Contents/Developer") };
      try {
        return { env: e, sdk: sdkOf(e) };
      } catch {
        return null;
      }
    })
    .filter((x) => x && Number.parseInt(x.sdk, 10) >= 26)
    .sort((a, b) => b.sdk.localeCompare(a.sdk, undefined, { numeric: true }))[0];
  if (!found) {
    throw new Error(`apple-speech needs the macOS 26 SDK or later (Xcode 26 or later) to build; this Mac has ${sdk}.`);
  }
  ({ env, sdk } = found);
}

const arch = target.startsWith("x86_64") ? "x86_64" : "arm64";
const out = join(root, "engine/bin", `apple-speech-${target}`);
mkdirSync(dirname(out), { recursive: true });
const args = [
  "--sdk", "macosx", "swiftc",
  "-O",
  "-swift-version", "5",
  "-target", `${arch}-apple-macos13.3`,
  join(root, "app/src-tauri/apple-speech/main.swift"),
  "-o", out,
];
console.log(`Building apple-speech for ${arch} with the macOS ${sdk} SDK`);
execFileSync("xcrun", args, { cwd: root, stdio: "inherit", env });
