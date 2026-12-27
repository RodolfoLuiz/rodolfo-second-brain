export function bookStyles(percent: number): [string, string] {
  const defaults = `
    html { color: #1a1a1a; }
    body { font-family: Cambria, Georgia, "Times New Roman", serif; line-height: 1.55; }
    a:link { color: #0550ae; }
  `;
  const imposed = `
    html { font-size: ${percent}% !important; background: #fff !important; color-scheme: light; }
    body { background: #fff !important; }
    pre { white-space: pre-wrap !important; overflow-wrap: anywhere; }
    table { max-width: 100%; }
    th, td { overflow-wrap: anywhere; }
    math { max-width: 100%; }
    :focus-visible { outline: 2px solid #0550ae; }
    ::selection { background: #b4d5fe; }
  `;
  return [defaults, imposed];
}
