import { JSDOM } from "jsdom";

export const dom = new JSDOM("<!doctype html><html><body></body></html>", { pretendToBeVisual: true });

const names = [
  "window",
  "document",
  "navigator",
  "MutationObserver",
  "getComputedStyle",
  "Node",
  "HTMLElement",
  "Window",
];
for (const name of names) {
  const value = name === "window" ? dom.window : Reflect.get(dom.window, name);
  Object.defineProperty(globalThis, name, { value, configurable: true, writable: true });
}
globalThis.requestAnimationFrame = dom.window.requestAnimationFrame.bind(dom.window);
globalThis.cancelAnimationFrame = dom.window.cancelAnimationFrame.bind(dom.window);
dom.window.Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
dom.window.Range.prototype.getBoundingClientRect = () => ({ top: 0, bottom: 0, left: 0, right: 0 }) as DOMRect;
