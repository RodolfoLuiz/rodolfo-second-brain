# Design

## Context

Motivação em `proposal.md`. O repositório contém apenas o OpenSpec: não há código nem git inicializado.

Fatos verificados em 26/12/2026:

- **Máquina alvo:** Ryzen 5 3600, 32 GB de RAM, RTX 2060 com 6 GB, Windows 11, WebView2 presente.
- **Ferramentas:** Rust 1.99.1 (MSVC), clippy, rustfmt, cargo-deny 0.20.2, Node 26, Claude Code 2.1.358. O `gh` está sem login.
- **Referência de lint:** `D:\dev\projects\money\backend` (`rustfmt.toml`, `deny.toml`, `[workspace.lints]`) e `money\lefthook.yml`.
- **Skill `aula`:** cita o vault `C:\Users\rodol\Documents\Estudos`, que só tem dois modelos de nota.

## Goals / Non-Goals

**Goals:**

- Um monólito em que o compilador e os testes impeçam dependências do domínio para fora.
- Isolamento entre espaços garantido pela estrutura dos dados, não por disciplina em cada consulta.
- Trocar tela, LLM, modelo de embeddings ou agendador mexendo em um único adaptador.
- Decisões de busca e de agendamento guiadas por medição.

**Non-Goals:**

- Servidor, multiusuário ou sincronização entre aparelhos.
- Abstrair o SQLite para outros bancos.
- Criar algoritmo próprio de repetição espaçada.

## Decisions

### 1. Workspace em crates, um processo

```
driving-desktop   driving-mcp           (entrada)
        \            /
         v          v
  sync   backup   (orquestração de casos de uso)
         |
         v
  spaces notes reading cards brain projects classes   (domínio + portas)
         |
         v
       kernel

  adapter-sqlite  adapter-fsrs  adapter-embeddings  adapter-llm
  adapter-google  adapter-epub  adapter-system      (saída, implementam portas)

  app        raiz de composição: binários `rodolfo-second-brain` e `rodolfo-second-brain-mcp`
  testkit    relógio, provedor de LLM e repositórios falsos
  arch-tests regras de dependência
```

- Contextos dependem só de `kernel`. Única exceção: `brain` depende de `spaces` por causa de `SearchScope`. `sync` e `backup` dependem dos contextos. Só `app` conhece adaptadores.
- `arch-tests` lê o grafo com `cargo_metadata` e falha se surgir uma dependência fora da lista permitida. Também verifica que contextos e `kernel` só usam crates externas de uma lista curta (`thiserror`, `uuid`, `time`, `serde`).
- Portas são síncronas. Trabalho longo roda em uma thread de tarefas. Apenas `driving-mcp` e a tela usam runtime assíncrono.

*Alternativa:* um crate com módulos. Descartada porque módulos não impedem imports indevidos em tempo de compilação.

### 2. Contextos, agregados e portas

| Contexto | Agregados | Portas principais |
|---|---|---|
| `spaces` | `Space`, `SpaceLink` | `SpaceRepository` |
| `notes` | `Note`, `NoteTemplate`, `Attachment` | `NoteRepository`, `SpaceReach`, `ExportTarget` |
| `reading` | `Book`, `StudyBook` (posição, marcações) | `BookRepository`, `EpubInspector` |
| `cards` | `Card`, `CardDraft`, `ReviewLog`, `MemoryModel` | `CardRepository` (cards e histórico, na mesma transação), `Studies`, `Scheduler`, `ModelTrainer` |
| `brain` | `Chunk`, `GraphNode`, `GraphEdge`, `EvalSet` | `ChunkIndex`, `GraphRepository`, `Embedder`, `Reranker` |
| `projects` | `ProjectBoard`, `RepoLink` | `ProjectRepository`, `RepoLocator` |
| `classes` | `ClassEvent`, `ClassRule` | `CalendarSource`, `ClassRepository` |
| `sync` | `SyncRun`, `SyncItem` | `CardGenerator`, `ConceptExtractor`, `SyncRepository` |
| `backup` | `Manifest` | `SnapshotSource`, `BackupStore`, `BackupLog`, `RestoreArea`, `DatabaseCheck` |

