# 0001: leitor de EPUB em Dioxus Desktop com foliate-js

## Pergunta

Dioxus Desktop serve de tela para o app? O foliate-js precisa abrir um EPUB, marcar um trecho, restaurar a marcação no mesmo lugar depois de reiniciar, e o conteúdo do livro não pode executar scripts nem acessar a rede.

## Decisão

**Serve.** Seguir com Dioxus Desktop e foliate-js, com as proteções abaixo. CSP e sandbox sozinhos **não** cumprem "nenhuma conexão de rede": é preciso também sanear os atributos do livro (ou bloquear hosts no WebView2). O app deve usar os dois.

## Versões

| Item | Versão |
|---|---|
| Rust | 1.99.1 MSVC |
| dioxus / dioxus-desktop | 0.7.10 (a 0.8 ainda é alfa) |
| wry / webview2-com / windows | 0.53.5 / 0.38.2 / 0.61.3 |
| WebView2 Runtime | 159.0.4402.78 (atualiza sozinho) |
| foliate-js (MIT) | `78914aef4466eb960965702401634c2cb348e9b1` |
| Livro | *Dom Casmurro*, Project Gutenberg 55752, EPUB3, SHA-256 `6644b16a…e8a04aa`, fora do git |

## O que foi executado

`pwsh -File spike/verificar.ps1` baixa o que falta, abre um processo por passo, grava `spike/saida/resultado.json` e falha se algum critério reprovar. `spike/` é descartável; depois de removido, este documento é o registro.

Desenho testado: a janela Dioxus contém um `iframe` para `http://livro.localhost/leitor.html`, servido por protocolo próprio do app, assim como os módulos do foliate-js e o EPUB. Rust e leitor trocam mensagens tipadas (`document::eval` e `postMessage`). O Rust grava CFI, texto, 64 caracteres antes e depois e a seção em JSON.

## Marcação e restauração

Três frases (acentos, travessões, trecho que atravessa `<i>`, duas seções). Para cada uma: a CFI salva é resolvida, o texto é comparado byte a byte com o gravado e, à parte, os caracteres cobertos pelos retângulos amarelos são comparados com a frase original.

| Passo | Fonte | Resultado |
|---|---|---|
| Criar e conferir no mesmo processo | 16 px | 3/3 |
| Trocar a fonte com o livro aberto | 25,6 px | 3/3 |
| Novo processo | 16 px | 3/3 |
| Novo processo | 27,2 px | 3/3 |
| Novo processo | 12,8 px | 3/3 |

- Caracteres pintados iguais aos da frase em todos os casos (118, 117 e 93, sem contar espaços).
- Controle negativo: uma CFI encurtada em 5 caracteres é reprovada, então a conferência detecta erro.
- Um clique real (CDP) sobre o realce chega ao foliate com o `iframe` do livro sem `allow-scripts`.

| 16 px | Restaurada em 27,2 px |
|---|---|
| ![](0001-leitor/marcacao-fonte-100.png) | ![](0001-leitor/restaurada-fonte-170.png) |

Na segunda captura, o amarelo mais forte até "ch" é o controle negativo (a CFI encurtada) desenhado sobre a marcação verdadeira, que vai até o ponto final.

## Scripts e rede

EPUB sintético gerado por código: script embutido, local e remoto; `onload`, `onerror` e SVG `onload`; imagem, `srcset`, `picture`, SVG `image`, vídeo, áudio, `track`, `object`, `embed`; `iframe` remoto, interno e `srcdoc`; CSS remoto, `@import`, `url()` e `@font-face`; `preload`, `prefetch`, `preconnect`, `dns-prefetch`; `meta refresh`; links, `ping`, `javascript:` e formulário. O leitor percorre as seções, clica por código em links e botões e dá um clique real em um link externo.

Medição: servidor local em `127.0.0.2` que conta conexões TCP e pedidos HTTP, e o NetLog do Chromium para nomes `*.sonda.invalid`.

| Modo | Scripts executados | Conexões TCP | Caminhos pedidos | Hosts de sonda no NetLog |
|---|---|---|---|---|
| **CSP + sandbox + saneamento** | **0** | **0** | **0** | **0** |
| Sem proteção (controle positivo) | 6 marcadores | 66 | 33 | 5 |
| Só sandbox | 0 | 45 | 22 | 5 |
| Só CSP | 0 | 2 a 3 (varia entre execuções) | 0 | 4 |
| CSP + sandbox, sem saneamento | 0 | 2 | 0 | 4 |
| Só a regra de host do WebView2 | 5 marcadores | 0 | 0 | 1 (pedido sem resolução) |

