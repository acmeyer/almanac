import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import { isAbsolute, join } from "node:path";
import test from "node:test";
import { runSelftest } from "./selftest.mjs";

test("never start the test in the default workspace", () => {
  for (const home of [undefined, " ", join(homedir(), "Almanac")]) {
    assert.throws(() => runSelftest(home, () => assert.fail("launched")), /ALMANAC_HOME/);
  }
});

test("refuse a populated workspace even outside the default path", (t) => {
  const root = mkdtempSync(join(tmpdir(), "almanac-guard-"));
  t.after(() => rmSync(root, { recursive: true, force: true }));
  const reject = () => assert.throws(() => runSelftest(root, () => assert.fail("launched")), /ALMANAC_HOME/);
  const chats = join(root, "chats");
  mkdirSync(chats);
  assert.equal(runSelftest(root, () => ({ status: 0 })), 0);
  writeFileSync(join(chats, "old.json"), "{}");
  reject();
  rmSync(join(chats, "old.json"));
  writeFileSync(join(root, "settings.toml"), "");
  reject();
});

test("an unset ALMANAC_HOME prints one message and exits 1", () => {
  const env = { ...process.env };
  delete env.ALMANAC_HOME;
  const script = fileURLToPath(new URL("./selftest.mjs", import.meta.url));
  const result = spawnSync(process.execPath, [script], { env, encoding: "utf8" });
  assert.equal(result.status, 1);
  assert.match(result.stderr.trim(), /^Set ALMANAC_HOME [^\n]+$/);
});

test("pass paths without shell expansion, clean up the scratch directory and propagate failure", () => {
  const home = join(tmpdir(), "Almanac test workspace");
  let folder;
  const code = runSelftest(home, (binary, [cli, ...args], { env }) => {
    assert.equal(binary, process.execPath);
    assert.ok(existsSync(cli));
    assert.deepEqual(args, ["dev", "--no-watch"]);
    assert.equal(env.ALMANAC_HOME, home);
    folder = env.VITE_SELFTEST;
    assert.ok(isAbsolute(folder));
    assert.deepEqual(readdirSync(folder), []);
    return { status: 1 };
  });
  assert.equal(code, 1);
  assert.equal(existsSync(folder), false);
});

test("only approve creation of the one expected file", async () => {
  const { expectedWrite } = await import("../src/selftestApproval.ts");
  for (const [folder, sep] of [["/tmp/test", "/"], ["C:\\Test folder", "\\"]]) {
    const action = { kind: "write_file", path: folder + sep + "doses.txt", new_file: true };
    assert.equal(expectedWrite(folder, action), true);
    assert.equal(expectedWrite(folder, { ...action, path: folder }), false);
    assert.equal(expectedWrite(folder, { ...action, path: action.path + ".other" }), false);
    assert.equal(expectedWrite(folder, { ...action, new_file: false }), false);
    assert.equal(expectedWrite(folder, { kind: "run_command" }), false);
    assert.equal(expectedWrite(folder, undefined), false);
  }
});
