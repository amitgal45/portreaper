/// <reference types="node" />
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { describe, expect, it } from "vitest";
import { TABLE_COLUMNS, WIDE_ONLY } from "./table-columns";

/**
 * The rules in table-columns.ts's header: four tracks below a 640 px main column and six from it,
 * every track fixed or one `minmax(0,1fr)` (never `auto`: the header and the rows are separate
 * grids), memory and uptime cells shown only with the six-column template, and both tables'
 * callers using the shared template.
 */

// Vitest runs from the project root; import.meta.url is rewritten under happy-dom, so anchor on cwd.
const root = process.cwd();

const WIDE = /^(@min-\[\d+px\]\/main:)grid-cols-\[/;
const classes = TABLE_COLUMNS.split(/\s+/).filter(Boolean);
const baseTemplates = classes.filter((c) => c.startsWith("grid-cols-["));
const wideTemplates = classes.filter((c) => WIDE.test(c));
const widePrefix = wideTemplates[0]?.match(WIDE)?.[1] ?? "";

/** `grid-cols-[56px_minmax(0,1fr)]` → `["56px", "minmax(0,1fr)"]`. */
function tracks(template: string | undefined): string[] {
  const inner = template?.match(/grid-cols-\[([^\]]*)\]$/)?.[1];
  if (inner === undefined) throw new Error(`no grid-cols-[...] template: ${template}`);
  return inner.split("_");
}

const templates = [
  ["base", () => tracks(baseTemplates[0])],
  ["wide", () => tracks(wideTemplates[0])],
] as const;

describe("TABLE_COLUMNS", () => {
  it("has exactly one base and one wide grid-cols template", () => {
    expect(baseTemplates).toHaveLength(1);
    expect(wideTemplates).toHaveLength(1);
  });

  it("has four base tracks", () => {
    expect(tracks(baseTemplates[0])).toEqual(["56px", "minmax(0,1fr)", "104px", "76px"]);
  });

  it("has six tracks from a 640 px main column", () => {
    expect(widePrefix).toBe("@min-[640px]/main:");
    expect(tracks(wideTemplates[0])).toEqual(["84px", "minmax(0,1fr)", "172px", "78px", "64px", "80px"]);
  });

  it.each(templates)("%s template: every track is px or minmax(0,1fr)", (_, get) => {
    expect(get().filter((t) => !/^(\d+px|minmax\(0,1fr\))$/.test(t))).toEqual([]);
  });

  it.each(templates)("%s template: no content-sized track", (_, get) => {
    expect(get().filter((t) => /auto|min-content|max-content|fit-content/.test(t))).toEqual([]);
  });

  it.each(templates)("%s template: exactly one flexible track", (_, get) => {
    expect(get().filter((t) => t.includes("fr"))).toHaveLength(1);
  });
});

describe("WIDE_ONLY", () => {
  const wideOnly = WIDE_ONLY.split(/\s+/).filter(Boolean);

  it("is hidden, and shown from the six-column template's container query", () => {
    expect(wideOnly).toContain("hidden");
    expect(wideOnly).toContain(`${widePrefix}block`);
  });

  it("has no unprefixed display class but hidden", () => {
    const display = /^(block|flex|grid|inline|inline-block|inline-flex|inline-grid|contents|table)$/;
    expect(wideOnly.filter((c) => display.test(c))).toEqual([]);
  });
});

describe("callers", () => {
  it.each(["src/components/PortTable.vue", "src/components/PortRow.vue"])("%s", (path) => {
    const source = readFileSync(resolve(root, path), "utf8");
    expect(source).toMatch(
      /^import\s*\{(?=[^}]*\bTABLE_COLUMNS\b)(?=[^}]*\bWIDE_ONLY\b)[^}]*\}\s*from\s*"\.\.\/lib\/table-columns";?$/m,
    );
    expect(source).toMatch(/:class="\[\s*TABLE_COLUMNS\b/);
  });
});
