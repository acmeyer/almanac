// `npm run bundle`: builds the app as it's released, with the engine and the almanac command
// inside, and on a Mac the helper for Apple's speech recognition too. Arguments are passed on to
// `tauri build` (for example --target x86_64-apple-darwin, or --bundles app).

import { spawnSync } from "node:child_process";

const args = ["tauri", "build", "--config", "src-tauri/tauri.bundle.conf.json"];
const passed = process.argv.slice(2);
const at = passed.findIndex((a) => a === "--target" || a.startsWith("--target="));
const target = at < 0 ? null : passed[at].includes("=") ? passed[at].split("=")[1] : passed[at + 1];
if (target ? target.endsWith("-apple-darwin") : process.platform === "darwin") {
  args.push("--config", "src-tauri/tauri.bundle.macos.conf.json");
}
const run = spawnSync("npx", [...args, ...passed], { stdio: "inherit", shell: process.platform === "win32" });
process.exit(run.status ?? 1);
