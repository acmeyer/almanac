// A chat: the conversation, the assistant's steps and approvals, and the message box.

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";

import {
  errorText,
  type Action,
  type Attachment,
  type ContextPartName,
  type ContextReport,
  type Mode,
  type SourceRef,
} from "../api";
import * as attach from "../attach";
import { renderMarkdown, shownAnswer, splitSources, withCopyButtons } from "../markdown";
import {
  answer,
  answerKey,
  answerText,
  baseName,
  bytes,
  condenseNow,
  current,
  downloadVoice,
  draft,
  engine,
  exchanges,
  exportChat,
  fail,
  info,
  packJobs,
  page,
  ready,
  send,
  setMode,
  setWorkdir,
  shortPath,
  showToast,
  stop,
  undo,
  voiceChanged,
  type Entry,
  type LiveChat,
} from "../store";
import {
  cancelRecording,
  languageName,
  loadVoice,
  readAloud,
  reading,
  recording,
  startRecording,
  stopReading,
  stopRecording,
  voice,
} from "../voice";
import { JobProgress } from "./Libraries";
import { api } from "../api";
import { Button, CopyButton, IconButton, Spinner, copyText } from "./common";
import * as I from "./icons";
import { EnginePill } from "./Engine";
import { FileCard } from "./Files";

type ToolEntry = Extract<Entry, { k: "tool" }>;

export function ChatPane() {
  const chat = current.value;
  const entries = chat?.entries ?? [];
  const scroller = useRef<HTMLDivElement>(null);
  // Whether the pane follows the newest text. Scrolling up lets go of it; scrolling back to the
  // bottom takes it up again.
  const stick = useRef(true);
  // Where the pane was last scrolled to by following, to tell the person's own scrolling from it.
  const followed = useRef(0);
  const [away, setAway] = useState(false);
  const follow = (on: boolean) => {
    stick.current = on;
    setAway(!on);
  };
  const toBottom = () => {
    const el = scroller.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
    followed.current = el.scrollTop;
  };

  useLayoutEffect(() => {
    follow(true);
    toBottom();
    saidBefore.current = said;
  }, [chat?.id]);
  // A message just sent is followed, wherever the pane was.
  const said = entries.filter((e) => e.k === "user").length;
  const saidBefore = useRef(said);
  useLayoutEffect(() => {
    if (said > saidBefore.current) follow(true);
    saidBefore.current = said;
    if (stick.current) toBottom();
  }, [entries]);

  return (
    <div class="chat">
      <header class="chat-head" data-tauri-drag-region>
        <div class="chat-title" data-tauri-drag-region>
          {chat?.title || (chat ? "New chat" : "")}
        </div>
        <ContextMeter chat={chat} />
        <EnginePill />
        {chat && entries.length > 0 && (
          <IconButton label="Export this chat" onClick={() => exportChat(chat.id)}>
            <I.Export size={16} />
          </IconButton>
        )}
      </header>
      <div class="scroll-wrap">
        <div
          class="scroller"
          ref={scroller}
          // A wheel or trackpad moving up lets go at once, before the next piece of the answer
          // scrolls the pane back down.
          onWheel={(e) => {
            if (e.deltaY < 0 && stick.current) follow(false);
          }}
          onScroll={(e) => {
            const el = e.currentTarget;
            if (el.scrollHeight - el.scrollTop - el.clientHeight < 6) {
              if (!stick.current) follow(true);
            } else if (el.scrollTop < followed.current - 2 && stick.current) {
              // Keys, the scroll bar or a touch moved it up.
              follow(false);
            }
          }}
        >
          {entries.length === 0 ? <Empty /> : <Transcript chat={chat!} />}
        </div>
        {away && chat?.running && (
          <button
            type="button"
            class="to-latest"
            onClick={() => {
              follow(true);
              toBottom();
            }}
          >
            <I.ArrowUp size={14} class="rot-180" /> Jump to the latest
          </button>
        )}
      </div>
      <Composer />
    </div>
  );
}

function Empty() {
  const e = engine.value;
  return (
    <div class="empty">
      <div class="empty-mark">
        <I.Moon size={30} />
      </div>
      <h1>What would you like to know?</h1>
      <p class="muted">
        {e?.state === "ready"
          ? "Ask about anything in your libraries, or give it a folder to work in. Everything stays on this computer."
          : e?.state === "loading"
            ? "The model is loading. You can start typing."
            : "Everything stays on this computer."}
      </p>
    </div>
  );
}

type Said = { text: string; attachments?: Attachment[] };

