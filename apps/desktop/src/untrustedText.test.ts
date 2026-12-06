// @vitest-environment node
import { ESLint } from "eslint";

// TP-IPC-03 (security model T10, T20; security review 2026-12-03): agent text reaches the window
// only as text. React escapes what it renders, so the window's code never hands anything raw
// HTML or a javascript: URL; the lint refuses each way of doing it. The CSP half of TP-IPC-03 is
// tp_shell_03 in src-tauri/src/lib.rs. ESLint runs from apps/desktop, as `pnpm lint` does.

// ESLint loads its config and plugins once per instance, which takes seconds on a cold CI runner;
// one instance serves every case, and each case gets time for that first load.
const LINT_TIMEOUT_MS = 60_000;
let eslint: ESLint | undefined;

async function problems(code: string): Promise<string[]> {
  eslint ??= new ESLint();
  const [result] = await eslint.lintText(code, {
    filePath: "src/Example.tsx",
  });
  return (result?.messages ?? []).map((m) => m.ruleId ?? "parse");
}

describe("untrusted text in the window", { timeout: LINT_TIMEOUT_MS }, () => {
  it("TP-IPC-03 rendering text is fine", async () => {
    expect(
      await problems(
        "export const A = ({ t }: { t: string }) => <p>{t}</p>;\n",
      ),
    ).toEqual([]);
  });

  it.each([
    [
      "raw HTML in JSX",
      "export const A = ({ t }: { t: string }) => <p dangerouslySetInnerHTML={{ __html: t }} />;\n",
    ],
    [
      "innerHTML",
      "export function a(el: HTMLElement, t: string) {\n  el.innerHTML = t;\n}\n",
    ],
    [
      "outerHTML",
      "export function a(el: HTMLElement, t: string) {\n  el.outerHTML = t;\n}\n",
    ],
    [
      "insertAdjacentHTML",
      'export function a(el: HTMLElement, t: string) {\n  el.insertAdjacentHTML("beforeend", t);\n}\n',
    ],
    [
      "a javascript: link",
      'export const A = () => <a href="javascript:void 0">x</a>;\n',
    ],
    [
      "document.write",
      "export function a(t: string) {\n  document.write(t);\n}\n",
    ],
  ])("TP-IPC-03 %s is refused", async (_what, code) => {
    const found = await problems(code);
    expect(
      found.some((r) => r === "no-restricted-syntax" || r === "no-script-url"),
    ).toBe(true);
  });
});
