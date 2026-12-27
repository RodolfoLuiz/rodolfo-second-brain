import type { MarkAction } from "./messages.ts";

const COLORS: [MarkAction, string, string][] = [
  ["yellow", "Amarelo", "1"],
  ["green", "Verde", "2"],
  ["blue", "Azul", "3"],
  ["pink", "Rosa", "4"],
];
const OTHERS: [MarkAction, string, string][] = [
  ["underline", "Sublinhar", "U"],
  ["note", "Nota", "N"],
  ["remove", "Remover", "Del"],
];

export const SHORTCUTS: Record<string, MarkAction> = {
  "1": "yellow",
  "2": "green",
  "3": "blue",
  "4": "pink",
  u: "underline",
  n: "note",
  delete: "remove",
};

export interface Toolbar {
  element: HTMLElement;
  show(around: DOMRect, existing: boolean): void;
  hide(): void;
  visible(): boolean;
}

export function createToolbar(page: Document, choose: (action: MarkAction) => void): Toolbar {
  const element = page.createElement("div");
  element.id = "toolbar";
  element.setAttribute("role", "toolbar");
  element.setAttribute("aria-label", "Marcar o trecho");
  element.hidden = true;
  const buttons = new Map<MarkAction, HTMLButtonElement>();
  for (const [action, label, key] of [...COLORS, ...OTHERS]) {
    const button = page.createElement("button");
    button.type = "button";
    button.dataset.action = action;
    button.setAttribute("aria-label", `${label} (${key})`);
    button.title = `${label} (${key})`;
    if (COLORS.some(([color]) => color === action)) button.className = `swatch ${action}`;
    else button.textContent = label;
    button.addEventListener("click", () => choose(action));
    buttons.set(action, button);
    element.append(button);
  }
  element.addEventListener("pointerdown", (event) => event.preventDefault());
  page.body.append(element);
  return {
    element,
    show(around, existing) {
      const remove = buttons.get("remove");
      if (remove) remove.hidden = !existing;
      element.hidden = false;
      const view = page.documentElement;
      const { width, height } = element.getBoundingClientRect();
      const above = around.top - height - 8;
      const top = above >= 4 ? above : Math.min(around.bottom + 8, view.clientHeight - height - 4);
      const left = around.left + around.width / 2 - width / 2;
      element.style.top = `${Math.max(4, top)}px`;
      element.style.left = `${Math.max(4, Math.min(left, view.clientWidth - width - 4))}px`;
    },
    hide() {
      element.hidden = true;
    },
    visible: () => !element.hidden,
  };
}
