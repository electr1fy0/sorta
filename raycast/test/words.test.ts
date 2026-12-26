import assert from "node:assert/strict";
import { test } from "node:test";
import type { Applied, Change, Past, Preview } from "../src/sorta.ts";
import { count, full, goes, label, outcome, picked, short, together, undoable, undoFolders } from "../src/words.ts";

const change = (from: string, to: string, more: Partial<Change> = {}): Change => ({
  id: from,
  kind: "move",
  from,
  to,
  size: 1,
  optional: false,
  folder: false,
  tags: [],
  ...more,
});

test("counts files and folders", () => {
  assert.equal(count(1), "1 file");
  assert.equal(count(1200), "1,200 files");
  assert.equal(count(0, 1), "1 folder");
  assert.equal(count(2, 1), "2 files and 1 folder");
});

test("the main action says what it does", () => {
  assert.equal(label([change("a", "Work/a")]), "Move 1 File");
  assert.equal(label([change("a", "a", { kind: "trash" }), change("b", "b")]), "Change 2 Files");
  const zip = change("a", "Trash/a", { kind: "trash", zip: "Old.zip" });
  assert.equal(label([zip]), "Compress 1 File");
  assert.equal(goes(zip, "/home"), "Old.zip");
  const remove = change("a", "a", { kind: "tag", untag: ["Work"] });
  assert.equal(label([remove]), "Remove Tags from 1 File");
  assert.equal(goes(remove, "/home"), "Remove Work");
  assert.equal(label([change("a", "Old/a", { folder: true })]), "Move 1 Folder");
});

test("a change says where the file goes", () => {
  assert.equal(goes(change("a.pdf", "Work/a.pdf"), "/Users/x"), "Work");
  assert.equal(goes(change("a.pdf", "/Users/x/Work/a.pdf"), "/Users/x"), "~/Work");
  assert.equal(goes(change("a.pdf", "b.pdf", { kind: "rename" }), "/Users/x"), "b.pdf");
  assert.equal(goes(change("in/a.pdf", "Work/b.pdf"), "/Users/x"), "Work/b.pdf");
  assert.equal(goes(change("a.pdf", "x", { kind: "trash" }), "/Users/x"), "Trash");
});

test("extra copies that may be there on purpose are only picked by hand", () => {
  const previews: Preview[] = [
    { token: "t", root: "/r", skipped: [], changes: [change("a", "b"), change("c", "d", { optional: true })] },
  ];
  const ids = (toggled: string[]) => picked(previews, new Set(toggled)).map((one) => one.id);
  assert.deepEqual(ids([]), ["a"]);
  assert.deepEqual(ids(["a", "c"]), ["c"]);
});

test("paths are short and full", () => {
  assert.equal(short("/Users/x/Work", "/Users/x"), "~/Work");
  assert.equal(short("/Users/xy/Work", "/Users/x"), "/Users/xy/Work");
  assert.equal(full("/r/", "a/b"), "/r/a/b");
  assert.equal(full("/r", "/else/b"), "/else/b");
});

test("changes of several folders are one line, and undoing isn't one", () => {
  const past = (id: string, batch: string | null, mode = "sort") => ({ id, batch, mode }) as Past;
  const groups = together([past("4", null, "undo"), past("3", "b"), past("2", "b"), past("1", null)]);
  assert.deepEqual(
    groups.map((group) => group.map((one) => one.id)),
    [["3", "2"], ["1"]],
  );
});

test("the outcome names what stayed", () => {
  const done = (root: string, skipped: Applied["skipped"] = []): Applied => ({
    id: root,
    root,
    summary: "Moved 1 file",
    changes: [change("a", "b")],
    skipped,
  });
  assert.deepEqual(outcome([done("/a")]), { title: "Moved 1 file" });
  assert.equal(outcome([done("/a"), done("/b")]).title, "Moved 2 files in 2 folders");
  assert.equal(outcome([done("/a", [{ path: "x", reason: "it changed" }])]).message, "1 file stayed: it changed");
});

test("a successful move still reports a failed backup", () => {
  const notes = [{ path: "Out/a.txt", reason: "couldn't copy it" }];
  const result = outcome([
    { id: "a", root: "/a", summary: "Moved 1 file", changes: [change("a", "b")], skipped: [], notes },
  ]);
  assert.equal(result.message, "Out/a.txt: couldn't copy it");
});

test("undo skips missing history entries and continues after a failed folder", async () => {
  const done = (id: string): Applied => ({
    id,
    root: "/" + id,
    summary: "Put back 1 file",
    changes: [change("a", "b")],
    skipped: [],
  });
  const empty = { ...done("empty"), changes: [] };
  assert.deepEqual(undoable([empty]), []);
  const calls: string[] = [];
  const result = await undoFolders(undoable([empty, done("a"), done("b")]), async (id) => {
    calls.push(id);
    if (id === "b") throw new Error("gone");
    return done(id);
  });
  assert.deepEqual(calls, ["b", "a"]);
  assert.deepEqual(result, { title: "Put back 1 file", message: "b: gone", failed: true });
});
