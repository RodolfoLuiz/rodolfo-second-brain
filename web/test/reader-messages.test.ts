import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";
import type { ReaderCommand, ReaderMessage } from "../src/reader/messages.ts";

type Kind = "string" | "number" | "boolean" | "object" | "array" | "string|null";
type Shapes<M extends { type: string }> = {
  [T in M["type"]]: { [K in Exclude<keyof Extract<M, { type: T }>, "type">]: Kind };
};

const host: Shapes<ReaderCommand> = {
  open: {
    bookId: "string",
    url: "string",
    position: "string|null",
    textSize: "number",
    layout: "object",
    readOnly: "boolean",
  },
  check: { bookId: "string", marks: "array" },
  sectionTexts: { bookId: "string" },
  locate: { bookId: "string", id: "string", section: "number", start: "number", end: "number" },
  showMarks: { bookId: "string", marks: "array" },
  goTo: { bookId: "string", target: "string", select: "boolean" },
  turn: { bookId: "string", forward: "boolean" },
  setTextSize: { bookId: "string", percent: "number" },
  setLayout: { bookId: "string", layout: "object" },
  search: { bookId: "string", query: "string", sequence: "number" },
  cancelSearch: { bookId: "string" },
  clearSearch: { bookId: "string" },
  focus: { bookId: "string" },
};

const reader: Shapes<ReaderMessage> = {
  ready: {},
  opened: { bookId: "string", toc: "array" },
  openFailed: { bookId: "string" },
  relocated: { bookId: "string", page: "object", fraction: "number", moved: "boolean", bookmarks: "array" },
  checked: { bookId: "string", marks: "array" },
  sections: { bookId: "string", texts: "array" },
  located: { bookId: "string", id: "string", cfi: "string|null" },
  ordered: { bookId: "string", ids: "array" },
  mark: { bookId: "string", anchor: "object", style: "string", note: "boolean" },
  markCommand: { bookId: "string", id: "string", action: "string" },
  searchResults: { bookId: "string", sequence: "number", chapter: "string", hits: "array" },
  searchProgress: { bookId: "string", sequence: "number", percent: "number" },
  searchDone: { bookId: "string", sequence: "number", truncated: "boolean" },
  external: { bookId: "string", url: "string" },
  key: { key: "string", ctrl: "boolean", shift: "boolean" },
};

function matches(value: unknown, kind: Kind): boolean {
  if (kind === "array") return Array.isArray(value);
  if (kind === "string|null") return value === null || typeof value === "string";
  return typeof value === kind;
}

const examples: Record<"host" | "reader", Record<string, unknown>[]> = JSON.parse(
  readFileSync(new URL("fixtures/reader-messages.json", import.meta.url), "utf8"),
);

describe("mensagens entre a janela e o leitor", () => {
  for (const [side, shapes] of [
    ["host", host],
    ["reader", reader],
  ] as const) {
    it(`os exemplos de ${side} cobrem todos os tipos e campos`, () => {
      const table: Record<string, Record<string, Kind>> = shapes;
      const seen = new Set<string>();
      for (const { type, ...fields } of examples[side]) {
        const shape = table[String(type)];
        assert.ok(shape, `tipo desconhecido: ${type}`);
        assert.deepEqual(Object.keys(fields).sort(), Object.keys(shape).sort(), String(type));
        for (const [name, kind] of Object.entries(shape)) assert.ok(matches(fields[name], kind), `${type}.${name}`);
        seen.add(String(type));
      }
      assert.deepEqual([...seen].sort(), Object.keys(table).sort());
    });
  }
});
