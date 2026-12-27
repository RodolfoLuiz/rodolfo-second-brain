# Proposal

## Why

Hoje a leitura, as anotações, a repetição espaçada e as notas de projeto ficam em ferramentas que não conversam entre si, e o fluxo que ligava Obsidian e Anki à skill `aula` depende de um plugin que não está instalado. Um único app local, com um brain pesquisável e isolado por assunto, elimina essa colagem e permite que ferramentas de LLM usem o conhecimento sem misturar contextos.

## What Changes

Esta change cria o app inteiro, chamado `rodolfo-second-brain`, a partir de um repositório vazio, em dez fases. Cada fase termina em algo utilizável.

**Módulos afetados:** Estudo, Projeto, Brain e Cards.

1. **Fundação:** espaços (estudos e projetos), notas em Markdown, persistência local, janela branca e minimalista, testes de arquitetura e linters. Começa por um protótipo descartável que valida o leitor de EPUB na tecnologia de tela escolhida.
2. **Leitor de EPUB:** livros ligados a um ou mais estudos, com sublinhados, marcadores e notas no trecho.
3. **Cards e revisão:** cards por estudo, revisão com FSRS e registro completo e imutável das respostas.
4. **Backup:** cópia consistente no Google Drive e restauração testada.
5. **Sync e criação de cards:** provedor de LLM configurável (Claude Code primeiro), servidor MCP que padroniza os cards e aprovação de rascunhos pelo usuário.
6. **Brain:** busca híbrida (texto, vetores e grafo), ligação explícita entre espaços e conjunto de avaliação.
7. **Projetos e repositórios:** notas do que fazer, do que foi feito, da arquitetura e de pendências, ligadas a um ou mais repositórios e consultáveis pelo MCP.
8. **Google Calendar:** notas ligadas às aulas da agenda, somente leitura.
9. **Frequência adaptativa:** treino periódico do modelo de memória, geral e por estudo, com ativação automática só quando houver melhora comprovada.
10. **Substituição do Obsidian e do Anki:** a skill `aula` passa a usar o app e os dois programas são desinstalados, com confirmação.

### Fora do escopo

- Importar cards ou histórico do Anki.
- Celular e sincronização entre aparelhos.
- Adaptadores de LLM além do Claude Code. A porta e os testes de contrato ficam prontos para API, Antigravity e outros.
- Escrever no Google Calendar.
- Ler ou indexar o código dos repositórios ligados.
- Sugerir ligações entre espaços.
- Abrir EPUB com DRM.

### Exceção registrada

O projeto prefere changes pequenas. Esta reúne tudo a pedido do usuário. Para compensar, as fases são entregues e verificadas em ordem, e as fases 2 a 10 são revistas à luz do que a anterior ensinou antes de começar.

## Capabilities

### New Capabilities

- `desktop-shell`: janela, navegação, tarefas em segundo plano, funcionamento offline e proteção de dados locais.
- `knowledge-spaces`: estudos e projetos como espaços isolados e ligação explícita entre eles.
- `notes`: escrita, organização, modelos, ligações e exportação de notas em Markdown.
- `epub-reader`: biblioteca, leitura e anotações em livros EPUB.
- `flashcards`: cards, fila e sessão de revisão, agendamento e histórico de respostas.
- `card-authoring`: padrão de qualidade, rascunhos, duplicatas e aprovação de cards gerados.
- `llm-providers`: configuração, limites e falhas do provedor de LLM.
- `study-sync`: Sync de um estudo com o brain e com a geração de cards.
- `brain-search`: indexação, busca híbrida, grafo e avaliação da qualidade da busca.
- `mcp-access`: acesso de ferramentas externas a notas, busca e cards, com escopo limitado.
- `projects`: notas de projeto, repositórios ligados e gravação no brain sob demanda.
- `calendar-classes`: aulas do Google Calendar ligadas a notas de estudo.
- `backup-restore`: backup no Google Drive e restauração.
- `adaptive-scheduling`: ajuste automático do modelo de memória a partir das revisões.

### Modified Capabilities

Nenhuma. O projeto ainda não tem specs.

## Impact

- **Código:** monorepo em `D:\dev\projects\brain`, com um workspace Rust e um pequeno pacote JavaScript para o leitor e o editor.
- **Dependências:** Dioxus Desktop, SQLite com FTS5 e sqlite-vec, `fsrs`, `fastembed`, SDK de MCP em Rust, foliate-js e CodeMirror. Os modelos locais são baixados no primeiro uso.
- **Sistemas externos:** Claude Code instalado e autenticado pelo usuário; Google Drive e Google Calendar com credenciais OAuth do próprio usuário.
- **Fora do repositório (fase 10):** `C:\Users\rodol\.agents\skills\aula\SKILL.md`, `D:\dev\projects\aprendizados\AGENTS.md` e a desinstalação do Obsidian e do Anki.
- **Perda aceita:** os 21 cards e as 74 revisões do Anki não são migrados.