function Transcript({ chat }: { chat: LiveChat }) {
  const groups = exchanges(chat.entries);
  return (
    <div class="transcript">
      {groups.map((g, i) => {
        const last = i === groups.length - 1;
        const working = last && chat.running;
        const said = working ? "" : answerText(g.rest);
        const files = working ? [] : written(g.rest);
        const footed = g.rest.some((e) => e.k === "stats");
        return (
          <section class="exchange">
            {g.user !== null && <UserMessage chat={chat.id} said={g.user} />}
            <div class="assistant">
              <Steps
                entries={g.rest}
                chat={chat}
                read={said ? { id: answerKey(chat.id, i), text: said } : null}
                files={files}
              />
              {working && waiting(g.rest) && (
                <div class="working">
                  <Spinner /> <span>{g.rest.length ? "Working…" : "Reading your message…"}</span>
                </div>
              )}
              {!footed && <WrittenFiles files={files} />}
              {said && !footed && (
                <div class="answer-foot">
                  <CopyButton text={shownAnswer(said)} label="Copy answer" />
                  <ReadAloud id={answerKey(chat.id, i)} text={said} />
                </div>
              )}
            </div>
          </section>
        );
      })}
    </div>
  );
}

/** The files a turn wrote and kept, each once, with what was done to it. */
function written(entries: Entry[]): { path: string; note: string }[] {
  const out = new Map<string, string>();
  for (const e of entries) {
    if (e.k !== "tool" || !e.file || e.ok !== true || e.undone) continue;
    const verb = e.result.match(/^(Created|Replaced|Edited)\b/)?.[1] ?? "Saved";
    // A file created and then edited in the same turn was still created by it.
    const first = out.get(e.file);
    out.delete(e.file);
    out.set(e.file, first === "Created" ? first : verb);
  }
  return [...out].map(([path, note]) => ({ path, note }));
}

function WrittenFiles({ files }: { files: { path: string; note: string }[] }) {
  if (files.length === 0) return null;
  return (
    <div class="written-files">
      {files.map((f) => (
        <FileCard path={f.path} note={f.note} />
      ))}
    </div>
  );
}

/** Reads an answer aloud, or stops reading it. */
function ReadAloud({ id, text }: { id: string; text: string }) {
  const on = reading.value === id;
  const toggle = () => {
    if (on) stopReading();
    else readAloud(id, text).catch((e) => showToast(errorText(e), true));
  };
  return (
    <IconButton label={on ? "Stop reading" : "Read aloud"} class={`read-aloud ${on ? "on" : ""}`} onClick={toggle}>
      {on ? <I.Stop size={12} /> : <I.Speaker size={15} />}
    </IconButton>
  );
}

function UserMessage({ chat, said }: { chat: string; said: Said }) {
  const files = said.attachments ?? [];
  return (
    <div class="user-said">
      {files.length > 0 && (
        <div class="sent-files">
          {files.map((f) =>
            f.kind === "image" ? (
              <SentPhoto chat={chat} file={f} />
            ) : (
              <button
                type="button"
                class="file-chip"
                title={`Open ${f.name}`}
                onClick={() => api.attachmentOpen(chat, f.name).catch(fail)}
              >
                <I.File size={15} />
                <span class="file-name">{f.name}</span>
                <span class="muted">{bytes(f.bytes)}</span>
              </button>
            ),
          )}
        </div>
      )}
      {said.text && <div class="user-msg">{said.text}</div>}
    </div>
  );
}

function SentPhoto({ chat, file }: { chat: string; file: Attachment }) {
  const [url, setUrl] = useState<string | null>(null);
  const [missing, setMissing] = useState(false);
  useEffect(() => {
    attach.photoUrl(chat, file.name).then(setUrl, () => setMissing(true));
  }, [chat, file.name]);
  return (
    <button
      type="button"
      class="sent-photo"
      title={`Open ${file.name}`}
      onClick={() => api.attachmentOpen(chat, file.name).catch(fail)}
    >
      {url ? <img src={url} alt={file.name} /> : <span class="photo-wait">{missing ? <I.Photo size={20} /> : <Spinner />}</span>}
    </button>
  );
}

/** Nothing is visibly happening: the model is between steps. */
function waiting(rest: Entry[]): boolean {
  const last = rest[rest.length - 1];
  if (!last) return true;
  if (last.k === "reasoning") return !last.live;
  if (last.k === "tool") return last.ok !== null && !last.approval;
  return last.k === "notice";
}

type Read = { id: string; text: string } | null;

function Steps({
  entries,
  chat,
  read,
  files,
}: {
  entries: Entry[];
  chat: LiveChat;
  read: Read;
  files: { path: string; note: string }[];
}) {
  // Tool rows in a row share one box.
  const blocks: (Entry | ToolEntry[])[] = [];
  for (const e of entries) {
    const prev = blocks[blocks.length - 1];
    if (e.k === "tool") {
      if (Array.isArray(prev)) prev.push(e);
      else blocks.push([e]);
    } else blocks.push(e);
  }
  return (
    <>
      {blocks.map((b) => {
        if (Array.isArray(b)) return <ToolGroup tools={b} chat={chat} />;
        switch (b.k) {
          case "reasoning":
            return <Thinking entry={b} />;
          case "text":
            return <Answer text={b.text} sources={b.sources} />;
          case "notice":
            return <div class="notice">{b.text}</div>;
          case "condensing":
            return (
              <div class="condensing">
                <Spinner size={12} /> Condensing the earlier part of this chat so it can go on…
              </div>
            );
          case "condensed":
            return <CondensedMark summary={b.summary} />;
          case "error":
            return (
              <div class="error-box">
                <I.Alert /> <span>{b.text}</span>
              </div>
            );
          case "stats":
            return (
              <>
                <WrittenFiles files={files} />
                <div class="answer-foot">
                  {read && <CopyButton text={shownAnswer(read.text)} label="Copy answer" />}
                  {read && <ReadAloud id={read.id} text={read.text} />}
                  <Stats entry={b} />
                </div>
              </>
            );
          default:
            return null;
        }
      })}
    </>
  );
}

