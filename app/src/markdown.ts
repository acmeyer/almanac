// Answers are Markdown. HTML in them is shown as text, never run: an answer can quote a
// document, and the window can do things (approve changes) that a document mustn't.

import DOMPurify from "dompurify";
import { Marked } from "marked";

function escape(text: string): string {
  return text.replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]!);
}

const marked = new Marked({
  gfm: true,
  breaks: false,
  renderer: {
    html({ text }) {
      return escape(text);
    },
    // Images would be fetched from the network (and the window allows none): show the text.
    image({ text, href }) {
      return escape(text || href);
    },
  },
});

export function renderMarkdown(source: string): string {
  const html = marked.parse(source, { async: false }) as string;
  return DOMPurify.sanitize(html, {
    FORBID_TAGS: ["style", "img", "form", "input", "button", "iframe"],
    FORBID_ATTR: ["style"],
  });
}

/** Splits a closing "Sources: …" line from an answer, to show it apart. An answer from the
 *  model's own knowledge ("Sources: none (from my own knowledge)") has no sources to show, so
 *  that line is dropped, as is the start of one still being written ("Sources: no"). */
export function splitSources(text: string): { body: string; sources: string | null } {
  const m = text.match(/\n\s*\**Sources?\**:\**\s*([^\n]+)\s*$/i);
  if (!m || m.index === undefined) {
    // While an answer is written, its last line may be the start of one ("Sour"): hold it back.
    const partial = text.match(/\n\s*\**(Sou|Sour|Sourc|Source|Sources?:?)\**\s*$/i);
    return { body: partial?.index === undefined ? text : text.slice(0, partial.index), sources: null };
  }
  const line = m[1].trim();
  const none = /^[(*_\s]*none\b/i.test(line) || "none".startsWith(line.toLowerCase());
  return { body: text.slice(0, m.index), sources: none ? null : line };
}

/** An answer as the window shows it, for copying: its text, then its Sources line if it has one. */
export function shownAnswer(text: string): string {
  const { body, sources } = splitSources(text);
  return sources ? `${body.trimEnd()}\n\nSources: ${sources}` : body.trim();
}

/** Gives each code block in rendered answer HTML a Copy button (see `Answer`). */
export function withCopyButtons(html: string): string {
  return html
    .replace(/<pre(\s[^>]*)?>/g, (pre) => `<div class="code-wrap"><button type="button" class="code-copy" aria-label="Copy code">Copy</button>${pre}`)
    .replace(/<\/pre>/g, "</pre></div>");
}
