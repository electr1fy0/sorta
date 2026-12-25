import type { Applied, Change, Failed, Part, Past, Preview, Rule } from "./sorta";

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

/** How folders are called here: those of Sorta by their name, and others by their path. */
export type Names = { home: string; folders: string[] };

/** What a folder is called, such as `Work`, `Work/2026` or `~/Music`. */
export function called(path: string, { home, folders }: Names): string {
  const slashed = path.replace(/\\/g, "/");
  const inside = folders
    .map((folder) => folder.replace(/\\/g, "/"))
    .filter((folder) => slashed === folder || slashed.startsWith(`${folder}/`))
    .sort((a, b) => b.length - a.length)[0];
  return inside ? name(inside) + slashed.slice(inside.length) : short(path, home);
}

/** The folder that a file goes to, or what happens to it where it is. */
export function goal(change: Change, root: string, names: Names): string {
  if (change.kind === "trash") {
    return "Trash";
  }
  if (change.kind === "tag") {
    return `Tag ${change.tags.join(", ")}`;
  }
  if (parent(change.to) === parent(change.from)) {
    return "New name";
  }
  // A folder inside the sorted one is `Downloads/Documents`, since `Documents` alone could be another folder.
  return called(parent(full(root, change.to)) ?? root, names);
}

/** The goal of one file, with its new name if it gets one. */
export function lands(change: Change, root: string, names: Names): string {
  const to = goal(change, root, names);
  if (change.kind === "trash" || change.kind === "tag" || name(change.from) === name(change.to)) {
    return to;
  }
  return to === "New name" ? name(change.to) : `${to}/${name(change.to)}`;
}

/** Cuts the middle out of long text, so that both its start and its end can be read. */
export function cut(text: string, most: number): string {
  const letters = [...text];
  if (letters.length <= most) {
    return text;
  }
  const end = Math.floor((most - 1) / 2);
  return `${letters.slice(0, most - 1 - end).join("")}…${letters.slice(-end).join("")}`;
}

/** Shortens a path to where it starts and the folder it ends in, as in `Work/…/Invoices`. */
export function cutPath(path: string, most: number): string {
  const parts = path.split("/");
  if ([...path].length <= most || parts.length < 3) {
    return cut(path, most);
  }
  const start = `${parts[0]}/…/`;
  const last = parts[parts.length - 1];
  return start.length + last.length <= most ? start + last : `…/${cut(last, most - 2)}`;
}

/** What Return on the first line does, such as `Move 3 files to Work`. */
export function headline(previews: Preview[], changes: Change[], names: Names, back = false): string {
  const what = counted(changes);
  if (back) {
    return `Put back ${what}`;
  }
  const ids = new Set(changes.map((change) => change.id));
  const goals = new Set(
    previews.flatMap(({ root, changes }) =>
      changes.filter((change) => ids.has(change.id)).map((change) => goal(change, root, names)),
    ),
  );
  const [only] = goals;
  const to = goals.size === 1 ? cutPath(only, 40) : `${goals.size} folders`;
  const kinds = new Set(changes.map((change) => change.kind));
  if (kinds.size > 1) {
    return `Change ${what}`;
  }
  switch (changes[0]?.kind) {
    case "trash":
      return `Move ${what} to Trash`;
    case "rename":
      return `Rename ${what}`;
    case "tag":
      return `Tag ${what}`;
    default:
      return `Move ${what} to ${to}`;
  }
}

/** How many go where, such as `3 to Documents`, when they don't all go to one place. */
export function spread(previews: Preview[], changes: Change[], names: Names): string[] {
  const ids = new Set(changes.map((change) => change.id));
  const counts = new Map<string, number>();
  for (const { root, changes } of previews) {
    for (const change of changes.filter((change) => ids.has(change.id))) {
      const to = goal(change, root, names);
      counts.set(to, (counts.get(to) ?? 0) + 1);
    }
  }
  return counts.size < 2 ? [] : [...counts].map(([to, many]) => `${many} → ${cutPath(to, 40)}`);
}

export type Group = { key: string; to: string; from: string; rule?: Rule; changes: Change[] };

/** Files that go to the same place by the same rule are listed together, below that place. */
export function groups(preview: Preview, names: Names): Group[] {
  const found = new Map<string, Group>();
  for (const change of preview.changes) {
    const to = goal(change, preview.root, names);
    const rule = preview.rules?.find((rule) => rule.number === change.rule);
    const from = called(parent(full(preview.root, change.from)) ?? preview.root, names);
    const key = `${preview.token} ${rule?.number ?? ""} ${from} ${to}`;
    const group = found.get(key) ?? { key, to, from, rule, changes: [] };
    group.changes.push(change);
    found.set(key, group);
  }
  return [...found.values()];
}

