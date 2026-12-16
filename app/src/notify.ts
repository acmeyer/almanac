// Telling the person a chat finished or needs their OK while they look at something else: a note
// in the window while they're in Almanac, a system notification while they're in another app,
// and the number of chats waiting for them on the dock icon.
//
// Nothing here reads the store's state at load: the store imports this module, so it isn't ready
// yet. `startNotifications` runs once the app has started.

import { effect, signal } from "@preact/signals";

import { api } from "./api";
import { activity, chats, currentId, focused, openChat, page, shown, unread } from "./store";

export type Why = "answer" | "error" | "waiting";

export interface Notice {
  id: number;
  chat: string;
  title: string;
  why: Why;
}

/** The notes shown in the window, oldest first. */
export const notices = signal<Notice[]>([]);

/** The person's setting: system notifications while they're in another app. */
export const notifyOn = signal(true);

const SAID: Record<Why, string> = {
  answer: "has a new answer",
  error: "stopped with an error",
  waiting: "needs your OK to go on",
};

export function noticeText(why: Why): string {
  return SAID[why];
}

let next = 1;

/** A chat the person isn't looking at finished, or needs them. */
export function tell(chat: string, title: string, why: Why) {
  const name = title.trim() || "A chat";
  if (focused.value) {
    const n: Notice = { id: next++, chat, title: name, why };
    // One note per chat, the newest, and no more than three at once.
    notices.value = [...notices.value.filter((x) => x.chat !== chat), n].slice(-3);
    setTimeout(() => dismiss(n.id), why === "waiting" ? 15000 : 9000);
  } else if (notifyOn.value) {
    const body = SAID[why][0].toUpperCase() + SAID[why].slice(1) + ".";
    api.notify(name, body, chat).catch(() => {});
  }
}

export function dismiss(id: number) {
  if (notices.value.some((n) => n.id === id)) notices.value = notices.value.filter((n) => n.id !== id);
}

/** Opens the chat a note is about. */
export function openNotice(n: Notice) {
  dismiss(n.id);
  void openChat(n.chat);
}

export function startNotifications() {
  // A chat on screen needs no note.
  effect(() => {
    const id = currentId.value;
    if (focused.value && page.value === "chat" && id && notices.value.some((n) => n.chat === id)) {
      notices.value = notices.value.filter((n) => n.chat !== id);
    }
  });
  // The dock icon counts the chats waiting for the person: new answers, and OKs to give.
  let badge = -1;
  effect(() => {
    const ids = new Set(Object.keys(unread.value));
    for (const c of Object.values(chats.value)) {
      if (activity(c)?.waiting && !shown(c.id)) ids.add(c.id);
    }
    if (ids.size !== badge) {
      badge = ids.size;
      api.setBadge(badge).catch(() => {});
    }
  });
}
