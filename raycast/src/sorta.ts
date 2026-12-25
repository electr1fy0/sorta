import { getPreferenceValues } from "@raycast/api";
import { execFile } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join } from "node:path";

/** A file or folder that changes, as `sorta guide` describes it. */
export type Change = {
  id: string;
  kind: string;
  from: string;
  to: string;
  size: number;
  /** An extra copy that may be there on purpose, so it stays unless someone picks it. */
  optional: boolean;
  folder: boolean;
  tags: string[];
  /** The number of the rule that takes it. */
  rule?: number | null;
};

/** A rule, with a key for each thing it asks. */
export type Rule = { number: number; title: string; [ask: string]: unknown };

/** What a part of the typed words was read as, such as `Look in` and `Downloads`. */
export type Part = { words: string; kind: "place" | "files" | "action"; what: string; value: string };

export type Skipped = { path: string; reason: string };

/** What would change in one folder. `token` applies exactly that. */
export type Preview = {
  token: string;
  root: string;
  changes: Change[];
  skipped: Skipped[];
  rules?: Rule[];
};

export type Failed = { root: string; error: { code: string; message: string } };

/** What typed words mean. */
export type Said =
  | { status: "unclear"; why: string; typing: boolean; parts: Part[]; unknown: string[] }
  | {
      status: "found";
      parts: Part[];
      folders: { root: string; files: { path: string; size: number; folder: boolean }[] }[];
      failed: Failed[];
    }
  | { status: "preview"; folders: Preview[]; failed: Failed[]; parts: Part[] };

export type Applied = { id: string; root: string; summary: string; changes: Change[]; skipped: Skipped[] };

export type Past = {
  id: string;
  root: string;
  mode: string;
  created_at: string;
  summary: string;
  count: number;
  can_undo: boolean;
  undone_by: string | null;
  batch: string | null;
};

export type Watched = { folders: { path: string; watching: boolean }[]; paused: boolean };

/** Something that `sorta` refused, with its code. */
export class SortaError extends Error {
  constructor(
    readonly code: string,
    message: string,
  ) {
    super(message ? message[0].toUpperCase() + message.slice(1) : "Sorta didn’t say what went wrong");
  }
}

const NAME = process.platform === "win32" ? "sorta.exe" : "sorta";

/** Where the command can be: in the app that ran last, where the app puts it, or where people put commands. */
function places(): string[] {
  const home = homedir();
  const found: string[] = [];
  try {
    const { program } = JSON.parse(readFileSync(join(home, ".sorta", "app.json"), "utf8"));
    if (typeof program === "string") {
      const beside = ["../Resources/bin", "bin", "."];
      found.push(...beside.map((place) => join(dirname(program), place, NAME)));
    }
  } catch {
    // The app was never opened.
  }
  if (process.platform === "win32") {
    const local = process.env.LOCALAPPDATA ?? join(home, "AppData", "Local");
    return [...found, join(local, "Microsoft", "WindowsApps", NAME), join(home, ".cargo", "bin", NAME)];
  }
  const inApp = "Sorta.app/Contents/Resources/bin/sorta";
  return [
    ...found,
    join("/Applications", inApp),
    join(home, "Applications", inApp),
    join(home, ".local/bin/sorta"),
    join(home, ".cargo/bin/sorta"),
    "/opt/homebrew/bin/sorta",
    "/usr/local/bin/sorta",
  ];
}

function command(): string {
  const chosen = getPreferenceValues<{ command?: string }>().command?.trim();
  if (chosen) {
    return chosen.replace(/^~(?=[/\\])/, homedir());
  }
  const found = places().find((path) => existsSync(path));
  if (!found) {
    throw new SortaError("not_installed", "Sorta isn’t installed");
  }
  return found;
}

/** Runs `sorta` with `--json` and returns its result. */
export function sorta<T>(args: string[], signal?: AbortSignal): Promise<T> {
  return new Promise((resolve, reject) => {
    const options = { signal, maxBuffer: 256 * 1024 * 1024, windowsHide: true };
    execFile(command(), ["--json", ...args], options, (error, stdout) => {
      if (error?.name === "AbortError") {
        return reject(error);
      }
      let answer;
      try {
        answer = JSON.parse(stdout);
      } catch {
        const missing = error?.code === "ENOENT";
        return reject(
          missing
            ? new SortaError("not_installed", "There is no sorta command at that place")
            : new SortaError("command_error", error?.message ?? "Sorta gave no answer"),
        );
      }
      if (answer.ok) {
        return resolve(answer.result);
      }
      const { code, message } = answer.error;
      // Versions before `say` don't know it.
      const old = code === "usage" && /unrecognized subcommand/.test(message);
      reject(old ? new SortaError("too_old", "This needs a newer Sorta") : new SortaError(code, message));
    });
  });
}

/** Applies previews of one folder or several, all of it or only these changes. */
export async function apply(tokens: string[], only?: string[]): Promise<{ folders: Applied[]; failed: Failed[] }> {
  const picked = only ? ["--only", only.join(",")] : [];
  const done = await sorta<Applied | { folders: Applied[]; failed: Failed[] }>(["apply", ...tokens, ...picked]);
  return "folders" in done ? done : { folders: [done], failed: [] };
}

/** What putting these changes back would do. Nothing moves. */
export function undoing(ids: string[]): Promise<Preview[]> {
  return Promise.all(ids.map((id) => sorta<Preview>(["undo", "--id", id])));
}
