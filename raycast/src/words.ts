import type { Applied, Change, Failed, Past, Preview } from "./sorta";

/** `1 file`, `3 folders`, or `2 files and 1 folder`. */
export function count(files: number, folders = 0): string {
  const some = (n: number, one: string) => `${n.toLocaleString("en-US")} ${one}${n === 1 ? "" : "s"}`;
  if (!folders) {
    return some(files, "file");
  }
  return files ? `${some(files, "file")} and ${some(folders, "folder")}` : some(folders, "folder");
}

function counted(changes: { folder: boolean }[]): string {
  const folders = changes.filter((change) => change.folder).length;
  return count(changes.length - folders, folders);
}

/** What the main action does, such as `Move 3 Files to Trash`. */
export function label(changes: Change[]): string {
  const what = counted(changes).replace(/file|folder/g, (word) => word[0].toUpperCase() + word.slice(1));
  const action = (c: Change) =>
    c.zip ? "zip" : c.kind === "tag" && c.untag?.length ? (c.tags.length ? "edit" : "remove") : c.kind;
  const actions = new Set(changes.map(action));
  if (actions.size > 1) return `Change ${what}`;
  switch (actions.values().next().value) {
    case "zip":
      return `Compress ${what}`;
    case "remove":
      return `Remove Tags from ${what}`;
    case "edit":
      return `Edit Tags on ${what}`;
    case "trash":
      return `Move ${what} to Trash`;
    case "rename":
      return `Rename ${what}`;
    case "tag":
      return `Tag ${what}`;
    default:
      return `Move ${what}`;
  }
}

/** What happened, and what stayed. */
export function outcome(done: Applied[], failed: Failed[] = []): { title: string; message?: string } {
  const files = done.flatMap((one) => one.changes);
  // "Moved" of "Moved 3 files", if all of them say that.
  const verbs = new Set(done.map((one) => one.summary.match(/^(\D+?) \d/)?.[1]));
  const verb = verbs.size === 1 ? [...verbs][0] : undefined;
  const title =
    done.length === 1 ? done[0].summary : `${verb ?? "Changed"} ${counted(files)} in ${done.length} folders`;
  const notes = done.flatMap((one) => one.notes ?? []);
  const stayed = done.flatMap((one) => one.skipped);
  const messages: string[] = [];
  if (notes.length) {
    messages.push(`${notes[0].path}: ${notes[0].reason}` + (notes.length > 1 ? ` (+${notes.length - 1})` : ""));
  }
  if (failed.length) {
    messages.push(`${name(failed[0].root)}: ${failed[0].error.message}`);
  } else if (stayed.length) {
    messages.push(`${count(stayed.length)} stayed: ${stayed[0].reason}`);
  }
  return messages.length ? { title, message: messages.join(" · ") } : { title };
}

export function name(path: string): string {
  return path.split(/[/\\]/).filter(Boolean).pop() ?? path;
}

/** The folder that a file is in, or nothing if it is right in the sorted one. */
export function parent(path: string): string | undefined {
  const at = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  return at > 0 ? path.slice(0, at) : undefined;
}

export function short(path: string, home: string): string {
  return path === home || path.startsWith(`${home}/`) || path.startsWith(`${home}\\`)
    ? `~${path.slice(home.length)}`
    : path;
}

export function full(root: string, path: string): string {
  const isFull = /^([/~]|[A-Za-z]:|\\\\)/.test(path);
  return isFull ? path : `${root.replace(/[/\\]$/, "")}/${path}`;
}

/** Where a change puts the file, in a few words. */
export function goes(change: Change, home: string): string {
  if (change.zip) return short(change.zip, home);
  if (change.kind === "trash") {
    return "Trash";
  }
  if (change.kind === "tag") {
    return [change.tags.join(", "), change.untag?.length && `Remove ${change.untag.join(", ")}`]
      .filter(Boolean)
      .join(" · ");
  }
  const renamed = name(change.from) !== name(change.to);
  const folder = parent(change.to);
  const stays = folder === parent(change.from);
  if (renamed) {
    return stays ? name(change.to) : short(change.to, home);
  }
  return folder ? short(folder, home) : change.to;
}

/** The changes that are picked: the sure ones that weren't left out, and extra copies that someone took in. */
export function picked(previews: Preview[], toggled: ReadonlySet<string>): Change[] {
  return previews.flatMap((preview) => preview.changes).filter((change) => change.optional === toggled.has(change.id));
}

/** Changes of several folders at once are one line. */
export function together(records: Past[]): Past[][] {
  const groups = new Map<string, Past[]>();
  for (const record of records.filter((record) => record.mode !== "undo")) {
    const key = record.batch ?? record.id;
    groups.set(key, [...(groups.get(key) ?? []), record]);
  }
  return [...groups.values()];
}

/** Empty results have no saved history entry. */
export function undoable(folders: Applied[]) {
  return folders.filter((folder) => folder.changes.length > 0).reverse();
}

/** Each folder has its own history. A failed undo must not block the others. */
export async function undoFolders(folders: Pick<Applied, "id" | "root">[], undoOne: (id: string) => Promise<Applied>) {
  const done: Applied[] = [];
  const failed: Failed[] = [];
  for (const { id, root } of folders) {
    try {
      done.push(await undoOne(id));
    } catch (error) {
      failed.push({
        root,
        error: { code: "undo_failed", message: error instanceof Error ? error.message : String(error) },
      });
    }
  }
  const result = outcome(done, failed);
  if (!done.length) result.title = "Couldn’t undo that";
  return { ...result, failed: failed.length > 0 };
}