function Thinking({ entry }: { entry: Extract<Entry, { k: "reasoning" }> }) {
  const [open, setOpen] = useState(false);
  const label = entry.live
    ? "Thinking…"
    : entry.ms !== undefined
      ? `Thought for ${entry.ms < 1500 ? "a moment" : `${Math.round(entry.ms / 1000)} seconds`}`
      : "Thoughts";
  return (
    <div class={`thinking ${entry.live ? "live" : ""}`}>
      <button type="button" class="thinking-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <I.Chevron class={open ? "rot" : ""} size={14} />
        <span>{label}</span>
      </button>
      {open && <div class="thinking-text">{entry.text.trim()}</div>}
    </div>
  );
}

/** Where the summary the model sees takes over from the chat above it. */
function CondensedMark({ summary }: { summary: string }) {
  const [open, setOpen] = useState(false);
  const html = useMemo(() => (open ? renderMarkdown(summary) : ""), [open, summary]);
  return (
    <div class="condensed">
      <button type="button" class="condensed-head" onClick={() => setOpen(!open)} aria-expanded={open}>
        <I.Chevron class={open ? "rot" : ""} size={14} />
        <span>Condensed: the model sees a summary of the chat above</span>
      </button>
      {open && <div class="condensed-summary md" dangerouslySetInnerHTML={{ __html: html }} />}
    </div>
  );
}

function Answer({ text, sources }: { text: string; sources?: SourceRef[] }) {
  const { body, sources: line } = useMemo(() => splitSources(text), [text]);
  const html = useMemo(() => withCopyButtons(renderMarkdown(body)), [body]);
  // The code blocks' Copy buttons are part of the HTML, so their clicks are handled here.
  const copyCode = (ev: MouseEvent) => {
    const button = (ev.target as Element).closest?.(".code-copy");
    const code = button?.parentElement?.querySelector("pre")?.textContent;
    if (!button || code == null) return;
    copyText(code.replace(/\n$/, "")).then(
      () => {
        button.textContent = "Copied";
        setTimeout(() => (button.textContent = "Copy"), 1500);
      },
      (e) => showToast(errorText(e), true),
    );
  };
  return (
    <div class="answer">
      <div class="md" onClick={copyCode} dangerouslySetInnerHTML={{ __html: html }} />
      {line && (
        <div class="sources">
          <I.BookOpen size={14} />
          <span>{linkSources(line, sources ?? [])}</span>
        </div>
      )}
    </div>
  );
}

/** The Sources line, each document it names a link that opens it (longer titles first, so
 *  "Water storage" is one link, not "Water" and the rest). */
function linkSources(line: string, refs: SourceRef[]) {
  const lower = line.toLowerCase();
  const spans: { at: number; end: number; source: SourceRef }[] = [];
  for (const source of [...refs].sort((a, b) => b.title.length - a.title.length)) {
    const title = source.title.toLowerCase();
    if (title.length < 3) continue;
    let at = lower.indexOf(title);
    while (at >= 0 && spans.some((s) => at < s.end && at + title.length > s.at)) at = lower.indexOf(title, at + 1);
    if (at >= 0) spans.push({ at, end: at + title.length, source });
  }
  spans.sort((a, b) => a.at - b.at);
  const out: (string | preact.JSX.Element)[] = [];
  let pos = 0;
  for (const s of spans) {
    out.push(line.slice(pos, s.at));
    out.push(<SourceLink source={s.source} text={line.slice(s.at, s.end)} />);
    pos = s.end;
  }
  out.push(line.slice(pos));
  return out;
}

function SourceLink({ source, text }: { source: SourceRef; text: string }) {
  const id = source.id;
  return id ? (
    <button
      type="button"
      class="source-link"
      title={`Read it in ${source.library}, at the part the answer used`}
      onClick={() => api.sourceWindow({ id, marks: source.marks ?? [], matched: source.matched ?? false }).catch(fail)}
    >
      {text}
    </button>
  ) : (
    <button
      type="button"
      class="source-link"
      title="Show the file"
      onClick={() => api.reveal(source.location).catch(fail)}
    >
      {text}
    </button>
  );
}