`kernel` contém identificadores (UUIDv7), `SpaceId`, `SourceRef` e as portas `Clock`, `IdGenerator`, `SecretStore` e `BlobStore`. `BlobStore` fica aqui porque `notes` e `reading` a usam e um contexto não depende do outro. `SpaceReach` informa a `notes` os espaços ao alcance, e `app` a implementa sobre `spaces`.

### 3. Tela em Dioxus Desktop, com ilhas em JavaScript

A tela chama os casos de uso diretamente, no mesmo processo. O leitor (foliate-js, MIT) e o editor (CodeMirror 6, MIT) são ilhas em JavaScript que trocam mensagens tipadas com o Rust. O pacote fica em `web/`, com foliate-js fixado por commit e lint pelo Biome. Os bundles gerados são versionados para que `cargo build` não exija Node, e o CI verifica se correspondem à fonte.

O leitor fica em um `iframe` de origem própria (`livro.localhost`), servido por protocolo local e com CSP própria. A janela principal não aceita CSP estrita, porque o Dioxus usa script embutido. Três camadas impedem scripts e rede, com os valores exatos em `docs/decisoes/0001-leitor.md`:

1. CSP e sandbox sem `allow-scripts` nas seções do livro.
2. Saneamento dos atributos do livro antes de exibir. Sem ele, `preconnect` abre conexões que a CSP não impede. O saneamento muda só atributos: criar ou remover nós deslocaria as CFIs já salvas.
3. Regra de host no WebView2, que recusa qualquer endereço externo.

Bloquear scripts é obrigatório, porque o IPC do app é visível de dentro do livro. O teste que comprova o bloqueio fica no repositório, já que o WebView2 se atualiza sozinho.

