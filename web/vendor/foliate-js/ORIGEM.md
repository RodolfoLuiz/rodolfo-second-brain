# foliate-js

- Origem: https://github.com/johnfactotum/foliate-js
- Commit: `78914aef4466eb960965702401634c2cb348e9b1`
- Licença: MIT (`LICENSE`)

Só os módulos usados para abrir e exibir EPUB. Os arquivos são cópias byte a byte do commit (`SHA256SUMS`).

Ficaram de fora: `comic-book.js`, `fb2.js`, `mobi.js`, `pdf.js`, `vendor/pdfjs`, `vendor/fflate.js`, `tts.js`, `footnotes.js`, `dict.js`, `opds.js`, `quote-image.js`, `uri-template.js`, `reader.js`, `reader.html` e `ui/`. O `vendor/zip.js` foi trocado pelo pacote `@zip.js/zip.js` na mesma versão usada pelo foliate-js, com a licença reunida em `dist/THIRD_PARTY_LICENSES.txt`.

O empacotamento (`scripts/bundle.ts`) troca `allow-same-origin allow-scripts` por `allow-same-origin` no `sandbox` das seções, em `paginator.js` e `fixed-layout.js`, e falha se o trecho original mudar.
