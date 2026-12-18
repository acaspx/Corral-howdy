// Corral's docs site (M8 item 5; decided 2026-12-03): the user guide and the design docs, built
// from the repository's docs/ folder and published to GitHub Pages by .github/workflows/docs.yml,
// and to Vercel by /vercel.json (decided 2026-12-04).
// `pnpm --filter @corral/docs dev` serves it locally.
import { defineConfig } from "vitepress";
import path from "node:path";
import { fileURLToPath } from "node:url";

const REPO = "https://github.com/acaspx/Corral-howdy";

/**
 * A link in a doc to something outside docs/ (code, SECURITY.md, a workflow), or to a file in
 * docs/ that isn't a page, goes to that file on GitHub; the site holds only the pages.
 */
function onGitHub(href: string, page: string): string | null {
  if (
    /^[a-z][a-z0-9+.-]*:/i.test(href) ||
    href.startsWith("#") ||
    href.startsWith("/")
  ) {
    return null;
  }
  const [target, hash = ""] = href.split("#");
  if (!target) return null;
  const inDocs = path.posix.normalize(
    path.posix.join("docs", path.posix.dirname(page), target),
  );
  const outside = !inDocs.startsWith("docs/");
  const notAPage =
    !/(\.md|\/)$/.test(target) && path.posix.extname(target) !== "";
  if (!outside && !notAPage) return null;
  return `${REPO}/blob/main/${inDocs}${hash ? `#${hash}` : ""}`;
}

export default defineConfig({
  title: "Corral",
  description: "Deploy and supervise AI agents from your Mac's desktop.",
  srcDir: "../../docs",
  // GitHub Pages serves the site under the repository's name; Vercel serves it at its own root.
  base: process.env.VERCEL ? "/" : "/Corral-howdy/",
  cleanUrls: true,
  lastUpdated: true,
  head: [["meta", { name: "theme-color", content: "#000000" }]],
  // The pages live in docs/, outside this package, so Vue is found from here.
  vite: {
    resolve: {
      alias: {
        vue: path.dirname(
          fileURLToPath(import.meta.resolve("vue/package.json")),
        ),
      },
      dedupe: ["vue"],
    },
  },
  markdown: {
    // The docs are plain Markdown, not Vue templates: an angle-bracketed word in them is text.
    html: false,
    config(md) {
      // Nor is `{{ }}` in them a Vue expression.
      md.core.ruler.push("corral-v-pre", (state) => {
        const open = new state.Token("html_block", "", 0);
        open.content = "<div v-pre>\n";
        const close = new state.Token("html_block", "", 0);
        close.content = "</div>\n";
        state.tokens.unshift(open);
        state.tokens.push(close);
      });
      const next = md.renderer.rules.link_open;
      md.renderer.rules.link_open = (tokens, idx, options, env, self) => {
        const token = tokens[idx];
        const href = token?.attrGet("href");
        const page = (env as { relativePath?: string }).relativePath ?? "";
        const moved = href ? onGitHub(href, page) : null;
        if (token && moved) token.attrSet("href", moved);
        return next
          ? next(tokens, idx, options, env, self)
          : self.renderToken(tokens, idx, options);
      };
    },
  },
  themeConfig: {
    nav: [
      { text: "Guide", link: "/guide/" },
      { text: "Design", link: "/00-product-brief" },
      { text: "Security", link: "/02-security-model" },
      { text: "Releases", link: `${REPO}/releases` },
    ],
    sidebar: [
      {
        text: "Guide",
        items: [
          { text: "Getting started", link: "/guide/" },
          { text: "The corral", link: "/guide/the-corral" },
          { text: "Checkpoints", link: "/guide/checkpoints" },
          { text: "Spend limits", link: "/guide/spend" },
          { text: "Voice and Shortcuts", link: "/guide/voice-and-shortcuts" },
          { text: "Updates", link: "/guide/updates" },
          { text: "Privacy and removing Corral", link: "/guide/privacy" },
        ],
      },
      {
        text: "Design",
        collapsed: true,
        items: [
          { text: "Product brief", link: "/00-product-brief" },
          { text: "System design", link: "/01-system-design" },
          { text: "Security model", link: "/02-security-model" },
          { text: "Build plan", link: "/03-build-plan" },
          { text: "Test plan", link: "/04-test-plan" },
          { text: "Evals", link: "/05-evals" },
          { text: "Loop engineering", link: "/06-loop-engineering" },
          {
            text: "Brand and the corral",
            link: "/07-brand-and-corral-surface",
          },
          { text: "Releasing", link: "/08-releasing" },
          { text: "Security review", link: "/09-security-review" },
          { text: "Pre-release review", link: "/10-pre-release-review" },
        ],
      },
      {
        text: "Decisions (ADRs)",
        collapsed: true,
        items: [
          { text: "001 Stack", link: "/adr/001-stack" },
          { text: "015 Provider logos", link: "/adr/015-provider-logos" },
          { text: "016 Glaze", link: "/adr/016-glaze" },
          { text: "017 Subscriptions", link: "/adr/017-subscriptions" },
          { text: "018 Voice", link: "/adr/018-voice" },
          { text: "019 MCP sign-in", link: "/adr/019-mcp-oauth" },
          { text: "020 GPT on a key", link: "/adr/020-gpt-on-a-key" },
          { text: "MCP sign-in client", link: "/oauth/README" },
        ],
      },
      {
        text: "Spikes",
        collapsed: true,
        items: [
          { text: "S2 UI test harness", link: "/spikes/S2-ui-test-harness" },
          {
            text: "S3 Provider approval hooks",
            link: "/spikes/S3-provider-approval-hooks",
          },
          { text: "S4 ACP and Grok Build", link: "/spikes/S4-acp-grok-build" },
          { text: "S6 Hover card and trace tree", link: "/spikes/S6-hover-card-trace-tree" },
          { text: "S7 App Intents", link: "/spikes/S7-app-intents" },
        ],
      },
    ],
    socialLinks: [{ icon: "github", link: REPO }],
    editLink: {
      pattern: `${REPO}/edit/main/docs/:path`,
      text: "Edit this page on GitHub",
    },
    search: { provider: "local" },
    footer: { message: "Free for macOS 26 on Apple silicon." },
  },
});
