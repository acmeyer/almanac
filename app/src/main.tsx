import { render } from "preact";

import { connect } from "./api";
import { fail, info, init } from "./store";
import "./styles.css";
import { App } from "./ui/App";
import { SourceWindow } from "./ui/Source";

const root = document.getElementById("app")!;
// The source window loads the same page, with the passage to show.
const params = new URLSearchParams(location.search);
const source = params.get("source");

if (source) {
  const marks = (params.get("marks") ?? "").split(",").filter(Boolean);
  const show = { id: source, marks, matched: params.get("matched") === "1" };
  void connect().then(() => render(<SourceWindow first={show} />, root));
} else {
  render(<App />, root);
  start();
}

function start() {
  connect()
    .then(init)
    .then(() => {
      document.documentElement.dataset.platform = info.value?.platform ?? "";
      // `npm run selftest`: works the window against the real backend (see selftest.ts).
      if (import.meta.env.VITE_SELFTEST) void import("./selftest").then((m) => m.run());
      if (import.meta.env.VITE_SELFTEST_UPDATE) void import("./selftest").then((m) => m.runUpdate());
    })
    .catch(fail);
}
