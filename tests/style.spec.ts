/** Keeps screens on the shared tokens and components (src/ui/README.md). */
import { expect, test } from "@playwright/test";
// @ts-expect-error there is no @types/node here
import { readFileSync, readdirSync } from "node:fs";

const read = (path: string): string => readFileSync(path, "utf8");
const files: string[] = readdirSync("src", { recursive: true })
  .map((f: string) => `src/${f.replaceAll("\\", "/")}`)
  .filter((f: string) => /\.(vue|css)$/.test(f));
const tokens = new Set(read("src/ui/tokens.css").match(/--[\w-]+(?=:)/g));

const SPACING = /^(padding|margin)(-\w+)?$|^(row-|column-)?gap$/;
const SPACE_VALUE = /^(0|auto|inherit|1px|2px|-?var\(--space-\d\)|calc\(.*)$/;

export function styleFaults(css: string): string[] {
  const faults: string[] = [];
  for (const [, prop, raw] of css.replace(/\/\*[\s\S]*?\*\//g, "").matchAll(/(?<=^|[;{\s"])([a-z-]+)\s*:\s*([^;{}"]+)(?=[;}"]|$)/g)) {
    const value = raw.replace("!important", "").trim();
    const bad = (why: string) => faults.push(`${prop}: ${value}  <- ${why}`);
    if (/#[0-9a-f]{3,8}\b|\b(rgba?|hsla?)\(/i.test(value)) bad("color literal; use a token");
    if (SPACING.test(prop) && !(value.match(/calc\((?:[^()]|\([^()]*\))*\)|[^\s]+/g) ?? []).every((v) => SPACE_VALUE.test(v))) bad("use var(--space-N)");
    if (prop === "font-size" && !/^(var\(--text-|inherit)/.test(value)) bad("use var(--text-*)");
    if (prop === "font-family" && !/^(var\(--font-|inherit)/.test(value)) bad("use var(--font-*)");
    if (prop === "border-radius" && !/^(0|50%|var\(--radius-)/.test(value)) bad("corners are square");
    for (const [, name] of value.matchAll(/var\((--[\w-]+)/g)) {
      if (!name.startsWith("--el-") && !tokens.has(name)) bad(`${name} is not defined in tokens.css`);
    }
  }
  return faults;
}

/** Style blocks and inline `style="…"` of a component; the whole text of a stylesheet. */
const stylesOf = (path: string, text: string) =>
  path.endsWith(".css")
    ? text
    : [...text.matchAll(/<style[^>]*>([\s\S]*?)<\/style>|\sstyle="([^"]*)"/g)].map((m) => m[1] ?? m[2]).join(";\n");

test("components use the shared tokens", () => {
  // tokens define the values; element.css and base.css adapt the library and the page to them
  const own = files.filter((f) => !/src\/ui\/(tokens|element|base)\.css$/.test(f));
  expect(own.flatMap((f) => styleFaults(stylesOf(f, read(f))).map((fault) => `${f}  ${fault}`))).toEqual([]);
});

test("file inputs go through UiFilePicker", () => {
  const own = files.filter((f) => !f.startsWith("src/ui/"));
  expect(own.filter((f) => /type="file"/.test(read(f)))).toEqual([]);
});

test("the check reports literals", () => {
  const faults = styleFaults(
    ".a { color: #fff; padding: 6px var(--space-2); font-size: 13px; font-family: Arial; border-radius: 4px; background: var(--nope); }",
  );
  expect(faults).toHaveLength(6);
  expect(styleFaults(".a:hover { color: var(--text); padding: 0 var(--space-2); margin-left: auto }")).toEqual([]);
});
