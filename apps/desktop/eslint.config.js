import js from "@eslint/js";
import tseslint from "typescript-eslint";
import reactHooks from "eslint-plugin-react-hooks";
import globals from "globals";

export default tseslint.config(
  // Glaze's own code (ADR-016) is linted by its rules: glaze.eslint.config.mjs.
  {
    ignores: [
      "dist",
      "storybook-static",
      "src-tauri",
      "node_modules",
      "src/components/glaze",
      "src/lib/glaze",
      "glaze.eslint.config.mjs",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.strict,
  {
    files: ["**/*.{ts,tsx}"],
    languageOptions: { globals: globals.browser },
    plugins: { "react-hooks": reactHooks },
    rules: {
      ...reactHooks.configs.recommended.rules,
      // AGENTS.md: strict mode, no `any`.
      "@typescript-eslint/no-explicit-any": "error",
    },
  },
  {
    // The window's code; tests may clear the page they rendered into.
    files: ["src/**/*.{ts,tsx}"],
    ignores: ["**/*.test.{ts,tsx}"],
    rules: {
      // Agent text is untrusted (security model T10, T20; TP-IPC-03). React escapes what it
      // renders, so text stays text unless code hands it raw HTML or a javascript: URL.
      "no-script-url": "error",
      "no-restricted-syntax": [
        "error",
        {
          selector: "JSXAttribute[name.name='dangerouslySetInnerHTML']",
          message: "Render text as text: agent text is untrusted (TP-IPC-03).",
        },
        {
          selector:
            "AssignmentExpression > MemberExpression.left[property.name=/^(inner|outer)HTML$/]",
          message:
            "Set textContent, or render it in React: agent text is untrusted (TP-IPC-03).",
        },
        {
          selector:
            "CallExpression[callee.property.name=/^(insertAdjacentHTML|write|writeln)$/]",
          message:
            "Don't write HTML into the page: agent text is untrusted (TP-IPC-03).",
        },
      ],
    },
  },
);
