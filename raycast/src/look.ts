import { usePromise } from "@raycast/utils";
import { execFile } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, statSync } from "node:fs";
import { open } from "node:fs/promises";
import { tmpdir } from "node:os";
import { basename, extname, join } from "node:path";

const PICTURES = new Set([".png", ".jpg", ".jpeg", ".gif", ".webp", ".heic", ".tiff", ".bmp", ".svg"]);
const TEXTS = new Set([".txt", ".md", ".csv", ".json", ".log", ".yml", ".yaml", ".xml", ".ini"]);
const HEIGHT = 170;

function picture(path: string): string {
  const url = path.replace(/\\/g, "/").split("/").map(encodeURIComponent).join("/").replace("%3A", ":");
  return `![](file://${url.startsWith("/") ? "" : "/"}${url}?raycast-height=${HEIGHT})`;
}

/** The picture that Finder shows of a file, such as the first page of a PDF. macOS makes it. */
function thumbnail(path: string): Promise<string | undefined> {
  const { mtimeMs, size } = statSync(path);
  const key = createHash("sha1").update(`${path} ${mtimeMs} ${size}`).digest("hex").slice(0, 16);
  // macOS empties this folder of the user by itself.
  const folder = join(tmpdir(), "sorta-raycast", key);
  const made = join(folder, `${basename(path)}.png`);
  if (existsSync(made)) {
    return Promise.resolve(made);
  }
  mkdirSync(folder, { recursive: true, mode: 0o700 });
  return new Promise((resolve) => {
    execFile("/usr/bin/qlmanage", ["-t", "-s", "512", "-o", folder, path], { timeout: 8000 }, () =>
      resolve(existsSync(made) ? made : undefined),
    );
  });
}

async function look(path: string): Promise<string | undefined> {
  const info = statSync(path);
  // A file that is only in the cloud takes no room here, and looking inside would download it.
  if (!info.isFile() || !info.size || info.blocks === 0) {
    return undefined;
  }
  const type = extname(path).toLowerCase();
  if (PICTURES.has(type)) {
    return picture(path);
  }
  if (TEXTS.has(type)) {
    const file = await open(path);
    try {
      const { buffer, bytesRead } = await file.read(Buffer.alloc(600), 0, 600, 0);
      const text = buffer.toString("utf8", 0, bytesRead).split("\n").slice(0, 8).join("\n");
      return `\`\`\`\`\`\n${text.replace(/`{5,}/g, "")}\n\`\`\`\`\``;
    } finally {
      await file.close();
    }
  }
  const made = process.platform === "darwin" ? await thumbnail(path) : undefined;
  return made && picture(made);
}

/** What a file looks like, as Markdown, or nothing if it can't be shown. */
export function useLook(path: string): { look?: string; isLoading: boolean } {
  const { data, isLoading } = usePromise(look, [path], { onError: () => {} });
  return { look: data, isLoading };
}
