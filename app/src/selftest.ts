// A scripted run through the window against the real backend and model, for development.
//
// `npm run selftest` starts the app with VITE_SELFTEST set to a new empty folder. This then
// works the window the way a person would (typing in the composer, clicking Allow, Decline
// and Undo, pressing Esc), prints each step in the terminal that started the app, and quits.
// Point ALMANAC_HOME at a test workspace first: it starts and deletes chats there.

import { invoke } from "@tauri-apps/api/core";
import { effect } from "@preact/signals";

import { api } from "./api";
import { expectedWrite } from "./selftestApproval";
import * as store from "./store";

const folder = import.meta.env.VITE_SELFTEST as string;
let failures = 0;

const say = (line: string) => invoke("selftest_report", { line, passed: null });
const check = async (ok: boolean, what: string, detail = "") => {
  if (!ok) failures++;
  await say(`${ok ? "ok  " : "FAIL"} ${what}${detail ? ` (${detail})` : ""}`);
};
const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

async function waitFor<T>(what: string, ms: number, get: () => T | null | undefined | false): Promise<T> {
  const end = Date.now() + ms;
  for (;;) {
    const v = get();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await sleep(100);
  }
}

const $ = <E extends Element = HTMLElement>(sel: string) => document.querySelector<E>(sel);
const button = (text: string, within: ParentNode = document) =>
  [...within.querySelectorAll("button")].find((b) => b.textContent?.trim() === text) ?? null;

/** Types into the composer and presses Enter, as a person would. */
async function type(text: string) {
  const box = await waitFor("the composer", 5000, () => $<HTMLTextAreaElement>("textarea[aria-label=Message]"));
  box.value = text;
  box.dispatchEvent(new Event("input", { bubbles: true }));
  await sleep(50);
  box.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true }));
}

const live = () => store.current.value;
const finished = (ms: number) => waitFor("the answer to finish", ms, () => live() && !live()!.running && live());
const tools = () => (live()?.entries ?? []).filter((e) => e.k === "tool") as Extract<store.Entry, { k: "tool" }>[];
const answerText = () =>
  (live()?.entries ?? [])
    .filter((e) => e.k === "text")
    .map((e) => (e as { text: string }).text)
    .join("");