/** What a rule asks of a file, such as `type is pdf` and `older than 30 days`. */
export function asks(rule: Rule): string[] {
  const words: Record<string, string> = {
    type: "type is",
    not_type: "type is not",
    name: "name contains",
    not_name: "name doesn’t contain",
    starts_with: "name starts with",
    ends_with: "name ends with",
    named: "name is",
    name_regex: "name matches",
    older_than: "older than",
    newer_than: "newer than",
    not_used_for: "not opened for",
    larger_than: "larger than",
    smaller_than: "smaller than",
    from: "website is",
    not_from: "website is not",
    text: "text contains",
    not_text: "text doesn’t contain",
    tag: "tag is",
    not_tag: "tag is not",
    mostly: "mostly",
    only_has: "has only",
    has_type: "has some",
    has_no_type: "has no",
    has_name: "has a file named",
  };
  const said: string[] = [];
  if (rule.every) {
    said.push("every file");
  }
  for (const [key, start] of Object.entries(words)) {
    const value = rule[key];
    const lists = Array.isArray(value) && Array.isArray(value[0]) ? value : value === undefined ? [] : [value];
    said.push(...lists.map((list) => `${start} ${Array.isArray(list) ? list.join(" or ") : list}`));
  }
  if (rule.extra_copy) {
    said.push("is an extra copy");
  }
  if (rule.empty) {
    said.push("is empty");
  }
  return said;
}

/** All of what a rule asks, as one line. */
export function allAsked(rule: Rule): string {
  return asks(rule).join(rule.any ? " or " : ", ");
}

/** Where a rule puts files, or what it does with them. */
export function does(rule: Rule, root: string, names: Names): string {
  if (typeof rule.move === "string") {
    return called(full(root, rule.move.replace(/^~(?=[/\\]|$)/, names.home)), names);
  }
  if (rule.trash) {
    return "Trash";
  }
  if (typeof rule.copy_to === "string") {
    return `Copy to ${name(rule.copy_to)}`;
  }
  return Array.isArray(rule.add_tag) ? `Tag ${rule.add_tag.join(", ")}` : "New name";
}

/** What a part of the typed words was read as. A folder is called as everywhere else here. */
export function meant({ kind, what, value }: Part, names: Names): { title: string; text: string; isFolder: boolean } {
  const isFolder = kind === "place" || /^(Move|Copy) to$/.test(what);
  const path = value.replace(/^~(?=[/\\]|$)/, names.home);
  const text = kind === "action" && /^([/~]|[A-Za-z]:)/.test(value) ? called(path, names) : value;
  return { title: what || (kind === "action" ? "Then" : "Files"), text, isFolder };
}

/** Text in Markdown that is shown as it is. */
export function plain(text: string): string {
  return text.replace(/[\\`*_{}[\]()<>#+\-.!|~$&]/g, "\\$&");
}

export function weight(bytes: number): string {
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let at = 0;
  while (bytes >= 999.5 && at < units.length - 1) {
    bytes /= 1000;
    at += 1;
  }
  return `${at && bytes < 10 ? bytes.toFixed(1) : Math.round(bytes)} ${units[at]}`;
}

/** The words for a folder, which `sorta` finds again whatever is in its name. */
export function place(path: string, all: string[], home: string): string {
  const only = all.filter((other) => name(other).toLowerCase() === name(path).toLowerCase()).length === 1;
  const words = only ? name(path) : short(path, home);
  return /^[\p{L}\p{N}]+$/u.test(words) ? words : `"${words}"`;
}

/** What happened, and what stayed. */
export function outcome(done: Applied[], failed: Failed[] = []): { title: string; message?: string } {
  const files = done.flatMap((one) => one.changes);
  // "Moved" of "Moved 3 files", if all of them say that.
  const verbs = new Set(done.map((one) => one.summary.match(/^(\D+?) \d/)?.[1]));
  const verb = verbs.size === 1 ? [...verbs][0] : undefined;
  const title =
    done.length === 1 ? done[0].summary : `${verb ?? "Changed"} ${counted(files)} in ${done.length} folders`;
  const stayed = done.flatMap((one) => one.skipped);
  if (stayed.length) {
    return { title, message: `${count(stayed.length)} stayed: ${stayed[0].reason}` };
  }
  return failed.length ? { title, message: `${name(failed[0].root)}: ${failed[0].error.message}` } : { title };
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
