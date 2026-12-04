// TP-DOCS-03: the docs site on Vercel too (decided 2026-12-04). vercel.json, at the repository's
// root, builds only this package and serves what it builds; the site's base path is / on Vercel
// and /Corral-howdy/ on GitHub Pages.
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { join } from "node:path";

const here = new URL(".", import.meta.url).pathname;
const vercel = JSON.parse(
  readFileSync(join(here, "../../vercel.json"), "utf8"),
);
const pkg = JSON.parse(readFileSync(join(here, "package.json"), "utf8"));
const config = readFileSync(join(here, ".vitepress/config.mts"), "utf8");

test("TP-DOCS-03 Vercel installs and builds only the docs package, and serves its output", () => {
  assert.equal(vercel.framework, null, "no preset guessing at the root");
  assert.match(vercel.installCommand, new RegExp(`--filter ${pkg.name}( |$)`));
  assert.match(vercel.installCommand, /--frozen-lockfile/);
  assert.equal(vercel.buildCommand, `pnpm --filter ${pkg.name} build`);
  assert.equal(vercel.outputDirectory, "apps/docs/.vitepress/dist");
  assert.equal(vercel.cleanUrls, true, "as the site's own cleanUrls");
});

test("TP-DOCS-03 Vercel skips a commit that doesn't touch the docs, and builds when it can't tell", () => {
  // Compared with the last deployed commit, or the one before; from the repository's root.
  assert.match(
    vercel.ignoreCommand,
    /git rev-parse --show-toplevel\)" \|\| exit 1/,
  );
  assert.match(vercel.ignoreCommand, /VERCEL_GIT_PREVIOUS_SHA:-HEAD\^/);
  assert.match(
    vercel.ignoreCommand,
    /git cat-file -e "\$base\^\{commit\}" 2>\/dev\/null \|\| exit 1/,
  );
  for (const path of ["docs", "apps/docs", "pnpm-lock.yaml", "vercel.json"]) {
    assert.ok(
      vercel.ignoreCommand.includes(` ${path}`),
      `${path} changes rebuild the site`,
    );
  }
});

test("TP-DOCS-03 the base path is / on Vercel and /Corral-howdy/ on GitHub Pages", () => {
  assert.match(
    config,
    /base: process\.env\.VERCEL \? "\/" : "\/Corral-howdy\/"/,
  );
});