export async function run() {
  const errors: string[] = [];
  effect(() => {
    const t = store.toast.value;
    if (t?.error) errors.push(t.text);
  });
  window.addEventListener("error", (e) => errors.push(String(e.message)));
  window.addEventListener("unhandledrejection", (e) => errors.push(String(e.reason)));
  const started: string[] = [];

  try {
    const info = await api.appInfo();
    await say(`app ${info.version} on ${info.platform}, sandbox ${info.sandbox}, workspace ${info.root}`);
    await check(!info.error, "the workspace opens", info.error ?? "");

    // The engine
    const t0 = Date.now();
    await waitFor("the model to load", 10 * 60_000, () => store.engine.value?.state === "ready" || store.engine.value?.state === "error");
    const e = store.engine.value!;
    await check(e.state === "ready", "the model loads", `${e.model}, ${e.context} tokens, tools ${e.tools}, ${Math.round((Date.now() - t0) / 1000)}s`);
    await check($(".pill")?.textContent?.includes(e.model ?? "?") ?? false, "the header names the model");

    // What the settings page shows
    const [models, settings, libraries, grants] = await Promise.all([
      api.modelsList(),
      api.settingsGet(),
      api.librariesList(),
      api.grantsList(),
    ]);
    await check(models.length > 0, "models are listed", models.map((m) => `${m.name} ${store.bytes(m.bytes)}`).join(", "));
    await check(!!settings.settings_path, "settings are read", `mode ${settings.mode}, reasoning ${settings.reasoning}`);
    await say(`libraries: ${libraries.map((l) => `${l.slug} (${l.docs} docs)`).join(", ")}; ${grants.length} granted folders`);

    // Updating a library, with progress
    const lib = libraries.find((l) => l.kind === "files" && l.folders.length > 0);
    if (lib) {
      let reading = 0;
      const report = await api.librarySync(lib.slug, (ev) => ev.type === "reading" && reading++);
      await check(report.failed.length === 0, `library ${lib.slug} updates`, `${JSON.stringify(report)}, ${reading} progress events`);
    }

    // A question answered from the library
    store.newChat();
    await type("How many drops of bleach per gallon should I use to disinfect clear water? Check my documents.");
    await waitFor("the chat to start", 10_000, () => live()?.running);
    started.push(live()!.id);
    await check(!!$("button[aria-label='Stop (Esc)']"), "the stop button shows while it answers");
    await finished(5 * 60_000);
    const searched = tools().map((t) => t.name);
    await check(searched.some((n) => n.includes("library")), "it searches the library", searched.join(", "));
    await check(/\b8\b|eight/i.test(answerText()), "the answer has the dose from the documents", answerText().slice(0, 160).replace(/\s+/g, " "));
    const cited = $(".sources")?.textContent ?? "";
    await check(!!cited && !/own knowledge/i.test(cited), "the sources line names the library", cited);
    const stats = live()!.entries.find((x) => x.k === "stats");
    await check(!!stats, "the turn's stats arrive", JSON.stringify((stats as { stats?: unknown })?.stats ?? null));
    await store.refreshChats();
    const titled = store.chatList.value.find((c) => c.id === started[0]);
    await check(!!titled && titled.title !== "New chat", "the chat gets a title", titled?.title ?? "missing");

    // Working in a folder: a file change and a command, each approved or declined in the card
    store.newChat();
    await store.setWorkdir(folder);
    await store.setMode("ask");
    await type(
      "In this folder, create doses.txt listing the drops of bleach for 1, 2 and 3 gallons of clear water " +
        "at 8 drops per gallon, one line each. Then run `cat doses.txt` to show it.",
    );
    await waitFor("the chat to start", 10_000, () => live()?.running);
    started.push(live()!.id);
    const card = await waitFor("an approval card", 5 * 60_000, () => $(".approval"));
    await check(/create|change|write/i.test(card.textContent ?? ""), "it asks before writing the file", $(".approval-title")?.textContent ?? "");
    // A model can ask for a different action first. Never auto-approve that action.
    const pending = tools().find((t) => t.approval && !t.approval.answer)?.approval;
    if (!expectedWrite(folder, pending?.action)) {
      if (pending) await store.answer(live()!.id, pending.id, "deny", "Unexpected self-test action");
      throw new Error("Expected the creation of doses.txt in the test folder. Nothing approved.");
    }
    button("Allow", card)!.click();
    await waitFor("the card to close", 5000, () => !card.isConnected);
    const next = await waitFor("the next approval or the end", 5 * 60_000, () => $(".approval") ?? (!live()!.running && "done"));
    if (next !== "done") {
      const cmd = next as HTMLElement;
      await check(/command/i.test(cmd.textContent ?? ""), "it asks before running the command", cmd.querySelector("pre, code")?.textContent ?? "");
      button("Decline…", cmd)!.click();
      const input = await waitFor("the decline form", 2000, () => cmd.querySelector<HTMLInputElement>(".deny-form input"));
      input.value = "No need to run it; just tell me what's in it.";
      input.dispatchEvent(new Event("input", { bubbles: true }));
      await sleep(50);
      cmd.querySelector<HTMLFormElement>(".deny-form")!.requestSubmit();
    }
    await finished(5 * 60_000);
    // The model may take more than one try (a wrong folder is refused); the change is the one that worked.
    const written = () => tools().find((t) => t.name === "write_file" && t.ok && t.change !== null);
    for (const t of tools().filter((t) => t.name === "write_file")) await say(`     write_file: ${t.ok ? "ok" : "refused"}: ${t.result}`);
    await check(!!written(), "the file is written, with a change to undo", written()?.result ?? "no successful write_file step");
    await check(!document.body.textContent?.includes("Allowed"), "no redundant 'Allowed' line after allowing once");
    if (next !== "done") await check(!!document.body.textContent?.includes("Declined"), "the declined command says so");

    const undo = button("Undo");
    await check(!!undo, "an Undo button shows on the change");
    undo?.click();
    await waitFor("the undo", 10_000, () => written()?.undone);
    await check(store.toast.value?.text.startsWith("Undone") ?? false, "undo says what it restored", store.toast.value?.text ?? "");

    // Renaming while it answers, then stopping it part way
    await type("Write a 600-word essay on storing drinking water for an emergency.");
    await waitFor("the answer to start", 5 * 60_000, () => answerText().length > 80 || (!live()!.running && "ended"));
    await store.renameChat(live()!.id, "Self-test chat");
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
    const t1 = Date.now();
    await finished(30_000);
    await check(Date.now() - t1 < 10_000, "Esc stops the answer", `${Date.now() - t1} ms`);

    // The chat, reopened from disk, shows what was seen
    const id = live()!.id;
    const kinds = (entries: store.Entry[]) =>
      entries.filter((x) => x.k === "user" || x.k === "tool" || x.k === "text").map((x) => x.k).join(" ");
    const before = kinds(live()!.entries);
    const rest = { ...store.chats.value };
    delete rest[id];
    store.chats.value = rest;
    await store.openChat(id);
    const after = kinds(live()!.entries);
    await check(before === after, "a reopened chat shows the same steps", after);
    await check(live()!.title === "Self-test chat", "a rename made while it answered sticks", live()!.title);
    await check(!!written(), "the change number survives reopening");

    // Deleting a chat while it answers
    store.newChat();
    await type("List twenty ways to store water, one line each.");
    const doomed = (await waitFor("the chat to start", 10_000, () => live()?.running && live())).id;
    started.push(doomed);
    await waitFor("the answer to start", 5 * 60_000, () => answerText().length > 20 || (!live()!.running && "ended"));
    await store.deleteChat(doomed);
    await sleep(3000);
    await store.refreshChats();
    await check(!store.chatList.value.some((c) => c.id === doomed), "a chat deleted while it answers stays deleted");

    // The theme is set on the window; the page should follow it
    const bg = () => getComputedStyle(document.documentElement).getPropertyValue("--bg").trim();
    const isDark = () => matchMedia("(prefers-color-scheme: dark)").matches;
    const theme = (await api.settingsGet()).theme;
    await api.settingsSet("theme", "dark");
    const dark = await waitFor("the page to turn dark", 3000, () => isDark()).catch(() => false);
    await check(dark && bg() === "#1c1b19", "choosing Dark makes the window dark", bg());
    await api.settingsSet("theme", "light");
    const light = await waitFor("the page to turn light", 3000, () => !isDark()).catch(() => false);
    await check(light && bg() === "#fbfaf7", "choosing Light makes the window light", bg());
    await api.settingsSet("theme", theme);

    // Memory and settings round trips
    const memory = await api.memoryGet();
    await api.memorySet(memory + "\n- self-test line");
    await check((await api.memoryGet()).includes("self-test line"), "memory saves");
    await api.memorySet(memory);
    const timeout = settings.command_timeout;
    const changed = await api.settingsSet("command_timeout", timeout + 1);
    await check(changed.command_timeout === timeout + 1, "a setting saves");
    await api.settingsSet("command_timeout", timeout);
    await check(
      await api.settingsSet("context", 1).then(
        () => false,
        () => true,
      ),
      "a bad setting is refused",
    );
  } catch (e) {
    failures++;
    await say(`FAIL ${e instanceof Error ? e.message : String(e)}`);
  } finally {
    for (const id of started) await store.deleteChat(id);
    await api.grantRemove(folder).catch(() => {});
    await store.refreshChats();
    await check(!store.chatList.value.some((c) => started.includes(c.id)), "the test chats are deleted");
    await check(errors.length === 0, "no errors shown", errors.join(" | "));
    await invoke("selftest_report", { line: failures ? `${failures} FAILED` : "ALL PASSED", passed: failures === 0 });
  }
}

/**
 * Updating, end to end: with VITE_SELFTEST_UPDATE set when the app is built, it checks for an
 * update, installs it and restarts into it. Point the build's updater endpoint at a test feed
 * (see CONTRIBUTING.md); the new version starts without this, so the run ends there.
 */
export async function runUpdate() {
  try {
    const i = await api.appInfo();
    await say(`app ${i.version}: checking for updates`);
    await store.checkForUpdates();
    const found = store.appUpdate.value;
    await check(found.state === "available", "an update is found", JSON.stringify(found));
    if (found.state !== "available") throw new Error("no update to install");
    await store.installUpdate();
    const done = store.appUpdate.value;
    await check(done.state === "ready", "it downloads, checks its signature and installs", JSON.stringify(done));
    if (done.state !== "ready") throw new Error("the update didn't install");
    await say(`restarting into ${done.info.version}`);
    await api.appRestart();
  } catch (e) {
    await invoke("selftest_report", { line: `FAIL ${e instanceof Error ? e.message : String(e)}`, passed: false });
  }
}
