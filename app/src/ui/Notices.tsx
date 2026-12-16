// Notes about other chats: one finished or needs your OK while you were looking elsewhere in
// Almanac. Clicking a note opens its chat.

import { dismiss, noticeText, notices, openNotice } from "../notify";
import { IconButton } from "./common";
import * as I from "./icons";

export function Notices() {
  const list = notices.value;
  if (list.length === 0) return null;
  return (
    <div class="notices" role="status" aria-live="polite">
      {list.map((n) => (
        <div class={`notice-card ${n.why}`} key={n.id}>
          <button type="button" class="notice-main" onClick={() => openNotice(n)}>
            <span class={`chat-mark ${n.why === "waiting" ? "waiting" : n.why === "error" ? "error" : ""}`} />
            <span class="notice-text">
              <strong>{n.title}</strong>
              <span>{noticeText(n.why)}</span>
            </span>
            <span class="notice-open">Open</span>
          </button>
          <IconButton label="Dismiss" onClick={() => dismiss(n.id)}>
            <I.X size={13} />
          </IconButton>
        </div>
      ))}
    </div>
  );
}
