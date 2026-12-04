// TP-DOCS-01..02: the docs site (M8 item 5; decided 2026-12-03). Every page in docs/ is reachable
// from the sidebar, and every sidebar link is a page, so a new doc can't be left out and a moved
// one can't leave a dead link. The build itself checks links inside pages (`pnpm -r build`).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const here = new URL(".", import.meta.url).pathname;
const docs = join(here, "../../docs");
const config = readFileSync(join(here, ".vitepress/config.mts"), "utf8");

/** Every Markdown page under docs/, as the site's path ("/guide/spend"). */
function pages(dir = docs) {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return pages(path);
    if (!name.endsWith(".md")) return [];
    const site = "/" + relative(docs, path).replace(/\.md$/, "");
    return [site.replace(/(^|\/)index$/, "$1")];
  });
}

/** The site paths the sidebar links to. */
const linked = new Set(
  [...config.matchAll(/link: "(\/[^"]*)"/g)]
    .map((m) => m[1])
    .filter((l) => !l.startsWith("//")),
);

// The home page is reached from the site's title.
const NOT_IN_SIDEBAR = new Set(["/"]);

test("TP-DOCS-01 every page in docs/ is in the sidebar", () => {
  const missing = pages().filter(
    (p) => !NOT_IN_SIDEBAR.has(p) && !linked.has(p),
  );
  assert.deepEqual(missing, []);
});

test("TP-DOCS-02 every sidebar link is a page in docs/", () => {
  const all = new Set(pages());
  const dead = [...linked].filter((l) => !all.has(l));
  assert.deepEqual(dead, []);
});