/** How much of the model's context this chat fills, as of its last answer; opens the details. */
function ContextMeter({ chat }: { chat: LiveChat | null }) {
  const [open, setOpen] = useState(false);
  const total = engine.value?.state === "ready" ? engine.value.context : 0;
  const used = chat?.contextUsed ?? 0;
  if (!chat || !total || !used) return null;
  const share = Math.min(1, used / total);
  const r = 6.5;
  const around = 2 * Math.PI * r;
  return (
    <div class="context-wrap">
      <button
        type="button"
        class={`context-meter ${share >= FULL ? "full" : ""}`}
        title={`${n(used)} of ${n(total)} tokens of the model's context used. Click for details.`}
        aria-haspopup="dialog"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
          <circle class="track" cx="8" cy="8" r={r} />
          <circle class="used" cx="8" cy="8" r={r} stroke-dasharray={`${share * around} ${around}`} transform="rotate(-90 8 8)" />
        </svg>
        <span>{percent(share)} of context</span>
      </button>
      {open && <ContextDetails chat={chat} total={total} onClose={() => setOpen(false)} />}
    </div>
  );
}

/** Past this share the meter shows the chat is nearly full. */
const FULL = 0.85;

const n = (x: number) => Math.round(x).toLocaleString();
const percent = (share: number) => (share > 0 && share < 0.01 ? "<1%" : `${Math.round(share * 100)}%`);

/** What fills the context, in the order it's sent, each with its own color. */
const PARTS: Record<ContextPartName, { label: string; hint: string }> = {
  instructions: { label: "Instructions and tools", hint: "Who Almanac is, your memory, your libraries and the tools it can use" },
  summary: { label: "Earlier chat, condensed", hint: "The summary the model sees in place of the start of the chat" },
  you: { label: "Your messages", hint: "What you've said in this chat" },
  answers: { label: "Answers", hint: "Almanac's answers, and the tools it asked for" },
  results: { label: "Library passages and tool results", hint: "What searches, documents, files and commands gave back" },
};

function ContextDetails({ chat, total, onClose }: { chat: LiveChat; total: number; onClose: () => void }) {
  const [report, setReport] = useState<ContextReport | null>(null);
  const [error, setError] = useState<string | null>(null);
  const box = useRef<HTMLDivElement>(null);
  const busy = chat.running;

  useEffect(() => {
    if (busy) return;
    let live = true;
    api.chatContext(chat.id).then(
      (r) => live && setReport(r),
      (e) => live && setError(errorText(e)),
    );
    return () => {
      live = false;
    };
  }, [chat.id, chat.contextUsed, busy]);

  // A click outside, or Escape, closes it.
  useEffect(() => {
    const down = (e: MouseEvent) => {
      if (!box.current?.parentElement?.contains(e.target as Node)) onClose();
    };
    const key = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("mousedown", down);
    document.addEventListener("keydown", key);
    return () => {
      document.removeEventListener("mousedown", down);
      document.removeEventListener("keydown", key);
    };
  }, [onClose]);

  const used = report?.used ?? chat.contextUsed;
  const left = Math.max(0, total - used);
  const about = report && !report.measured ? "about " : "";
  const parts = report?.parts.filter((p) => p.tokens > 0) ?? [];
  const summary = useMemo(() => (report?.summary ? renderMarkdown(report.summary) : ""), [report?.summary]);
  const describe = parts.map((p) => `${PARTS[p.part].label} ${n(p.tokens)}`).join(", ");

  return (
    <div class="context-pop" role="dialog" aria-label="Context" ref={box}>
      <div class="context-pop-head">
        <strong>Context</strong>
        <span class="muted small">{n(total)} tokens</span>
      </div>
      <p class="context-figure">
        <span class="context-share">{percent(Math.min(1, used / total))}</span> used
        <span class="muted">
          {" "}
          · {about}
          {n(used)} tokens · {n(left)} left
        </span>
      </p>
      {busy ? (
        <p class="muted small">The details show when it has answered.</p>
      ) : error ? (
        <p class="muted small">{error}</p>
      ) : !report ? (
        <div class="context-loading">
          <Spinner size={14} />
        </div>
      ) : (
        <>
          <div class="seg-bar" role="img" aria-label={`Of ${n(total)} tokens: ${describe}, ${n(left)} free`}>
            {parts.map((p) => (
              <span
                class="seg"
                style={{ flexGrow: p.tokens, background: `var(--ctx-${p.part})` }}
                title={`${PARTS[p.part].label}: about ${n(p.tokens)} tokens (${percent(p.tokens / total)})`}
              />
            ))}
            <span class="seg free" style={{ flexGrow: left }} title={`Free: ${n(left)} tokens`} />
          </div>
          <ul class="context-parts">
            {parts.map((p) => (
              <li title={PARTS[p.part].hint}>
                <span class="swatch" style={{ background: `var(--ctx-${p.part})` }} />
                <span class="name">{PARTS[p.part].label}</span>
                <span class="num">{n(p.tokens)}</span>
              </li>
            ))}
            <li>
              <span class="swatch free" />
              <span class="name">Free</span>
              <span class="num">{n(left)}</span>
            </li>
          </ul>
          {report.summary && (
            <details class="context-summary">
              <summary>The summary the model sees</summary>
              <div class="md" dangerouslySetInnerHTML={{ __html: summary }} />
            </details>
          )}
          <p class="muted small">
            {report.condense
              ? `When a chat reaches ${percent(report.condense_at / total)} (${n(report.condense_at)} tokens), the model sums up its earlier part and sees that summary in its place, so the chat can go on. You still see all of it.`
              : "Condensing is off: when the chat fills, its oldest parts are left out to make room."}
            {report.can_condense ? "" : " There's nothing to condense yet."}
          </p>
          <div class="context-actions">
            <Button
              small
              disabled={!report.can_condense}
              title={report.can_condense ? "" : "The chat is short enough to keep as it is."}
              onClick={() => {
                onClose();
                void condenseNow(chat.id);
              }}
            >
              Condense now
            </Button>
            <Button
              small
              kind="ghost"
              onClick={() => {
                onClose();
                page.value = "settings";
              }}
            >
              Settings
            </Button>
          </div>
        </>
      )}
    </div>
  );
}

