const origin = "http://editor.localhost";
const frame = () => document.getElementById("editor-frame");
const shortcuts = "12345enpsfl";
const cardKeys = [" ", "Enter", "1", "2", "3", "4", "u"];

window.addEventListener("message", (event) => {
  if (event.source !== frame()?.contentWindow || event.origin !== origin) return;
  dioxus.send(event.data);
});
window.addEventListener("keydown", (event) => {
  const key = event.key.toLowerCase();
  const shortcut = event.ctrlKey && !event.altKey && !event.shiftKey && shortcuts.includes(key);
  if (!shortcut && !["escape", "f1", "f6", "f11"].includes(key)) {
    sendCardKey(event);
    return;
  }
  event.preventDefault();
  dioxus.send({ type: "key", key, shift: event.shiftKey });
});
function sendCardKey(event) {
  if (event.ctrlKey || event.altKey || event.metaKey || event.repeat) return;
  if (!cardKeys.includes(event.key) || event.target.closest?.("input, textarea, select")) return;
  if ((event.key === " " || event.key === "Enter") && event.target.closest?.("button, summary, a")) return;
  dioxus.send({ type: "cardKey", key: event.key });
}

let present = true;
setInterval(() => {
  const active = !document.hidden && document.hasFocus();
  if (active === present) return;
  present = active;
  dioxus.send({ type: "presence", active });
}, 200);

for (const type of ["dragover", "drop"]) window.addEventListener(type, (event) => event.preventDefault());

function focusEditor(attempts) {
  const target = frame();
  if (target.offsetParent === null) {
    if (attempts > 0) setTimeout(() => focusEditor(attempts - 1), 16);
    return;
  }
  target.focus();
  target.contentWindow.postMessage({ type: "focus" }, origin);
}

// After a focused book closes, the browser may take back the focus just given to the editor.
window.addEventListener("focus", () => {
  setTimeout(() => {
    if (document.activeElement !== frame()) return;
    frame().blur();
    focusEditor(0);
  }, 50);
});

frame().src = `${origin}/frame.html`;
while (true) {
  const message = await dioxus.recv();
  if (message.type === "focus") focusEditor(60);
  else frame().contentWindow.postMessage(message, origin);
}
