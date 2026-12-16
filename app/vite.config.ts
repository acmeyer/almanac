import { defineConfig } from "vite";

// The window is built into dist/, which the app embeds. In development `npm run tauri dev`
// serves it from here with live reload.
export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  oxc: { jsx: { runtime: "automatic", importSource: "preact" } },
  build: { target: "es2022", outDir: "dist", emptyOutDir: true, sourcemap: false },
});
