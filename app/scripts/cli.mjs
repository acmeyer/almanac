// Builds the `almanac` command for the app to carry, and puts it where Tauri takes the programs it
// bundles from: engine/bin/almanac-<target>, beside the engine.
//
// `npm run bundle` (tauri build with src-tauri/tauri.bundle.conf.json) runs this before building
// the app, with the same target and profile. Only that config bundles the command: Tauri copies a
// bundled program into target/<profile>/ under its plain name, and in every other build that
// would put an old copy over the `almanac` cargo just built there.

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
const host = /^host: (.+)$/m.exec(execFileSync("rustc", ["-vV"], { encoding: "utf8" }))[1];
const target = process.env.TAURI_ENV_TARGET_TRIPLE || host;
const debug = process.env.TAURI_ENV_DEBUG === "true";

const args = ["build", "-p", "almanac-cli"];
if (!debug) args.push("--release");
// The host's own target named explicitly would build everything again in target/<host>/.
if (target !== host) args.push("--target", target);
if (process.env.CI) args.push("--locked");
console.log(`Building the almanac command: cargo ${args.join(" ")}`);
execFileSync("cargo", args, { cwd: root, stdio: "inherit" });

const exe = target.includes("windows") ? ".exe" : "";
const built = join(
  process.env.CARGO_TARGET_DIR ? resolve(root, process.env.CARGO_TARGET_DIR) : join(root, "target"),
  target !== host ? target : "",
  debug ? "debug" : "release",
  `almanac${exe}`,
);
mkdirSync(join(root, "engine/bin"), { recursive: true });
copyFileSync(built, join(root, "engine/bin", `almanac-${target}${exe}`));
