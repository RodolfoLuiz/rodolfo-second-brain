const origin = "http://livro.localhost";
const frame = () => document.getElementById("reader-frame");
const keys = ["arrowleft", "arrowright", "pageup", "pagedown", " ", "t", "m", "b", "/", "+", "=", "-"];

const relay = (event) => {
  if (event.source !== frame()?.contentWindow || event.origin !== origin) return;
  dioxus.send(event.data);
};
const press = (event) => {
  const key = event.key.toLowerCase();
  if (!frame() || event.ctrlKey || event.altKey || event.metaKey || !keys.includes(key)) return;
  const tag = event.target.tagName;
  if (["INPUT", "TEXTAREA", "SELECT"].includes(tag) || (tag === "BUTTON" && key === " ")) return;
  if (event.target.closest?.("[role=separator]") && key.startsWith("arrow")) return;
  if (event.target.closest?.("aside, .class-marks") && ["pageup", "pagedown", " "].includes(key)) return;
  event.preventDefault();
  dioxus.send({ type: "key", key, ctrl: false, shift: event.shiftKey });
};
window.addEventListener("message", relay);
window.addEventListener("keydown", press);

frame().src = `${origin}/leitor.html`;
while (true) {
  const message = await dioxus.recv();
  if (message.type === "close") break;
  if (message.type === "focus") frame()?.focus();
  frame()?.contentWindow.postMessage(message, origin);
}
window.removeEventListener("message", relay);
window.removeEventListener("keydown", press);
