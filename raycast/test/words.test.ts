import assert from "node:assert/strict";
import { test } from "node:test";
import type { Applied, Change, Part, Past, Preview } from "../src/sorta.ts";
import {
  asks,
  count,
  cut,
  cutPath,
  full,
  groups,
  headline,
  lands,
  outcome,
  picked,
  place,
  plain,
  meant,
  does,
  allAsked,
  weight,
  short,
  spread,
  together,
} from "../src/words.ts";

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

const names = { home: "/Users/x", folders: ["/Users/x/Work", "/Users/x/Downloads"] };
const of = (changes: Change[], more: Partial<Preview> = {}): Preview => ({
  token: "t",
  root: "/Users/x/Downloads",
  changes,
  skipped: [],
  ...more,
});

test("the first line says what Return does", () => {
  const says = (...changes: Change[]) => headline([of(changes)], changes, names);
  assert.equal(says(change("a", "/Users/x/Work/a")), "Move 1 file to Work");
  assert.equal(says(change("a", "/Users/x/Work/a"), change("b", "/Users/x/Work/new")), "Move 2 files to Work");
  assert.equal(says(change("a", "Work/a"), change("b", "Bills/b")), "Move 2 files to 2 folders");
  assert.equal(says(change("a", "a", { kind: "trash" })), "Move 1 file to Trash");
  assert.equal(says(change("a", "Old/a", { folder: true })), "Move 1 folder to Downloads/Old");
  const back = [change("/Users/x/Work/a", "a")];
  assert.equal(headline([of(back)], back, names, true), "Put back 1 file");
});

test("every file says where it lands", () => {
  const where = (one: Change) => lands(one, "/Users/x/Downloads", names);
  assert.equal(where(change("a.pdf", "Bills/a.pdf")), "Downloads/Bills");
  assert.equal(where(change("a.pdf", "/Users/x/Work/2026/a.pdf")), "Work/2026");
  assert.equal(where(change("a.pdf", "/Users/x/Music/a.pdf")), "~/Music");
  assert.equal(where(change("a.pdf", "Bills/b.pdf")), "Downloads/Bills/b.pdf");
  assert.equal(where(change("a.pdf", "b.pdf", { kind: "rename" })), "b.pdf");
  assert.equal(where(change("a.pdf", "x", { kind: "trash" })), "Trash");
  assert.equal(where(change("/Users/x/Work/a.pdf", "a.pdf")), "Downloads");
});

test("files are listed by where they go and by rule", () => {
  const rules = [{ number: 2, title: "Papers", type: ["pdf"], older_than: "30 days" }];
  const preview = of([change("a", "Docs/a", { rule: 2 }), change("b", "Docs/b", { rule: 2 }), change("c", "Else/c")], {
    rules,
  });
  const found = groups(preview, names);
  assert.deepEqual(
    found.map((group) => [group.to, group.changes.length]),
    [
      ["Downloads/Docs", 2],
      ["Downloads/Else", 1],
    ],
  );
  const back = of([change("/Users/x/Work/a", "a")]);
  assert.equal([groups(back, names)[0].from, groups(back, names)[0].to].join(), "Work,Downloads");
  assert.deepEqual(spread([preview], preview.changes, names), ["2 → Downloads/Docs", "1 → Downloads/Else"]);
  assert.deepEqual(spread([back], back.changes, names), []);
  assert.equal(allAsked(found[0].rule!), "type is pdf, older than 30 days");
  assert.deepEqual(asks({ number: 1, title: "", name: [["a", "b"], ["c"]] }), [
    "name contains a or b",
    "name contains c",
  ]);
  assert.equal(does({ number: 1, title: "", move: "Docs" }, "/Users/x/Downloads", names), "Downloads/Docs");
});

test("each part of the words says what it was read as", () => {
  const read = (part: Part) => Object.values(meant(part, names)).join("|");
  assert.equal(read({ words: "pdfs", kind: "files", what: "Type is", value: ".pdf" }), "Type is|.pdf|false");
  assert.equal(read({ words: "to work", kind: "action", what: "Move to", value: "~/Work" }), "Move to|Work|true");
  assert.equal(
    read({ words: "to trash", kind: "action", what: "", value: "Move to Trash" }),
    "Then|Move to Trash|false",
  );
});

test("names can't change how Markdown looks, and sizes are short", () => {
  assert.equal(plain("a_b [1].pdf"), "a\\_b \\[1\\]\\.pdf");
  assert.deepEqual([12, 1500, 999_600, 25_000_000].map(weight), ["12 bytes", "1.5 KB", "1.0 MB", "25 MB"]);
});

test("long names keep their start and end", () => {
  assert.equal(cut("short.pdf", 20), "short.pdf");
  assert.equal(cutPath("Work/Accounts/Invoices 2026", 20), "Work/…/Invoices 2026");
  assert.equal(cutPath("Work/Bills", 20), "Work/Bills");
  assert.equal(cutPath("Work/Accounts/Invoices 2026", 16), "…/Invoices 2026");
  assert.equal(cut("a very long name of a file.pdf", 15), "a very …ile.pdf");
});

test("a folder is written so that it is found again", () => {
  const all = ["/Users/x/Work", "/Users/x/My Files", "/Users/x/a/Inbox", "/Users/x/b/Inbox"];
  const written = all.map((path) => place(path, all, "/Users/x"));
  assert.deepEqual(written, ["Work", '"My Files"', '"~/a/Inbox"', '"~/b/Inbox"']);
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
