// The window: sidebar, and the page shown beside it.

import { useEffect } from "preact/hooks";

import { api } from "../api";
import { current, engine, fail, info, newChat, onboarding, page, stop } from "../store";
import { ChatPane } from "./Chat";
import { ConfirmHost, Spinner, Toast } from "./common";
import { Notices } from "./Notices";
import { Welcome, WorkspaceError } from "./Engine";
import { Libraries } from "./Libraries";
import { Settings } from "./Settings";
import { Sidebar } from "./Sidebar";

export function App() {
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      const mod = e.metaKey || e.ctrlKey;
      if (mod && e.key.toLowerCase() === "n") {
        e.preventDefault();
        newChat();
      } else if (mod && e.key === ",") {
        e.preventDefault();
        page.value = "settings";
      } else if (e.key === "Escape" && current.value?.running && !document.querySelector(".modal")) {
        stop();
      }
    };
    // Links in answers open in the browser, never in this window.
    const onClick = (e: MouseEvent) => {
      const a = (e.target as HTMLElement).closest?.("a[href]") as HTMLAnchorElement | null;
      if (!a) return;
      e.preventDefault();
      if (/^https?:\/\//i.test(a.href)) api.openUrl(a.href).catch(fail);
    };
    window.addEventListener("keydown", onKey);
    document.addEventListener("click", onClick);
    return () => {
      window.removeEventListener("keydown", onKey);
      document.removeEventListener("click", onClick);
    };
  }, []);

  const i = info.value;
  if (!i) {
    return (
      <div class="loading-screen" data-tauri-drag-region>
        <Spinner size={20} />
      </div>
    );
  }
  if (i.error) {
    return (
      <div class="app solo">
        <main class="main">
          <WorkspaceError />
        </main>
      </div>
    );
  }
  const noModel = engine.value?.state === "none";
  return (
    <div class="app">
      <Sidebar />
      <main class="main">
        {page.value === "libraries" ? (
          <Libraries />
        ) : page.value === "settings" ? (
          <Settings />
        ) : noModel || onboarding.value ? (
          <Welcome />
        ) : (
          <ChatPane />
        )}
      </main>
      <ConfirmHost />
      <Notices />
      <Toast />
    </div>
  );
}
