# Proposal

## Why

Hoje o app mostra o livro ou a nota da aula, nunca os dois, e a aula não sabe o que foi marcado no livro enquanto ela era estudada. Quem estuda uma aula com um livro precisa alternar telas e perde o vínculo entre os trechos e a aula.

A leitura em si também atrapalha: o livro não rola, só pula páginas inteiras, e parte dos gestos da roda e do touchpad é ignorada ou vira página depois da hora.

## What Changes

Módulo afetado: **Estudo** (leitor e aulas). O servidor MCP ganha consulta às aulas.

Leitura:

- Rolagem contínua como modo inicial, com passagem ao capítulo vizinho nas bordas.
- Modo de páginas como opção, com exatamente uma página por gesto.
- Largura do texto e espaço entre linhas ajustáveis, além do tamanho da letra.
- Modo foco, sem o menu e as barras.

Livro com aula:

- Abrir um livro do estudo ao lado de uma aula, a partir da aula ou do livro. O livro é sempre opcional, e livro e aula podem ser trocados ou fechados a qualquer momento.
- Manter os dois sempre lado a lado, com divisória ajustável e o menu recolhido para dar espaço.
- Mostrar, ao lado do livro, a nota da aula e a lista de marcações feitas nela, de um ou mais livros.
- Vincular à aula aberta as marcações e notas feitas no livro. Elas continuam no livro, sem cópia. Sem aula aberta, nada muda em relação a hoje.
- Vincular, mudar de aula ou desvincular uma marcação depois, inclusive as antigas, sem apagá-la do livro.
- Preservar o vínculo quando a aula for remarcada ou excluída na agenda.
- Lembrar o último livro usado em cada aula, como atalho.
- Listar aulas e ler as marcações de uma aula pelo MCP, somente leitura, para que a skill `aula` considere o que foi anotado no livro.

Fora do escopo:

- Livro obrigatório ou fixo por aula, por regra ou por estudo.
- Uma marcação em mais de uma aula ao mesmo tempo.
- Copiar marcações para o texto da nota.
- Duas janelas, dois livros lado a lado ou nota comum (sem aula) ao lado do livro.
- Vários capítulos em um único texto contínuo, fundo escuro e troca de fonte.
- Sugerir capítulo ou vincular automaticamente marcações antigas.
- Mudar o que o Sync grava, o que a busca encontra ou o que a exportação em Markdown gera.

## Capabilities

### New Capabilities

- `class-reading`: ler um livro junto com uma aula e manter as marcações vinculadas à aula em que foram feitas.

### Modified Capabilities

- `epub-reader`: ganha rolagem contínua, modo de páginas confiável, ajustes de texto e modo foco.
- `mcp-access`: passa a oferecer a consulta de aulas e das marcações de cada uma.

As duas já estão em `openspec/specs`.

## Impact

- **Domínio:** `reading` (vínculo da marcação e último livro) e `classes` (aula com marcações não é descartada nem muda de estudo).
- **Dados:** migração 011, com duas tabelas novas. Nenhuma tabela existente muda.
- **Leitor:** `web/src/reader` (roda, teclado, modos e estilos) e as mensagens trocadas com o app. O foliate-js não muda.
- **Tela:** `driving-desktop` (telas de livro, nota e aulas, troca de tela, divisória e estilos).
- **MCP:** duas ferramentas novas em `driving-mcp`. O app e o servidor precisam ser atualizados juntos, porque o servidor recusa um banco de outra versão.
- **Fora do repositório:** a skill `aula` em uso, atualizada a partir da cópia em `docs/skill-aula`.
- Nenhuma dependência nova.
