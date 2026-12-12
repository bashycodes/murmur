// UI copy stays short: no visible text run in the front-end over MAX
// characters (one short line per setting, CODING_STANDARDS.md "UI copy").
// Scans every string literal in src/ and the hand-written dist/*.html,
// counts each ${…} as one word, and measures each text run between
// block tags (inline tags such as <code> or <a> do not end a run).
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import ts from "typescript";

const MAX = Number(process.env.SHORT_COPY_MAX ?? 100);
const ROOT = fileURLToPath(new URL("..", import.meta.url));

// Not UI copy (icon paths, AI prompts) or unavoidable long runs: a file
// or the first words of a run.
const ALLOW = ["src/lib/icons.ts:", "src/lib/plugin-icons.ts:", "src/lib/voice-action-templates.ts:"];

const walk = (dir) =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) =>
    e.isDirectory() ? walk(join(dir, e.name)) : [join(dir, e.name)],
  );

/** The visible text runs of a piece of markup or plain text. */
export const runs = (s) =>
  s
    .replace(/<(script|style|svg)[\s\S]*?<\/\1>/g, "<>")
    .replace(/<!--[\s\S]*?-->/g, "<>")
    .replace(/<\/?(a|b|code|em|i|kbd|small|span|strong)\b[^>]*>/g, "")
    .split(/<[^>]*>/)
    .map((t) => t.replace(/\s+/g, " ").trim())
    .filter((t) => t.includes(" ") && !t.includes('="'));

/** Every string literal's text, with each ${…} as one word. */
const literals = (file) => {
  const out = [];
  const visit = (n) => {
    if (ts.isStringLiteral(n) || ts.isNoSubstitutionTemplateLiteral(n)) out.push(n.text);
    else if (ts.isTemplateExpression(n)) out.push([n.head.text, ...n.templateSpans.map((s) => s.literal.text)].join("X"));
    if (ts.isImportDeclaration(n)) return;
    ts.forEachChild(n, visit);
  };
  visit(ts.createSourceFile(file, readFileSync(file, "utf8").replace(/\r\n/g, "\n"), ts.ScriptTarget.ES2020, true));
  return out;
};

test("no UI text run is longer than one short line", () => {
  const long = [];
  for (const f of walk(join(ROOT, "src")).filter((f) => f.endsWith(".ts") && !f.endsWith(".d.ts"))) {
    for (const t of literals(f).flatMap(runs)) if (t.length > MAX) long.push(`${relative(ROOT, f).split(/[\\/]/).join("/")}: (${t.length}) ${t}`);
  }
  for (const f of readdirSync(join(ROOT, "dist")).filter((f) => f.endsWith(".html"))) {
    for (const t of runs(readFileSync(join(ROOT, "dist", f), "utf8"))) if (t.length > MAX) long.push(`dist/${f}: (${t.length}) ${t}`);
  }
  const left = long.filter((l) => !ALLOW.some((a) => l.includes(a)));
  assert.deepEqual(left, [], `UI text over ${MAX} chars; shorten it or add it to ALLOW:\n${left.join("\n")}`);
});

test("runs splits on tags and interpolations", () => {
  assert.deepEqual(runs("<p>Short line here.</p><b>x</b>"), ["Short line here."]);
  assert.deepEqual(runs("A <code>b c</code> d<br>e f"), ["A b c d", "e f"]);
});