function ToolGroup({ tools, chat }: { tools: ToolEntry[]; chat: LiveChat }) {
  return (
    <div class="tools">
      {tools.map((t) => (
        <ToolRow tool={t} chat={chat} />
      ))}
    </div>
  );
}

function ToolRow({ tool, chat }: { tool: ToolEntry; chat: LiveChat }) {
  const Icon = I.toolIcon(tool.name);
  const pending = tool.ok === null;
  const asking = tool.approval && !tool.approval.answer;
  return (
    <div class={`tool ${tool.ok === false ? "failed" : ""}`} data-tool={tool.name}>
      <div class="tool-line">
        <Icon size={15} class="tool-icon" />
        <span class={`tool-summary ${tool.name === "run_command" ? "mono" : ""}`}>{tool.summary}</span>
        <span class="tool-status">
          {pending && !asking && chat.running && <Spinner size={12} />}
          {tool.ok === false && <I.X size={14} class="bad" />}
        </span>
      </div>
      {tool.result && (
        <div class="tool-result">
          <span>{tool.result}</span>
          {tool.change !== null && tool.ok && (
            tool.undone ? (
              <span class="muted small"> · undone</span>
            ) : (
              <button type="button" class="link-btn" onClick={() => undo(chat.id, tool.id, tool.change!)}>
                <I.Undo size={12} /> Undo
              </button>
            )
          )}
        </div>
      )}
      {tool.approval &&
        (asking ? (
          <ApprovalCard tool={tool} chat={chat} />
        ) : (
          // A plain "allowed" says nothing once the step has finished.
          (tool.approval.answer !== "once" || pending) && <Answered tool={tool} />
        ))}
    </div>
  );
}

function Answered({ tool }: { tool: ToolEntry }) {
  const a = tool.approval!;
  const label =
    a.answer === "once"
      ? "Allowed"
      : a.answer === "always"
        ? a.action.kind === "run_command"
          ? "Allowed, and commands are allowed for the rest of this chat"
          : "Allowed, and file changes are allowed for the rest of this chat"
        : a.message
          ? `Declined: “${a.message}”`
          : "Declined";
  return <div class={`answered ${a.answer === "deny" ? "no" : ""}`}>{label}</div>;
}

function approvalTitle(a: Action): string {
  switch (a.kind) {
    case "write_file":
      return a.new_file ? "Create this file?" : "Replace this file?";
    case "edit_file":
      return "Make this change?";
    case "run_command":
      return "Run this command?";
  }
}

function ApprovalCard({ tool, chat }: { tool: ToolEntry; chat: LiveChat }) {
  const a = tool.approval!;
  const [denying, setDenying] = useState(false);
  const [why, setWhy] = useState("");
  const action = a.action;
  const always = action.kind === "run_command" ? "Allow commands in this chat" : "Allow changes in this chat";
  return (
    <div class={`approval ${action.kind === "run_command" && (!action.sandboxed || action.destructive) ? "danger" : ""}`}>
      <div class="approval-title">
        <I.Shield size={15} />
        <span>{approvalTitle(action)}</span>
      </div>
      <ActionDetail action={action} />
      {denying ? (
        <form
          class="deny-form"
          onSubmit={(e) => {
            e.preventDefault();
            answer(chat.id, a.id, "deny", why.trim() || null);
          }}
        >
          <input
            class="input"
            autoFocus
            placeholder="What should it do instead? (optional)"
            value={why}
            onInput={(e) => setWhy(e.currentTarget.value)}
          />
          <Button kind="danger" type="submit">
            Decline
          </Button>
          <Button kind="ghost" onClick={() => setDenying(false)}>
            Back
          </Button>
        </form>
      ) : (
        <div class="approval-actions">
          <Button kind="primary" onClick={() => answer(chat.id, a.id, "once", null)}>
            Allow
          </Button>
          {(action.kind !== "run_command" || (action.sandboxed && !action.destructive)) && (
            <Button onClick={() => answer(chat.id, a.id, "always", null)}>{always}</Button>
          )}
          <span class="spacer" />
          <Button kind="ghost" onClick={() => setDenying(true)}>
            Decline…
          </Button>
        </div>
      )}
    </div>
  );
}