No modo protegido, o texto aparece, e o NetLog da janela inteira só tem `livro.localhost`, `dioxus.index.html` e o WebSocket do Dioxus em `127.0.0.1`.

### CSP (cabeçalho nas respostas de `livro.localhost`)

```
default-src 'none'; script-src 'self'; style-src 'self' blob: 'unsafe-inline'; img-src blob: data:; font-src blob: data:; media-src blob: data:; connect-src 'self'; frame-src blob:; object-src 'none'; base-uri 'none'; form-action 'none'
```

Junto: `X-DNS-Prefetch-Control: off` e `Cache-Control: no-store`. Os documentos `blob:` do livro herdam essa CSP.

### Sandbox

- `iframe` do leitor na janela do app: `allow-scripts allow-same-origin`. A origem é `livro.localhost`, diferente da do app.
- `iframe` de cada seção, criado pelo foliate-js: `allow-same-origin`. O original é `allow-same-origin allow-scripts` (contorno para WebKit), trocado no `paginator.js` e no `fixed-layout.js` ao servir.

### Saneamento (`book.transformTarget`, evento `data`, em XHTML, HTML e SVG)

- `link`: `rel` vira `stylesheet` ou é removido.
- `meta http-equiv` (exceto `content-type`) e `srcdoc`: removidos.
- `src`, `srcset`, `href`, `data`, `poster`, `background`, `action`, `formaction`, `ping`, `manifest` com destino `http(s)`, `ws(s)` ou `ftp`: removidos. Em `a` e `area`, `href` vira `externo:<url>`, e o app decide o que fazer no evento `external-link`.

Só atributos mudam. Nenhum nó é criado ou removido, para não deslocar CFIs.

### Regra de host

`--host-resolver-rules="MAP * ~NOTFOUND , EXCLUDE 127.0.0.1"` em `with_windows_browser_args`. Os passos de marcação rodaram com ela ligada.

## Armadilhas para as tarefas 1.15 e 2.5 a 2.7

Medidas no protótipo:

- A CSP não impede `preconnect`: `link rel` e a navegação de um `iframe` bloqueado abrem conexão TCP sem pedido HTTP. Um contador só de pedidos daria falso zero.
- O sandbox sozinho não bloqueia recursos remotos.
- `window.ipc` e `parent.ipc` existem dentro do livro. Sem o bloqueio de scripts, o livro alcança o IPC do app.
- `view.goTo({ index, anchor })` falha em silêncio; usar `view.renderer.goTo`.
- O texto de `range.toString()` preserva as quebras de linha do XHTML. A busca pela citação (decisão 4) precisa normalizar espaços.
- Ao trocar de seção, o overlay é recriado. As marcações precisam ser adicionadas de novo (evento `create-overlay`).
- A CFI depende do DOM. O saneamento é parte do formato salvo: mudar nós exige migrar as âncoras.
- O Dioxus não tem o atributo tipado `sandbox`; usar `"sandbox": ...` no `rsx!`.
- O `dioxus-desktop` 0.7.10 só compila em release com a feature `devtools`. O DevTools continua desligado, porque o padrão do `wry` segue `debug_assertions`.
- O WebView2 acrescenta aos argumentos do app o que estiver em `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS`, inclusive a porta de depuração. O release se relança sem as variáveis `WEBVIEW2_*`.
- `with_windows_browser_args` substitui os argumentos padrão do wry; repetir `--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection`.
- O NetLog é uma boa checagem de rede no teste da 2.5 (`--log-net-log`).

Lidas no código-fonte, não executadas:

- O `index.html` do Dioxus usa `<script type="module">` embutido, e o `eval` usa `AsyncFunction`. Uma CSP estrita na janela principal quebra o app; por isso o livro fica em origem própria, com CSP própria.
- O wry 0.53.5 recusa janelas novas quando não há tratador. Manter assim e cancelar `external-link`.
- O dioxus-desktop abre no navegador do sistema qualquer navegação `http(s)` da janela principal. Conteúdo de livro nunca pode navegar o topo.

## Não verificado

- EPUB de layout fixo, fontes embutidas ofuscadas, sumário, busca e retomada de posição.
- Seleção com o mouse (a seleção foi criada por código) e o fluxo de âncora perdida.
- Se uma mensagem enviada de dentro do `iframe` do livro por `window.ipc` chega ao Rust.
- Outras versões do WebView2. O teste da tarefa 2.5 precisa continuar no repositório, porque o runtime atualiza sozinho.
- Efeito isolado de `X-DNS-Prefetch-Control`.
