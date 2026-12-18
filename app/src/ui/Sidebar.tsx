// The sidebar: new chat, saved chats by date, and the way to libraries and settings.

import { useState } from "preact/hooks";

import type { ChatSummary } from "../api";
import {
  activity,
  appUpdate,
  chatList,
  chats,
  currentId,
  deleteChat,
  exportChat,
  newChat,
  openChat,
  page,
  renameChat,
  unread,
  type Page,
} from "../store";
import { confirm, IconButton, Spinner } from "./common";
import * as I from "./icons";

/** Chat ids start with when they were made: YYYY-MM-DD-HHMMSS. */
function day(id: string): Date | null {
  const m = id.match(/^(\d{4})-(\d{2})-(\d{2})/);
  return m ? new Date(+m[1], +m[2] - 1, +m[3]) : null;
}

function groups(list: ChatSummary[]): [string, ChatSummary[]][] {
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  const daysAgo = (d: Date) => Math.round((today.getTime() - d.getTime()) / 86_400_000);
  const out = new Map<string, ChatSummary[]>();
  for (const c of list) {
    const d = day(c.id);
    const n = d ? daysAgo(d) : 0;
    const label =
      n <= 0
        ? "Today"
        : n === 1
          ? "Yesterday"
          : n < 7
            ? "Previous 7 days"
            : n < 30
              ? "Previous 30 days"
              : d!.toLocaleDateString(undefined, { month: "long", year: "numeric" });
    if (!out.has(label)) out.set(label, []);
    out.get(label)!.push(c);
  }
  return [...out.entries()];
}

export function Sidebar() {
  const list = chatList.value;
  return (
    <aside class="sidebar">
      <div class="sidebar-top" data-tauri-drag-region>
        <div class="brand" data-tauri-drag-region>
          <I.Moon size={17} />
          <span>Almanac</span>
        </div>
        <IconButton label="New chat (⌘N)" onClick={newChat}>
          <I.Compose size={17} />
        </IconButton>
      </div>
      <nav class="chat-list" aria-label="Chats">
        {list.length === 0 && <p class="muted small pad">Your chats will appear here.</p>}
        {groups(list).map(([label, items]) => (
          <div class="chat-group">
            <div class="group-label">{label}</div>
            {items.map((c) => (
              <ChatLink chat={c} />
            ))}
          </div>
        ))}
      </nav>
      <div class="sidebar-bottom">
        {(appUpdate.value.state === "available" || appUpdate.value.state === "ready") && (
          <button type="button" class="nav-item update-note" onClick={() => (page.value = "settings")}>
            <span class="dot ok" />
            <span>{appUpdate.value.state === "ready" ? "Restart to update" : `Almanac ${appUpdate.value.info.version} is available`}</span>
          </button>
        )}
        <NavItem to="libraries" label="Libraries">
          <I.Books size={16} />
        </NavItem>
        <NavItem to="settings" label="Settings">
          <I.Gear size={16} />
        </NavItem>
      </div>
    </aside>
  );
}

function NavItem({ to, label, children }: { to: Page; label: string; children: preact.ComponentChildren }) {
  const on = page.value === to;
  return (
    <button type="button" class={`nav-item ${on ? "on" : ""}`} onClick={() => (page.value = on ? "chat" : to)} aria-current={on}>
      {children}
      <span>{label}</span>
    </button>
  );
}

function ChatLink({ chat }: { chat: ChatSummary }) {
  const [editing, setEditing] = useState(false);
  const on = page.value === "chat" && currentId.value === chat.id;
  const live = chats.value[chat.id];
  const doing = activity(live);
  const fresh = !on && unread.value[chat.id];
  const state = doing?.waiting ? "waiting" : doing ? "working" : fresh ? "unread" : "";
  const remove = async (e: Event) => {
    e.stopPropagation();
    if (await confirm("Delete this chat?", `“${chat.title || "Untitled"}” will be deleted. Files it changed stay as they are.`, "Delete", true)) {
      deleteChat(chat.id);
    }
  };
  if (editing) {
    return (
      <input
        class="chat-rename"
        autoFocus
        value={chat.title}
        onBlur={(e) => {
          setEditing(false);
          renameChat(chat.id, e.currentTarget.value);
        }}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") setEditing(false);
        }}
        aria-label="Chat title"
      />
    );
  }
  return (
    <div
      class={`chat-link ${on ? "on" : ""} ${state}`}
      role="button"
      tabIndex={0}
      onClick={() => openChat(chat.id)}
      onDblClick={() => setEditing(true)}
      onKeyDown={(e) => e.key === "Enter" && openChat(chat.id)}
      title={chat.title}
    >
      <span class="chat-link-text">
        <span class="chat-link-title">{chat.title || "Untitled"}</span>
        {doing ? (
          <span class="chat-link-status" aria-live="polite">
            {doing.text}
          </span>
        ) : (
          fresh && <span class="chat-link-status">{fresh === "error" ? "Stopped with an error" : "New answer"}</span>
        )}
      </span>
      {state === "working" ? (
        <Spinner size={12} />
      ) : (
        state && <span class={`chat-mark ${state} ${fresh === "error" ? "error" : ""}`} aria-hidden="true" />
      )}
      <span class="chat-link-actions">
        <IconButton
          label="Rename"
          onClick={(e: Event) => {
            e.stopPropagation();
            setEditing(true);
          }}
        >
          <I.Pencil size={13} />
        </IconButton>
        <IconButton
          label="Export"
          onClick={(e: Event) => {
            e.stopPropagation();
            exportChat(chat.id);
          }}
        >
          <I.Export size={13} />
        </IconButton>
        <IconButton label="Delete" onClick={remove}>
          <I.Trash size={13} />
        </IconButton>
      </span>
    </div>
  );
}