function ActionDetail({ action }: { action: Action }) {
  const [full, setFull] = useState(false);
  switch (action.kind) {
    case "run_command": {
      const notes = [
        `in ${shortPath(action.cwd)}`,
        ...(action.sandboxed
          ? ["sandboxed", action.network ? "can use the internet" : "no internet"]
          : ["No sandbox. This command can access your files and the internet with your permissions."]),
      ];
      return (
        <>
          <pre class="code-block">{action.command}</pre>
          <div class="approval-notes">
            {action.destructive && (
              <span class="warn">
                <I.Alert size={13} /> This looks like it deletes or overwrites files.
              </span>
            )}
            <span>{notes.join(" · ")}</span>
          </div>
        </>
      );
    }
    case "write_file": {
      const lines = action.content.split("\n");
      const shown = full ? lines : lines.slice(0, 14);
      return (
        <>
          <div class="approval-path mono">{shortPath(action.path)}</div>
          <pre class="code-block">{shown.join("\n")}</pre>
          {lines.length > 14 && (
            <button type="button" class="link-btn" onClick={() => setFull(!full)}>
              {full ? "Show less" : `Show all ${lines.length} lines`}
            </button>
          )}
        </>
      );
    }
    case "edit_file":
      return (
        <>
          <div class="approval-path mono">{shortPath(action.path)}</div>
          <pre class="code-block diff">
            {action.old_text.split("\n").map((l) => (
              <div class="del">- {l}</div>
            ))}
            {action.new_text.split("\n").map((l) => (
              <div class="add">+ {l}</div>
            ))}
          </pre>
        </>
      );
  }
}

function Stats({ entry }: { entry: Extract<Entry, { k: "stats" }> }) {
  const s = entry.stats;
  const parts: string[] = [];
  if (s.cancelled) parts.push("Stopped");
  if (s.cut_off) parts.push("The answer hit the length limit");
  if (s.tokens_per_second > 0) parts.push(`${Math.round(s.tokens_per_second)} tokens/s`);
  if (!parts.length) return null;
  return <div class="stats">{parts.join(" · ")}</div>;
}

const MODES: { value: Mode; label: string; hint: string }[] = [
  { value: "ask", label: "Ask first", hint: "Asks before changing files or running commands" },
  { value: "auto", label: "Auto", hint: "Can change writable files without asking. Commands still ask if they look destructive or have no sandbox." },
  { value: "read-only", label: "Read-only", hint: "Can read, but not change files" },
];

const tooMany = () => showToast(`A message can have ${attach.MAX_ATTACHMENTS} attachments at most.`, true);

