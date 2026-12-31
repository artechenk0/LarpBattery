import { execFileSync } from "node:child_process";
import { existsSync, readFileSync } from "node:fs";
import { posix as path } from "node:path";

// Check inline links and images against Git paths, including case on Windows.
const files = new Set(execFileSync("git", ["ls-files", "-co", "--exclude-standard", "-z"],
  { encoding: "utf8" }).split("\0").filter(file => file && existsSync(file)));
const docs = new Map();
for (const file of files) {
  if (!file.endsWith(".md")) continue;
  const text = readFileSync(file, "utf8").replace(/^ *```[^\n]*\n[\s\S]*?^ *``` *$/gm, "");
  const ids = new Set();
  for (const [, title] of text.matchAll(/^#{1,6} +(.+)$/gm)) {
    const base = title.trim().toLowerCase().replace(/[^\p{L}\p{M}\p{N}_ -]/gu, "").replaceAll(" ", "-");
    let id = base;
    for (let i = 1; ids.has(id); i++) id = base + "-" + i;
    ids.add(id);
  }
  docs.set(file, { text, ids });
}

let count = 0;
for (const [file, { text }] of docs) {
  for (const [, href] of text.matchAll(/\]\(([^)]+)\)/g)) {
    if (/^(?:https?:|mailto:)/i.test(href)) continue;
    count++;
    const [name, id] = decodeURIComponent(href).split("#");
    const target = name ? path.join(path.dirname(file), name).replace(/\/$/, "") : file;
    const directory = [...files].some(entry => entry.startsWith(target + "/"));
    if ((!directory && !files.has(target)) || (id && !docs.get(target)?.ids.has(id))) {
      console.error(file, "->", href);
      process.exitCode = 1;
    }
  }
}
console.log("Markdown:", docs.size, "Internal links:", count);
