import type { Action } from "./api";

// The launcher passes the canonical scratch directory. Compare the exact destination,
// including native separators, before the test clicks Allow on a model-generated action.
export function expectedWrite(folder: string, action?: Action): boolean {
  const separator = folder.startsWith("/") ? "/" : "\\";
  return action?.kind === "write_file" && action.new_file && action.path === folder + separator + "doses.txt";
}