function Composer() {
  const chat = current.value;
  const [text, setText] = useState("");
  const [dragging, setDragging] = useState(false);
  const [hearing, setHearing] = useState(false);
  const [setup, setSetup] = useState(false);
  const box = useRef<HTMLTextAreaElement>(null);
  const rec = recording.value;
  const running = chat?.running ?? false;
  const mode = chat?.mode ?? draft.value.mode;
  const workdir = chat ? chat.workdir : draft.value.workdir;
  const key = chat?.id ?? "";
  const files = attach.pending.value[key] ?? [];
  const reading = files.some((f) => !f.id && !f.error);
  const canSend = ready.value && !running && !reading && (text.trim().length > 0 || files.some((f) => f.id));

  // Files dropped on the window are attached to the message.
  const keyRef = useRef(key);
  keyRef.current = key;
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void api
      .onFileDrag((e) => {
        if (page.value !== "chat") return;
        setDragging(e.type === "over");
        if (e.type === "drop") attach.addPaths(keyRef.current, e.paths, tooMany);
      })
      .then((f) => (gone ? f() : (off = f)));
    return () => {
      gone = true;
      off?.();
    };
  }, []);

  useEffect(() => box.current?.focus(), [chat?.id]);
  useEffect(() => void loadVoice(), [voiceChanged.value]);
  // Leaving the chat throws away a recording in progress.
  useEffect(() => () => cancelRecording(), [chat?.id]);
  // The recording's clock.
  const [, tick] = useState(0);
  useEffect(() => {
    if (!rec) return;
    const t = setInterval(() => tick((n) => n + 1), 500);
    return () => clearInterval(t);
  }, [!!rec]);
  useLayoutEffect(() => {
    const el = box.current;
    if (!el) return;
    el.style.height = "auto";
    el.style.height = Math.min(el.scrollHeight, Math.round(window.innerHeight * 0.4)) + "px";
  }, [text]);

  const submit = () => {
    if (!canSend) return;
    const t = text;
    setText("");
    send(t);
  };
  const pickFiles = async () => {
    const paths = await api.pickFiles("Attach files or photos");
    if (paths.length) attach.addPaths(key, paths, tooMany);
    box.current?.focus();
  };
  const mic = async () => {
    if (recording.value) {
      const audio = stopRecording();
      if (!audio) return showToast("That was too short to write down.", true);
      setHearing(true);
      try {
        const words = await api.voiceTranscribe(audio);
        if (words) setText((t) => (t.trim() ? `${t.replace(/\s+$/, "")} ` : "") + words);
        else showToast("No words were heard in that recording.", true);
      } catch (e) {
        fail(e);
      } finally {
        setHearing(false);
        box.current?.focus();
      }
      return;
    }
    const v = voice.value ?? (await loadVoice());
    if (!v || v.listen.kind === "none") return setSetup(true);
    stopReading();
    try {
      await startRecording(() => void mic());
    } catch (e) {
      showToast(micError(e), true);
    }
  };
  const pickFolder = async () => {
    const dir = await api.pickFolder("Choose a folder for this chat to work in");
    if (dir) setWorkdir(dir);
  };
  const e = engine.value;
  const condensing = chat?.entries[chat.entries.length - 1]?.k === "condensing";
  const placeholder =
    e?.state === "loading"
      ? "The model is loading…"
      : condensing
        ? "Condensing… (Esc to stop)"
        : running
          ? "Answering… (Esc to stop)"
          : "Ask anything";

  return (
    <div class="composer-wrap">
      {dragging && (
        <div class="drop-veil" aria-hidden="true">
          <div>
            <I.Paperclip size={22} />
            <p>Drop to attach to your message</p>
          </div>
        </div>
      )}
      <div class="composer">
        {files.length > 0 && (
          <div class="pending-files">
            {files.map((f) => (
              <PendingFile file={f} onRemove={() => attach.remove(key, f.key)} />
            ))}
          </div>
        )}
        <textarea
          ref={box}
          rows={1}
          value={text}
          placeholder={placeholder}
          onInput={(ev) => setText(ev.currentTarget.value)}
          onPaste={(ev) => {
            const pasted = [...(ev.clipboardData?.files ?? [])];
            if (pasted.length) {
              ev.preventDefault();
              attach.addFiles(key, pasted, tooMany);
            }
          }}
          onKeyDown={(ev) => {
            if (ev.key === "Enter" && !ev.shiftKey && !ev.isComposing) {
              ev.preventDefault();
              if (recording.value) return void mic();
              submit();
            }
            if (ev.key === "Escape" && recording.value) {
              ev.preventDefault();
              ev.stopPropagation();
              cancelRecording();
            }
          }}
          aria-label="Message"
        />
        <div class="composer-bar">
          <IconButton label="Attach files or photos" class="attach-btn" onClick={pickFiles} disabled={running}>
            <I.Paperclip size={16} />
          </IconButton>
          <label class="select-wrap" title={MODES.find((m) => m.value === mode)?.hint}>
            <I.Shield size={14} />
            <select
              disabled={running}
              value={mode}
              onChange={(ev) => {
                const next = ev.currentTarget.value as Mode;
                // Keep showing the enforced mode until the backend accepts the change.
                ev.currentTarget.value = mode;
                setMode(next);
              }}
              aria-label="Permissions"
            >
              {MODES.map((m) => (
                <option value={m.value}>{m.label}</option>
              ))}
            </select>
          </label>
          {workdir ? (
            <span class="chip" title={`Working in ${workdir}: it can read and change files here`}>
              <I.Folder size={14} />
              <button type="button" class="chip-name" onClick={pickFolder} disabled={running}>
                {baseName(workdir)}
              </button>
              <button type="button" class="chip-x" aria-label="Stop working in this folder" onClick={() => setWorkdir(null)} disabled={running}>
                <I.X size={12} />
              </button>
            </span>
          ) : (
            <button type="button" class="chip chip-add" onClick={pickFolder} disabled={running}>
              <I.Folder size={14} /> Work in a folder…
            </button>
          )}
          <span class="spacer" />
          {rec && (
            <span class="rec-time" aria-live="polite">
              <span class="rec-dot" style={{ transform: `scale(${1 + Math.min(1, rec.level * 4) * 0.6})` }} />
              {clock(Date.now() - rec.started)}
              <button type="button" class="link-btn" onClick={() => cancelRecording()}>
                Cancel
              </button>
            </span>
          )}
          {hearing ? (
            <span class="mic-btn busy" title="Writing down what you said…">
              <Spinner size={14} />
            </span>
          ) : (
            <IconButton
              label={rec ? "Stop and write it down (Enter)" : "Speak your message"}
              class={`mic-btn ${rec ? "on" : ""}`}
              onClick={() => void mic()}
              disabled={running && !rec}
            >
              <I.Mic size={16} />
            </IconButton>
          )}
          {running ? (
            <IconButton label="Stop (Esc)" class="send stop" onClick={stop}>
              <I.Stop size={14} />
            </IconButton>
          ) : (
            <IconButton label="Send (Enter)" class="send" onClick={submit} disabled={!canSend}>
              <I.ArrowUp size={16} />
            </IconButton>
          )}
        </div>
      </div>
      {setup && voice.value?.listen.kind === "none" && <VoiceSetup onClose={() => setSetup(false)} />}
      {e && e.state === "ready" && !e.vision && files.some((f) => f.kind === "image") && (
        <div class="composer-note">
          {e.vision_failed
            ? "The model's image support didn't load, so it can't see photos: it gets only their names."
            : "The model in use can't see photos: it gets only their names."}{" "}
          <button type="button" class="link-btn" onClick={() => (page.value = "settings")}>
            {e.vision_failed ? "Settings" : "Add image support"}
          </button>
        </div>
      )}
      {e && e.state === "ready" && !e.tools && (
        <div class="composer-note">
          This model can't use tools: it answers from the libraries, but can't work with files or commands.{" "}
          <button type="button" class="link-btn" onClick={() => (page.value = "settings")}>
            Choose another model
          </button>
        </div>
      )}
      {info.value?.sandbox === "none" && (
        <div class="composer-note">
          {mode === "read-only"
            ? "No sandbox on this computer. Read-only blocks commands."
            : "No sandbox on this computer. Approve each command separately."}
        </div>
      )}
    </div>
  );
}

