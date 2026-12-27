import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { describe, it } from "node:test";
import { palette } from "../src/palette.ts";

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((at) => {
    const channel = Number.parseInt(hex.slice(at, at + 2), 16) / 255;
    return channel <= 0.03928 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4;
  }) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [dark, light] = [luminance(a), luminance(b)].sort((x, y) => x - y) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

const { background, selection, codeBackground, ...foregrounds } = palette;

describe("aparência", () => {
  it("fundo branco", () => {
    assert.equal(background, "#ffffff");
  });

  it("contraste mínimo de 4,5:1 em todo texto, também no destaque e na seleção", () => {
    for (const [name, color] of Object.entries(foregrounds)) {
      for (const surface of [background, selection, codeBackground]) {
        assert.ok(contrast(color, surface) >= 4.5, `${name} on ${surface}: ${contrast(color, surface).toFixed(2)}`);
      }
    }
  });

  it("o CSS da visualização só usa cores da paleta", () => {
    const css = readFileSync(new URL("../src/island.css", import.meta.url), "utf8");
    const allowed: string[] = Object.values(palette);
    for (const color of css.match(/#[0-9a-f]{3,8}\b/gi) ?? []) assert.ok(allowed.includes(color), color);
  });

  it("os bundles não usam eval nem recurso remoto", () => {
    const read = (name: string) => readFileSync(new URL(`../dist/${name}`, import.meta.url), "utf8");
    const script = read("editor.js");
    assert.doesNotMatch(script, /\beval\(|new Function\b|\bFunction\(["'`]/);
    const style = read("editor.css").replace(/url\("data:[^"]*"\)/g, "");
    assert.doesNotMatch(style, /@font-face|@import|url\(/);
  });
});