*Alternativas:* Tauri + TypeScript (preterida pelo usuário, que quer a tela em Rust); Tauri + Leptos (exige WASM e serialização, e o Leptos está em [manutenção leve](https://github.com/leptos-rs/leptos/issues/4707)); egui ou Slint (não exibem EPUB). O Readest resolve problema parecido, mas é AGPL-3.0: não copiar código.

**Portão:** cumprido em 26/12/2026. O protótipo abriu um EPUB, criou marcações e as restaurou no mesmo lugar após reiniciar e mudar o tamanho da letra.

### 4. Ancoragem das marcações

Cada marcação guarda a posição CFI, o texto citado, até 64 caracteres antes e depois e o capítulo. Ao abrir, usa a CFI. Se o texto não conferir, procura a citação com o contexto, normalizando espaços e quebras de linha, que o EPUB preserva do arquivo de origem. Se não achar, lista a anotação como sem posição. O livro é identificado pelo SHA-256 do arquivo.

### 5. Persistência em SQLite

Um único arquivo em `%LOCALAPPDATA%\rodolfo-second-brain\data`, em modo WAL, com `foreign_keys` ligado e `busy_timeout` de 5 s. `rodolfo-second-brain` e `rodolfo-second-brain-mcp` abrem o mesmo arquivo. Escritas são transações curtas, e nenhuma espera por LLM ou rede dentro de transação. Livros e imagens ficam em `blobs\<sha256>`.

Migrações são numeradas e só avançam (`rusqlite_migration`). Antes de migrar, o app copia o banco pela API de backup do SQLite. Um banco de versão mais nova é recusado.

| Migração | Fase | Tabelas |
|---|---|---|
| 001 | 1 | `space`, `space_link`, `note`, `note_link`, `note_tag`, `note_template`, `attachment`, `setting` |
| 002 | 2 | `book`, `study_book`, `annotation` |
| 003 | 3 | `card`, `card_state`, `review_log`, `memory_model`, `study_option` |
| 004 | 4 | `backup_run` |
| 005 | 5 | `sync_run`, `sync_item`, `card_draft`, `job` |
| 006 | 6 | `chunk_space`, `chunk`, `chunk_fts_<n>`, `embedding_model`, `chunk_vec_<m>`, `graph_node`, `graph_edge`, `eval_question`, `eval_run` |
| 007 | 6 | `card_image` |
| 008 | 7 | `project_item`, `repo_link` |
| 009 | 8 | `calendar_source`, `class_rule`, `class_event` |
| 010 | 9 | `model_evaluation`, `model_activation`, `model_option` |

Toda tabela de conteúdo tem `space_id NOT NULL`. `memory_model` não tem, porque guarda versões imutáveis de parâmetros, sem conteúdo, e o modelo geral vale para vários estudos. `book` também não: é o arquivo compartilhado, e o vínculo com cada estudo fica em `study_book`. `embedding_model` e `eval_run` também não, porque não guardam conteúdo. `chunk_fts_<n>` (uma por espaço) e `chunk_vec_<m>` (uma por modelo) são criadas na primeira escrita, e a conferência de um backup aceita só as que o próprio banco declara em `chunk_space` e `embedding_model`. `review_log` tem gatilhos que recusam UPDATE e DELETE. Desfazer é um novo registro que aponta para o anterior.

`unsafe_code = "forbid"` vale para todo o workspace, exceto `adapter-sqlite`, que usa `deny` com uma única permissão local para registrar o sqlite-vec.

### 6. Isolamento por construção

- `SearchScope` só é criado por `spaces`, a partir de um espaço e de suas ligações diretas. As portas do `brain` recebem `SearchScope`, nunca uma lista livre de ids.
- **Texto:** uma tabela FTS5 por espaço. Em uma tabela única, o BM25 usaria estatísticas de todos os espaços, e o conteúdo de um alteraria o ranking de outro mesmo com filtro.
- **Vetores:** `space_id` é partition key no sqlite-vec, com busca exata.
- **Espaços ligados:** cada espaço é consultado separadamente e as listas são fundidas.
- **Grafo:** nós pertencem a um espaço. Entre espaços, a busca só segue o `SpaceLink`.

*Alternativa:* um banco por espaço. Isolaria ainda mais, mas complicaria backup, ligações e revisão de todos os estudos.

### 7. Busca

```
pergunta --> FTS5 (50) --+
                         +--> RRF --> [grafo] --> [reranker] --> 10 resultados
         --> vetores(50)-+            desligados até provarem ganho
```

- **Trechos:** divididos por título e parágrafo, com alvo de 300 a 500 tokens. O título da nota e o caminho dos títulos acompanham o trecho. Marcações de livro são trechos próprios.
- **FTS5:** `unicode61` com `remove_diacritics 2`, por causa do português e do francês. A pergunta é escapada, sem expor a sintaxe do FTS: cada palavra vira uma frase entre aspas, as frases são unidas por OU (até 64), e o apóstrofo separa palavras. O título e o caminho dos títulos são indexados junto com o texto.
- **Fusão:** RRF com k = 60, que não precisa de rótulos. Com o conjunto de avaliação pronto, comparar com combinação convexa, que [tende a generalizar melhor e exige poucos exemplos](https://arxiv.org/pdf/2210.11934).
- **Grafo:** a expansão tem um salto. A literatura mostra ganho em perguntas de vários passos e [perda frequente nas diretas](https://arxiv.org/html/2506.05690v3); por isso começa desligada.
- **Relações:** as que vêm do conteúdo do usuário (nota e tag, marcação e livro) contam como feitas por ele; só as extraídas por modelo são `llm`. Uma aresta nunca cruza espaços. Ligações entre notas de espaços ligados são lidas de `note_link`, com o escopo do momento.
- **Espaços ligados:** a fusão usa a posição em cada espaço, sem preferir a origem. Reavaliar com o conjunto de perguntas (6.10).
- **Regra de ativação:** ao menos 60 perguntas reais, com 15 ou mais por idioma. O recurso liga se o nDCG@10 subir com intervalo de confiança de 95% (bootstrap por pergunta) acima de zero e o p95 ficar abaixo de 1,5 s.
- **Vizinho aproximado:** não usado. A busca exata basta para volume pessoal e preserva a precisão. Os índices ANN do sqlite-vec ainda estão em versão alfa.
- **sqlite-vec:** `0.1.9`, a última estável em 27/12/2026 (a `0.1.10` é alfa), compilada junto com o SQLite do `rusqlite` 0.43.0. Distância de cosseno, `space_id` como partition key, até 8192 dimensões e 4096 vizinhos por consulta. O registro da extensão é o único `unsafe` do workspace.

### 8. Modelos locais

BGE-M3 (1024 dimensões) para embeddings e bge-reranker-v2-m3 como reranker, via `fastembed`. Comparar com Qwen3-Embedding-0.6B e EmbeddingGemma-300M no conjunto de avaliação antes de fixar o padrão. A GPU usa DirectML quando disponível, com retorno automático à CPU. Memória e latência precisam ser medidas na máquina alvo.

Revisto em 27/12/2026, sem baixar modelos. A entrar no Cargo na 6.5: `fastembed` `=8.1.2` (Apache-2.0, Rust 1.88), que exige `ort` `=2.0.0-rc.15` (MIT ou Apache-2.0, ainda candidata, Rust 1.92) com a feature `directml`. O `ort` baixa o ONNX Runtime 1.31 já compilado durante o build.

| Modelo | Como o `fastembed` o carrega | Dimensões | Arquivos principais | Licença no Hugging Face |
|---|---|---|---|---|
| BGE-M3 completo | `EmbeddingModel::BGEM3` (ONNX, `BAAI/bge-m3`) | 1024 | 2,27 GB | MIT |
| BGE-M3 int8 | `Bgem3Model::BGEM3Q` (só CPU; `gpahal/bge-m3-onnx-int8`) | 1024 | 570 MB | MIT |
| Reranker v2-m3 | `RerankerModel::BGERerankerV2M3` (`rozgo/bge-reranker-v2-m3`) | | 2,27 GB | não declarada na cópia ONNX |
| EmbeddingGemma-300M | ONNX, completo ou Q4 | 768 | 1,23 GB ou 197 MB | Gemma, com termos próprios |
| Qwen3-Embedding-0.6B | backend `candle` (feature `qwen3`), sem DirectML | 1024 | 1,19 GB | Apache-2.0 |

Na 6.5, decidir antes de distribuir: a licença do reranker convertido, os termos do Gemma, se o Qwen3 vale um segundo backend (CPU apenas, nesta máquina) e a licença do `DirectML.dll`.

Os modelos são carregados na primeira busca ou indexação. Cada modelo tem sua própria tabela de vetores, e a troca só acontece após a reindexação completa.

### 9. Provedor de LLM

`sync` define `CardGenerator` e `ConceptExtractor`. `adapter-llm` as implementa com um registro de provedores, cada um declarando se suporta MCP e saída por schema. A configuração escolhe provedor, modelo e esforço por tarefa. O padrão é Claude Code com `claude-sonnet-5-6` e esforço `medium`. Uma suíte de contrato única roda contra todos os provedores.

**Claude Code:** `claude -p` com a entrada por stdin, em diretório neutro, `--output-format json`, `--tools ""`, `--strict-mcp-config`, `--no-session-persistence`, `--system-prompt`, `--model` e `--effort`.

- **Geração de cards:** `--mcp-config` aponta para `rodolfo-second-brain-mcp` preso ao estudo e à execução, e só as ferramentas de cards são permitidas.
- **Extração de conceitos:** fora desta versão, por decisão do usuário em 27/12/2026: a busca por significado já aproxima notas parecidas, e extrair enviaria mais texto ao Claude. O adaptador existe e tem testes (sem MCP, com `--json-schema`), mas nenhuma tela o chama.
- **Login:** `--bare` é proibido, porque [não usa a assinatura](https://code.claude.com/docs/en/headless). A documentação avisa que ele será o padrão do `-p` no futuro; a verificação do provedor deve detectar essa mudança e deixar tarefas pendentes.
- **Cobrança:** `ANTHROPIC_API_KEY` e variáveis equivalentes são removidas do ambiente do processo filho no modo assinatura.
- **Processo:** executado em um Job Object do Windows, para encerrar também os filhos no tempo limite.

Provedores sem MCP confiável devolvem cards por schema, que passam pelo mesmo validador.

O app nunca lê nem intermedeia credenciais do Claude. Cada usuário usa o próprio Claude Code, e o nome do app [não cita o produto](https://code.claude.com/docs/en/legal-and-compliance).

*Alternativa:* chamar a API direto. Descartada agora porque o usuário não tem acesso a ela.

### 10. MCP

`rodolfo-second-brain-mcp` é um segundo binário da mesma composição, por stdio, com o SDK `rmcp`. O escopo vem de `--space` (um ou mais) ou do repositório do diretório atual. O perfil `--profile cards` expõe só as ferramentas de cards.

Ferramentas: `list_spaces`, `search_brain`, `list_notes`, `read_note`, `create_note`, `update_tool_note`, `get_card_rules`, `find_similar_cards`, `propose_cards`.

As regras de card vivem no contexto `cards` e são chamadas tanto pelo MCP quanto pelo Sync. A detecção de parecidos usa trigramas na fase 5 e passa a usar também embeddings na fase 6.

*Alternativa:* o MCP conversar com o app aberto. Descartada porque exigiria o app aberto.

O banco é aberto a cada chamada e fechado em seguida: assim o app pode migrar ou restaurar um backup com uma conexão aberta, e a versão é conferida sempre. Durante a chamada, uma trava compartilhada adia migrações. O servidor não migra nem recupera nada. Espaços ligados ampliam só a busca, nunca o que a conexão pode listar, ler ou escrever.

Na geração do Sync, a tarefa vai ao servidor pelo ambiente do processo, que o modelo não altera, e `propose_cards` só aceita aquela origem. O servidor deixa um recibo quando recebe a proposta; sem ele, o trecho continua pendente, mesmo que a CLI termine com sucesso.

### 11. Sync

Cada item tem um hash do conteúdo normalizado. O Sync monta a diferença, grava trechos no brain em transações curtas e enfileira a geração de cards por trecho. Rascunhos carregam o id da execução; se um trecho falha, seus rascunhos são descartados e ele volta a pendente. Antes da fase 6, o Sync gera só cards. Ao entrar a fase 6, o conteúdo já sincronizado é indexado uma vez.

A fila guarda só a origem e o hash de cada trecho, sem o texto, que é lido na hora de gerar. Cada tarefa tem uma concessão com prazo e um número de tentativa: se o processo morre, outro a retoma, e o resultado atrasado do primeiro é recusado. Os rascunhos levam execução, item e tentativa, e só aparecem quando a tarefa termina; por isso o `rodolfo-second-brain-mcp` recebe esses três dados, a origem e o hash, além do estudo. Ele é composto só com a caixa de propostas, sem acesso à gravação de cards. O app devolve à fila as tarefas interrompidas ao abrir, depois de garantida a instância única.

**Trechos e hashes** (`sync`):

- Uma nota é dividida em blocos (parágrafo, lista, tabela, código, fórmula, citação), e títulos são fronteiras. Um bloco nunca é cortado.
- Um trecho junta blocos até 1.600 caracteres (cerca de 400 tokens). Uma sobra abaixo de 400 entra no anterior, e a folga até 2.400 deixa um parágrafo crescer sem partir o trecho. Um bloco acima de 20.000 fica de fora e é avisado na prévia.
- Para um parágrafo alterado reprocessar um só trecho, os trechos já concluídos são reconhecidos no texto atual onde estiverem, e só o que sobra é redividido.
- Hash `excerpt-v1`: SHA-256 dos blocos, com fim de linha LF, sem espaço no fim das linhas e prosa com espaços colapsados. Título da nota e caminho de títulos acompanham o trecho, mas não entram no hash. Mudar essa definição reprocessa tudo.
- Cada marcação de livro com texto ou nota é um trecho próprio. Marcador sem nota não entra.
- Nada é enviado sem a confirmação do usuário para o provedor configurado.
- O que foi excluído aparece na prévia como removido enquanto o brain não existir para dizer o que ele ainda guarda (fase 6).

### 12. Agendamento e modelo adaptativo

A crate `fsrs` 7 fica atrás de `Scheduler` e `ModelTrainer`. Padrões: retenção de 90%, um passo de aprendizado de 10 minutos e virada do dia às 4h, no fuso local. O [manual do Anki](https://docs.ankiweb.net/deck-options.html) recomenda 90%, passos concluídos no mesmo dia e retenção abaixo de 97%.

Não há frequência fixa: o intervalo ótimo [depende do prazo de retenção](https://pubmed.ncbi.nlm.nih.gov/19076480/).

**Por que três níveis:** no [srs-benchmark](https://github.com/open-spaced-repetition/srs-benchmark), o FSRS-7 tem log loss de 0,3620 com parâmetros padrão, 0,3489 com um conjunto por deck e 0,3401 com um conjunto por usuário. Separar cedo demais piora a previsão.

**Processo por estudo, no máximo a cada 30 dias:**

1. Ordenar revisões por tempo; os 20% mais recentes viram validação.
2. Treinar os candidatos geral e do estudo só com dados anteriores ao corte. O corte temporal também vale para os outros estudos no modelo geral.
3. Comparar o log loss dos candidatos e do ativo na mesma validação.
4. Ativar o melhor candidato se o intervalo de 97,5% da diferença (bootstrap por card) ficar abaixo de zero.
5. Treinar de novo com todos os dados, salvar a versão e recalcular o estado de memória pelo histórico, sem mudar datas já marcadas.

Os mínimos (400 e 100 revisões) são um ponto de partida conservador, não um valor da literatura.

**Por que 97,5%:** escolher o melhor de dois candidatos dá duas chances de erro. Nas simulações de 27/12/2026 com um estudo vizinho e memória igual à padrão, o intervalo de 95% trocou de modelo sem motivo em 5,8% dos casos (466 de 8.000), acima da meta de 5%. Com 97,5% (correção de Bonferroni) foram 4,0% (317 de 8.000), e 3,4% somando seis reavaliações mensais.

**O custo é a demora:** com memória diferente da padrão, a troca certa ocorre em 5% a 26% das avaliações com 500 revisões, 37% a 38% com 2.500, 76% a 89% com 6.000 e 92% a 98% com 12.000. Os mínimos permitem avaliar, mas a adaptação costuma exigir milhares de revisões.

### 13. Google

OAuth para app instalado, com PKCE e retorno em endereço local. Escopos separados: `drive.file` no backup e `calendar.readonly` na agenda, pedidos só quando cada função é ativada. Tokens ficam no cofre do Windows. O Google pode revogar a concessão inteira do projeto; por isso, ao desconectar uma função, o app confere a outra e avisa se ela também caiu.

O repositório não traz credenciais: cada usuário cria seu cliente OAuth, com guia em `docs/google.md`. O guia orienta publicar o app como "In production", porque em "Testing" o [token expira em 7 dias](https://developers.google.com/identity/protocols/oauth2).

### 14. Backup

Um arquivo com o retrato do banco (API de backup do SQLite) e um manifesto com hashes. Livros e imagens são enviados uma vez, por hash, e referenciados pelo manifesto; só são removidos quando nenhum backup mantido os cita. A verificação compara o tamanho e o hash informados pelo Drive. A restauração valida em pasta temporária e troca os diretórios no fim.

Os dados ficam em `<raiz>/data` (banco e blobs), a pasta trocada na restauração; logs e modelos ficam fora dela. Um diário no disco permite que a próxima abertura termine ou desfaça uma troca interrompida. Essa recuperação também apaga pastas temporárias, então só roda depois de garantida a instância única, e nunca no `rodolfo-second-brain-mcp`. Os dados substituídos ficam em `<raiz>/previous` até o usuário removê-los.

Um livro ou imagem ausente ou corrompido na origem faz o backup falhar, com a lista do que falta, em vez de concluir incompleto. Uma tentativa incompleta com mais de 7 dias é removida do destino depois que um novo backup conclui.

No Drive, os arquivos são identificados por `appProperties`, não pelo nome, e só esses são removidos, em definitivo, porque a lixeira continuaria ocupando a cota. O Drive não tem trava: um arquivo de concessão de 1 hora evita backups simultâneos na prática, sem garantia entre duas máquinas.

### 15. Qualidade e repositório

Monorepo: app, servidor MCP, pacote JavaScript, documentação e specs ficam em um único repositório git, com raiz em `D:\dev\projects\brain`, uma versão e um CI.

```
crates/    workspace Rust (domínio, adaptadores, entradas, app)
web/       leitor e editor em JavaScript
docs/      guias e decisões
scripts/   verificações
openspec/  specs e changes
```

*Alternativa:* repositórios separados para o app e o MCP. Descartada porque os dois compartilham domínio, esquema do banco e versão.

- Lints do `money`: `max_width = 120`, `unwrap_used` e `expect_used` em `warn` (erro no CI por `-D warnings`), `dbg_macro`, `print_stdout` e `print_stderr` em `deny`. O `deny.toml` parte do mesmo arquivo, e cada licença nova é incluída após análise.
- Versões exatas no `Cargo.toml` e toolchain fixada em `rust-toolchain.toml`.
- Lefthook local e GitHub Actions em `windows-latest`.
- Cada cenário de spec tem ao menos um teste com o nome do cenário. Um script lista cenários sem teste.
- Licença `MIT OR Apache-2.0`. Nome do app, do repositório e do executável: `rodolfo-second-brain`. "Brain" continua sendo o nome do módulo de conhecimento.
- `AGENTS.md` com as regras do projeto e `CLAUDE.md` que só o importa.

## Risks / Trade-offs

- **[Atualização do WebView2 pode mudar o isolamento do livro]** → teste de scripts e rede no repositório, com controle positivo.
- **[Dioxus 0.7 ainda muda entre versões]** → versão exata e uso restrito a `driving-desktop`.
- **[Política ou comportamento do `claude -p` pode mudar]** → provedor trocável, verificação de saúde e trabalho pendente. Hoje fontes secundárias indicam que ele [consome os limites da assinatura](https://www.digitalapplied.com/blog/anthropic-claude-credit-overhaul-june-15-2026).
- **[Plano de francês prevê revisão sem computador]** → `aprendizados\roadmap\2027\WRITER_RULES.md` reserva terça e quarta para Anki, com celular permitido. Sem versão móvel, essas sessões precisam ser no computador ou só com Assimil e shadowing. Resolver com o usuário antes da fase 10.
- **[6 GB de VRAM para dois modelos]** → medir na fase 6, carregar sob demanda e voltar à CPU.
- **[Injeção de instruções por livros e notas]** → sem ferramentas nativas, MCP com escopo de um estudo e só rascunhos.
- **[Poucos dados para o modelo adaptativo]** → limites mínimos, intervalo de confiança e modelo geral como etapa intermediária.
- **[Change grande demais]** → fases em ordem, cada uma verificável, com revisão das seguintes.
- **[Treino do FSRS que não termina]** → visto uma vez, sem causa conhecida; o treino roda em um processo próprio, só com números, encerrado em 120 s, e uma nova tentativa espera um dia.
- **[Migração com `rodolfo-second-brain-mcp` aberto]** → só o app migra; o `rodolfo-second-brain-mcp` recusa versão diferente da sua.

## Migration Plan

1. Fases 1 a 9 não tocam em Obsidian, Anki ou skills existentes.
2. Na fase 10, copiar os dois modelos de nota e fazer backup de `SKILL.md` e `AGENTS.md` antes de editar.
3. Apontar a skill `aula` para o MCP e validar com uma aula real.
4. Usar o app por duas semanas e testar a restauração de um backup.
5. Mostrar ao usuário a lista exata do que será removido e desinstalar após confirmação.

**Volta atrás:** até o passo 4, basta restaurar os arquivos da skill. Depois do passo 5, Obsidian e Anki podem ser reinstalados, mas os dados locais do Anki só existem se o usuário optar por guardar uma cópia.

## Open Questions

- Modelo de embeddings definitivo, decidido pela avaliação da fase 6. A porta e o esquema já suportam a troca.