function clock(ms: number): string {
  const s = Math.floor(ms / 1000);
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
}

/** What to say when the microphone can't be used. */
function micError(e: unknown): string {
  const name = e instanceof DOMException ? e.name : "";
  if (name === "NotAllowedError" || name === "SecurityError") {
    const where =
      info.value?.platform === "macos"
        ? "System Settings, under Privacy & Security, then Microphone"
        : info.value?.platform === "windows"
          ? "Windows Settings, under Privacy & security, then Microphone"
          : "this computer's privacy settings";
    return `Almanac isn't allowed to use the microphone. You can allow it in ${where}.`;
  }
  if (name === "NotFoundError") return "There's no microphone to record with.";
  return `The microphone didn't start: ${errorText(e)}`;
}

/** Shown when the microphone is clicked and nothing can write down speech yet. */
function VoiceSetup({ onClose }: { onClose: () => void }) {
  const v = voice.value;
  const [progress, setProgress] = useState<number | null>(null);
  if (!v) return null;
  const apple = v.apple;
  const model = v.catalog.find((m) => m.task === "listen" && !m.installed);
  const job = model ? packJobs.value[`voice:${model.id}`] : undefined;
  const getApple = async () => {
    setProgress(0);
    try {
      voice.value = await api.voiceAppleInstall(setProgress);
      showToast("macOS has its speech model. Click the microphone to speak.");
      onClose();
    } catch (e) {
      fail(e);
    } finally {
      setProgress(null);
    }
  };
  return (
    <div class="composer-note voice-setup">
      {apple?.available && (apple.status === "supported" || apple.status === "downloading") ? (
        progress !== null ? (
          <span>Getting macOS's speech model… {Math.round(progress * 100)}%</span>
        ) : (
          <span>
            To write down what you say, macOS needs its speech model for {languageName(apple.locale)}, from Apple. It
            runs on this Mac, and what you say stays on it.{" "}
            <button type="button" class="link-btn" onClick={getApple}>
              Get it
            </button>
          </span>
        )
      ) : job && model ? (
        <JobProgress job={job} onStop={() => api.voiceCancel(model.id).catch(fail)} />
      ) : model ? (
        <span>
          To write down what you say, Almanac needs a speech model.{" "}
          <button type="button" class="link-btn" onClick={() => downloadVoice(model.id, model.name)}>
            Download {model.name} ({bytes(model.size)})
          </button>
        </span>
      ) : (
        <span>To write down what you say, choose how in Settings.</span>
      )}{" "}
      <button type="button" class="link-btn" onClick={() => (page.value = "settings")}>
        Settings
      </button>
      <button type="button" class="chip-x" aria-label="Close" onClick={onClose}>
        <I.X size={12} />
      </button>
    </div>
  );
}

function PendingFile({ file: f, onRemove }: { file: attach.Pending; onRemove: () => void }) {
  const state = f.error ? "error" : f.id ? "ready" : "reading";
  return (
    <div class={`pending-file ${state}`} title={f.error ?? f.name}>
      {f.preview ? (
        <img class="pending-thumb" src={f.preview} alt="" />
      ) : (
        <span class="pending-thumb icon-thumb">
          {state === "reading" ? <Spinner /> : f.error ? <I.Alert size={16} /> : f.kind === "image" ? <I.Photo size={16} /> : <I.File size={16} />}
        </span>
      )}
      <span class="pending-text">
        <span class="file-name">{f.name}</span>
        <span class={f.error ? "pending-error" : "muted"}>
          {f.error ? f.error : state === "reading" ? "Reading…" : bytes(f.bytes)}
        </span>
      </span>
      <button type="button" class="chip-x" aria-label={`Remove ${f.name}`} onClick={onRemove}>
        <I.X size={12} />
      </button>
    </div>
  );
}
