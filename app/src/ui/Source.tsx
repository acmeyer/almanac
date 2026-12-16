// The source window: the library document an answer cited, scrolled to the part it drew on, which
// is marked (or failing that, what was read of it), with a way to open where it came from (one's
// own file, or a pack document's web page).

import { useEffect, useLayoutEffect, useMemo, useRef, useState } from "preact/hooks";

import { api, errorText, type SourceDocument, type SourceShow } from "../api";
import { renderMarkdown } from "../markdown";
import { Button, Spinner } from "./common";
import * as I from "./icons";

export function SourceWindow({ first }: { first: SourceShow }) {
  const [show, setShow] = useState(first);
  const id = show.id;
  const [doc, setDoc] = useState<SourceDocument | null>(null);
  const [error, setError] = useState<string | null>(null);

  // Another source clicked while this window is open.
  useEffect(() => {
    let off: (() => void) | undefined;
    void api.onSource(setShow).then((f) => (off = f));
    return () => off?.();
  }, []);

  useEffect(() => {
    let live = true;
    setDoc(null);
    setError(null);
    api
      .sourceDocument(id)
      .then((d) => {
        if (!live) return;
        setDoc(d);
        void api.setWindowTitle(d.title).catch(() => {});
      })
      .catch((e) => live && setError(errorText(e)));
    return () => {
      live = false;
    };
  }, [id]);

  // Links in the text open in the browser, never in this window.
  useEffect(() => {
    const onClick = (e: MouseEvent) => {
      const a = (e.target as HTMLElement).closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a) return;
      e.preventDefault();
      if (/^https?:\/\//i.test(a.href)) api.openUrl(a.href).catch((err) => setError(errorText(err)));
    };
    document.addEventListener("click", onClick);
    return () => document.removeEventListener("click", onClick);
  }, []);

  if (error) {
    return (
      <div class="source-window">
        <div class="source-message">
          <I.Alert size={20} />
          <p>{error}</p>
        </div>
      </div>
    );
  }
  if (!doc) {
    return (
      <div class="source-window">
        <div class="source-message">
          <Spinner size={16} />
        </div>
      </div>
    );
  }
  return <Document doc={doc} show={show} onError={setError} />;
}

/** What a marked passage is: the one the answer drew on most, another it drew on, what was read
 *  of the document (when the answer can't be traced to a passage), or where reading started (a
 *  chat saved before marks were kept). */
function markLabel(show: SourceShow, doc: SourceDocument, id: string, first: string | undefined) {
  const page = doc.page ? `, from page ${doc.page}` : "";
  if (show.matched) return id === doc.id ? `The part the answer used${page}` : "The answer used this too";
  if (show.marks.length) return id === first ? `What Almanac looked at${page}` : null;
  return `Where Almanac started reading${page}`;
}

function Document({ doc, show, onError }: { doc: SourceDocument; show: SourceShow; onError: (e: string) => void }) {
  const cited = useRef<HTMLElement>(null);
  useLayoutEffect(() => {
    cited.current?.scrollIntoView({ block: "start" });
  }, [doc]);

  const where = [doc.library, doc.source].filter(Boolean).join(" · ");
  const firstMarked = doc.passages.find((p) => show.marks.includes(p.id))?.id;
  const open = () => api.sourceOpen(doc.id).catch((e) => onError(errorText(e)));
  const file = doc.file;
  return (
    <div class="source-window">
      <header class="source-head">
        <div class="source-meta">
          <p class="source-where">{where}</p>
          <h1>{doc.title}</h1>
        </div>
        <div class="source-actions">
          {file ? (
            <>
              <Button small onClick={open}>
                <I.File size={14} /> Open the file
              </Button>
              <Button small kind="ghost" onClick={() => api.reveal(file).catch((e) => onError(errorText(e)))}>
                <I.Folder size={14} /> Show in folder
              </Button>
            </>
          ) : (
            doc.url && (
              <Button small onClick={open} title={`${doc.url} (needs the internet)`}>
                <I.Globe size={14} /> Open the web page
              </Button>
            )
          )}
        </div>
      </header>
      <div class="scroller">
        <article class="source-body">
          {doc.more_before && <p class="source-gap">Earlier parts of this document aren't shown.</p>}
          {doc.passages.map((p, i) => {
            const heading = p.heading && p.heading !== doc.passages[i - 1]?.heading ? p.heading : "";
            const marked = show.marks.length ? show.marks.includes(p.id) : p.id === doc.id;
            const label = marked ? markLabel(show, doc, p.id, firstMarked) : null;
            return (
              <section class={`source-passage ${marked ? "cited" : ""}`} ref={p.id === doc.id ? cited : undefined}>
                {heading && <h2>{heading}</h2>}
                {label && (
                  <p class="cited-label">
                    <I.BookOpen size={13} /> {label}
                  </p>
                )}
                <Passage text={p.text} />
              </section>
            );
          })}
          {doc.more_after && <p class="source-gap">Later parts of this document aren't shown.</p>}
          {doc.license && <p class="source-license">License: {doc.license}</p>}
        </article>
      </div>
    </div>
  );
}

function Passage({ text }: { text: string }) {
  const html = useMemo(() => renderMarkdown(text), [text]);
  return <div class="md" dangerouslySetInnerHTML={{ __html: html }} />;
}
