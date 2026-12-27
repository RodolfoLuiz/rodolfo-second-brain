const origin = "http://editor.localhost";
const frame = () => document.getElementById("editor-frame");
const shortcuts = "12345enps";

window.addEventListener("message", (event) => {
  if (event.source !== frame()?.contentWindow || event.origin !== origin) return;
  dioxus.send(event.data);
});
window.addEventListener("keydown", (event) => {
  const key = event.key.toLowerCase();
  const shortcut = event.ctrlKey && !event.altKey && !event.shiftKey && shortcuts.includes(key);
  if (!shortcut && key !== "escape" && key !== "f1") return;
  event.preventDefault();
  dioxus.send({ type: "key", key, shift: event.shiftKey });
});
for (const type of ["dragover", "drop"]) window.addEventListener(type, (event) => event.preventDefault());

function focusEditor(attempts) {
  const target = frame();
  if (target.offsetParent === null) {
    if (attempts > 0) requestAnimationFrame(() => focusEditor(attempts - 1));
    return;
  }
  target.focus();
  target.contentWindow.postMessage({ type: "focus" }, origin);
}

frame().src = `${origin}/frame.html`;
while (true) {
  const message = await dioxus.recv();
  if (message.type === "focus") focusEditor(60);
  else frame().contentWindow.postMessage(message, origin);
}
