// Use the installed Tauri CLI through Node so Windows doesn't need a POSIX shell.
import { spawnSync } from "node:child_process";
import { existsSync, lstatSync, mkdtempSync, readdirSync, realpathSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir, tmpdir } from "node:os";
import { join, relative, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const cli = createRequire(import.meta.url).resolve("@tauri-apps/cli/tauri.js");
const canonical = (path) => existsSync(path) ? realpathSync.native(path) : resolve(path);

export function runSelftest(home, launch = spawnSync) {
  const normal = canonical(join(homedir(), "Almanac"));
  if (!home?.trim() || !relative(normal, canonical(home))) {
    throw new Error("Set ALMANAC_HOME to a separate test workspace. The test changes files, chats and settings.");
  }

  const root = canonical(home);
  const chats = join(root, "chats");
  const settings = lstatSync(join(root, "settings.toml"), { throwIfNoEntry: false });
  const dir = lstatSync(chats, { throwIfNoEntry: false });
  if (settings || (dir && (!dir.isDirectory() || readdirSync(chats).length))) {
    throw new Error("Use a disposable ALMANAC_HOME without settings.toml or saved chats.");
  }

  const folder = mkdtempSync(join(tmpdir(), "almanac-test-"));
  try {
    const result = launch(process.execPath, [cli, "dev", "--no-watch"], {
      env: { ...process.env, ALMANAC_HOME: root, VITE_SELFTEST: canonical(folder) },
      stdio: "inherit",
    });
    if (result.error) throw result.error;
    return result.status ?? 1;
  } finally {
    rmSync(folder, { recursive: true, force: true });
  }
}

if (resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    process.exitCode = runSelftest(process.env.ALMANAC_HOME);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
