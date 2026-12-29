# Tasks

**Antes de cada tarefa**, leia `design.md` e a spec citada (`specs/<nome>/spec.md`).

**Ciclo:** escreva o teste que falha, implemente o mínimo, refatore. Cada cenário da spec citada vira ao menos um teste com nome equivalente. Nunca enfraqueça um teste para fazê-lo passar.

**Verificação padrão ("portão"):** `cargo fmt --check`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test` e `cargo deny check` passam. Vale para toda tarefa a partir da 1.4, além do critério próprio.

**Regras:** sem comentários explicativos no código, versões exatas nas dependências, dados sintéticos ou de domínio público nos testes. Caminhos são relativos a `D:\dev\projects\brain`.

**Não parar por dependência externa** (decisão do usuário). Se algo depender de login, credencial, conta, conteúdo ou confirmação do usuário:

1. Implemente e teste tudo o que for possível com servidor, provedor ou dados falsos.
2. Deixe a caixa `[ ]` e acrescente ao fim da tarefa `**[PENDENTE: o que falta]**`. Nunca marque como feita uma verificação que não foi executada.
3. Registre em `docs/pendencias.md` a tarefa, o que falta, o passo a passo para o usuário e como verificar depois.
4. Siga para a próxima tarefa que não dependa disso, inclusive em outra fase. Ao terminar, apresente a lista de pendências ao usuário.

Já se sabe que dependem do usuário: 4.6 e 8.3 (credenciais do Google), 6.10 (perguntas reais) e 10.1 a 10.6.

**Limites que continuam valendo sem o usuário:** não publicar nem fazer push, não desinstalar nem apagar nada fora do repositório e não alterar a skill `aula` em uso nem o `AGENTS.md` do `aprendizados`. Commits são locais, somente em nome do Rodolfo, sem coautoria nem menção a Claude.

## 1. Fundação

- [x] 1.1 Inicializar um único repositório git na raiz (monorepo, decisão 15 do design) com `.gitignore` (alvo, bancos, EPUBs, modelos, tokens, `web/node_modules`), `LICENSE-MIT`, `LICENSE-APACHE`, `README.md` com o nome `rodolfo-second-brain`, `AGENTS.md` e `CLAUDE.md` contendo só a importação. Verificar: `git status` não lista arquivos ignorados e `git check-ignore` confirma `x.db`, `x.epub` e `token.json`.
- [x] 1.2 Criar em `spike/` um protótipo descartável com Dioxus Desktop e foliate-js que abre um EPUB de domínio público, cria uma marcação, devolve a CFI ao Rust e a restaura ao reabrir. Verificar: executar os três passos, também após mudar o tamanho da letra, e registrar resultado e capturas em `docs/decisoes/0001-leitor.md`. **Se falhar, não parar:** registrar o motivo e as alternativas como pendência e seguir com tudo o que não depende da tela.
- [x] 1.3 Verificar no protótipo que um EPUB com script e imagem remota não executa o script nem acessa a rede; registrar a CSP e o sandbox usados no mesmo documento. Verificar: um servidor local de teste não recebe requisições. Depois, remover `spike/`.
- [x] 1.4 Criar o workspace com os crates `kernel`, `spaces`, `notes`, `adapter-sqlite`, `adapter-system`, `driving-desktop`, `app`, `testkit` e `arch-tests`, mais `rust-toolchain.toml`, `rustfmt.toml`, `deny.toml` e lints a partir de `D:\dev\projects\money\backend`. Verificar: o portão passa com os crates vazios.
- [x] 1.5 Implementar em `crates/arch-tests` as regras de dependência da decisão 1 do design com `cargo_metadata`. Verificar: testes com grafos fictícios provam que cada violação é detectada, e o workspace real passa.
- [x] 1.6 Criar `lefthook.yml` e `.github/workflows/ci.yml` (`windows-latest`) com jobs independentes para fmt, clippy, testes e deny. Verificar: `lefthook run pre-commit` passa e recusa um arquivo mal formatado; o YAML é validado localmente.
- [x] 1.7 Implementar `kernel`: identificadores UUIDv7, `SpaceId`, `SourceRef` e as portas `Clock` e `SecretStore`, com versões falsas em `testkit`. Verificar: testes de ida e volta de texto e rejeição de ids inválidos.
- [x] 1.8 Implementar o domínio `spaces`: criar, renomear, arquivar, reativar, ligar, desligar e `SearchScope` não transitivo (`knowledge-spaces`). Verificar: testes dos cenários e teste de propriedade de que o escopo só contém o espaço e suas ligações diretas.
- [x] 1.9 Implementar em `adapter-sqlite` a abertura do banco (WAL, chaves estrangeiras, espera por bloqueio), migrações, cópia antes de migrar e recusa de versão mais nova (`desktop-shell`, "Atualização segura dos dados"). Verificar: testes com falha simulada no meio da migração e com banco de versão futura.
- [x] 1.10 Criar a migração 001 e os repositórios de espaços. Verificar: suíte de contrato única passa no repositório falso e no SQLite.
- [x] 1.11 Implementar o domínio `notes`: Markdown, `[[ligações]]` por id estável, tags, modelos, autoria e lixeira de 30 dias (`notes`). Verificar: testes dos cenários, incluindo ligação para espaço não ligado e renomeação.
- [x] 1.12 Implementar os repositórios de notas e o armazenamento de imagens por SHA-256. Verificar: suíte de contrato, imagem repetida guardada uma vez e falha de gravação sem perda do texto anterior.
- [x] 1.13 Implementar a exportação para Markdown com imagens. Verificar: exportar para pasta vazia, recusar sobrescrita sem confirmação e não incluir outro espaço.
- [x] 1.14 Criar o pacote `web/` com CodeMirror 6, build por esbuild, Biome e bundle versionado, mais o job de CI que confere o bundle. Verificar: `npm run check` passa e o bundle gerado é idêntico ao versionado.
- [x] 1.15 Implementar a janela em `driving-desktop` e `app`: navegação, fundo branco, instância única, logs sem conteúdo e configurações (`desktop-shell`). Verificar: testes dos cenários aplicáveis, contraste calculado das cores e abertura dupla focando a janela existente.
- [x] 1.16 Implementar as telas de espaços e notas com salvamento automático, imagens, fórmulas, citações recebidas, localização rápida, lixeira e atalhos. Verificar: criar estudo e nota, fechar e reabrir o app com o texto mantido, usando só o teclado.
- [x] 1.17 Criar `scripts/check-scenarios` que lista cenários sem teste correspondente, com arquivo de exceções por fase futura, e incluí-lo no CI. Verificar: remover um teste faz o script falhar.

## 2. Leitor de EPUB

- [x] 2.1 Rever esta fase e a spec `epub-reader` com o que o protótipo ensinou. Verificar: diferenças registradas nos artefatos da change e `openspec validate our-app --strict` passa.
- [x] 2.2 Implementar o contexto `reading`: `Book` por SHA-256, `StudyBook`, posição, marcações, notas no trecho e âncora com citação e contexto. Verificar: testes dos cenários de isolamento entre estudos e de âncora perdida.
- [x] 2.3 Implementar `adapter-epub`: metadados, capa, detecção de DRM e recusa de arquivo inválido, com limites contra arquivos compactados maliciosos. Verificar: fixtures de EPUB válido, corrompido, com DRM e com caminho que tenta sair da pasta.
- [x] 2.4 Criar a migração 002 e os repositórios de leitura. Verificar: suíte de contrato e mesmo livro em dois estudos com um único arquivo guardado.
- [x] 2.5 Integrar o foliate-js ao app com protocolo local, CSP, sandbox, saneamento de atributos, regra de host e mensagens tipadas (`docs/decisoes/0001-leitor.md`). Verificar: testes de serialização das mensagens e teste de script e rede no repositório, com contagem de conexões TCP e controle positivo.
- [x] 2.6 Implementar a biblioteca e a tela de leitura: sumário, tamanho da letra, busca no livro e retomada. Verificar: reabrir na mesma posição e buscar um termo conhecido.
- [x] 2.7 Implementar realce, sublinhado, marcadores, notas no trecho e retorno à origem. Verificar: marcar, mudar o tamanho da letra, reiniciar e conferir o mesmo trecho; remover marcação com nota pede confirmação.
- [x] 2.8 Implementar a remoção de livro de um estudo, no domínio, no SQLite e na tela, com confirmação e contagem quando houver marcações (`epub-reader`, "Remover livro de um estudo"). Verificar: testes dos cenários, contagem conferida na mesma transação da remoção e cards do livro preservados.
- [x] 2.9 Incluir na exportação para Markdown as marcações e notas dos livros do estudo (`notes`, "Exportar para Markdown"). Verificar: teste do cenário, ordem do livro, texto com caracteres especiais do Markdown preservado, sobrescrita só com confirmação e marcações de outro estudo ausentes.

## 3. Cards e revisão

- [x] 3.1 Implementar o contexto `cards`: tipos básico, reversível e lacuna, suspensão, dia de estudo com virada às 4h, fila e limite de novos (`flashcards`). Verificar: testes dos cenários com relógio falso, incluindo virada do dia e mudança de fuso.
- [x] 3.2 Implementar `adapter-fsrs` atrás de `Scheduler`, com retenção de 90%, limite abaixo de 97% e passos menores que um dia. Verificar: retenção maior nunca aumenta o intervalo (teste de propriedade) e os quatro intervalos seguem a ordem das avaliações.
- [x] 3.3 Criar a migração 003 com `review_log` protegido contra alteração e exclusão. Verificar: UPDATE e DELETE diretos falham; todos os campos exigidos são gravados na mesma transação do reagendamento.
- [x] 3.4 Implementar desfazer como registro compensatório. Verificar: o estado do card volta ao anterior e o histórico guarda os dois registros.
- [x] 3.5 Implementar o recálculo do estado do card a partir do histórico. Verificar: recalcular uma sequência gerada dá o mesmo estado que a aplicação passo a passo.
- [x] 3.6 Implementar as telas de cards, sessão de revisão e estatísticas por estudo. Verificar: sessão completa só pelo teclado, tempo de resposta registrado e retenção observada conferida com dados sintéticos.

## 4. Backup e restauração

- [x] 4.1 Implementar o contexto `backup`: manifesto com hashes, retenção de 10 e regra de limpeza de livros e imagens (`backup-restore`). Verificar: testes de propriedade de que nenhum arquivo citado por backup mantido é removido.
- [x] 4.2 Implementar o retrato do banco pela API de backup do SQLite e o destino em pasta local. Verificar: backup durante escritas concorrentes passa em `PRAGMA integrity_check` e não contém credenciais nem modelos.
- [x] 4.3 Implementar a restauração com validação, troca de diretórios e cópia dos dados atuais. Verificar: ida e volta com todos os tipos de conteúdo existentes, backup corrompido recusado e interrupção no meio da troca recuperável.
- [x] 4.4 Implementar em `adapter-google` o OAuth com PKCE e retorno local, tokens no cofre do Windows e desconexão. Verificar: testes contra servidor falso para sucesso, negação, expiração e revogação; nenhum token em banco ou log.
- [x] 4.5 Implementar o envio ao Drive com `drive.file`, retomada, verificação e tratamento de cota. Verificar: servidor falso com queda, arquivo incompleto e Drive cheio.
- [ ] 4.6 Implementar a tela de backup, a execução diária e `docs/google.md` com o passo a passo do cliente OAuth. Verificar: com a conta do usuário e a autorização dele, enviar um backup, restaurá-lo em um perfil limpo e comparar o conteúdo. **[PENDENTE: implementada e testada com servidor falso; falta enviar e restaurar um backup com a conta Google do usuário, veja `docs/pendencias.md`]** **Movida para `real-use-validation`, tarefa 1.2.**

## 5. LLM, MCP de cards e Sync

- [x] 5.1 Implementar em `cards` as validações, orientações, limite por trecho, normalização de duplicatas, semelhança por trigramas e ciclo de vida do rascunho (`card-authoring`). Verificar: tabela de casos por regra e isolamento entre estudos.
- [x] 5.2 Implementar em `sync` as portas `CardGenerator` e `ConceptExtractor`, a configuração por tarefa e o provedor falso, com uma suíte de contrato para qualquer provedor (`llm-providers`). Verificar: a suíte cobre sucesso, cota, tempo esgotado e resposta inválida.
- [x] 5.3 Criar a migração 005, os repositórios de Sync e rascunhos e a fila de tarefas com cancelamento e retomada. Verificar: encerrar o processo no meio deixa a tarefa pendente e sem dados parciais.
- [x] 5.4 Implementar `driving-mcp` e o binário `rodolfo-second-brain-mcp` com `--space`, `--profile cards`, recusa sem escopo e ferramentas `list_spaces`, `list_notes`, `read_note`, `create_note`, `update_tool_note`, `get_card_rules`, `find_similar_cards` e `propose_cards` (`mcp-access`). Verificar: testes por stdio com cliente MCP real, espaço não autorizado, nota do usuário protegida e escrita simultânea com o app.
- [x] 5.5 Implementar o provedor Claude Code em `adapter-llm` conforme a decisão 9. Verificar: um executável falso confirma argumentos, entrada por stdin, diretório neutro, ausência de `--bare` e de chaves de API no ambiente, e encerramento de processos filhos.
- [x] 5.6 Validar o provedor com o Claude Code real em um teste manual marcado como ignorado no CI. Verificar: gerar cards de uma nota sintética, confirmar o uso da assinatura e que só as ferramentas de cards estavam disponíveis; registrar versão e resultado em `docs/decisoes/0002-claude-code.md`.
- [x] 5.7 Implementar a verificação do provedor e a confirmação do primeiro envio. Verificar: Claude Code ausente, sem login e com versão incompatível mostram orientação e não afetam as demais funções.
- [x] 5.8 Implementar a divisão em trechos, os hashes, a prévia e a execução do Sync (`study-sync`). Verificar: Sync repetido não chama o provedor, um parágrafo alterado reprocessa um trecho e cards existentes não mudam.
- [x] 5.9 Implementar as telas de Sync, revisão de rascunhos e configuração de LLM, com decisões usadas como exemplos. Verificar: aprovar, editar e descartar; descartado não volta sem mudança; exemplos não cruzam estudos.
- [x] 5.10 Testar injeção de instruções com notas e EPUBs que pedem leitura de arquivos, aprovação de cards e acesso a outro estudo. Verificar: o provedor falso malicioso não obtém nada além de rascunhos do estudo da tarefa.

## 6. Brain e busca híbrida

- [x] 6.1 Rever esta fase com o estado atual de `sqlite-vec` e `fastembed`. Verificar: versões fixadas e diferenças registradas no `design.md`.
- [x] 6.2 Implementar o contexto `brain`: trechos, nós, relações com autoria, fusão RRF e portas que só aceitam `SearchScope`. Verificar: testes de fusão, e um teste de compilação que falha ao criar `SearchScope` fora de `spaces`.
- [x] 6.3 Criar a migração 006, com sqlite-vec registrado no único ponto com `unsafe`, uma tabela FTS5 por espaço e `space_id` como partition key. Verificar: alterar um espaço não muda ordem nem pontuação da busca em outro (teste de propriedade).
- [x] 6.4 Implementar a busca por texto com acentos e escape da pergunta. Verificar: termos em português, inglês e francês, siglas e perguntas com aspas e operadores do FTS.
- [x] 6.5 Implementar `adapter-embeddings`: download confirmado, verificação de integridade, CPU e DirectML, carga sob demanda. Verificar: funcionamento sem GPU, arquivo corrompido descartado e tempos e memória medidos na máquina alvo em `docs/decisoes/0003-embeddings.md`.
- [x] 6.6 Implementar a indexação no Sync, a remoção de conteúdo excluído, a carga inicial do que já foi sincronizado e a reindexação na troca de modelo. Verificar: interrupção mantém o modelo anterior em uso e a retomada conclui.
- [x] 6.7 Implementar a busca híbrida e sua tela, com origem, espaços ligados e modo só texto. Verificar: cenários de `brain-search` e de `knowledge-spaces`, incluindo o espaço pequeno ao lado de um grande.
- [x] 6.8 Implementar o grafo: relações de notas, livros, tags e origem, e tela de relações, sem extração de conceitos (retirada desta versão pelo usuário em 27/12/2026). Verificar: tags homônimas em espaços distintos continuam separadas.
- [x] 6.9 Implementar o conjunto de avaliação com recall@10, MRR, nDCG@10, p95 e bootstrap por pergunta. Verificar: métricas conferidas com casos calculados à mão e perguntas guardadas só nos dados locais.
- [ ] 6.10 Reunir com o usuário ao menos 60 perguntas reais e comparar modelos, RRF e combinação convexa, grafo e reranker. Verificar: resultados agregados, sem conteúdo pessoal, em `docs/decisoes/0004-busca.md`, e só recursos com ganho ligados. **Movida para `real-use-validation`, tarefa 1.3.**
- [x] 6.11 Adicionar `search_brain` ao `rodolfo-second-brain-mcp` e semelhança por embeddings aos cards. Verificar: mesma ordem do app e funcionamento em modo só texto sem o modelo.

## 7. Projetos e repositórios

- [x] 7.1 Implementar o contexto `projects`: tipos de nota, conclusão com data, ligações com repositórios e estado em relação ao brain (`projects`). Verificar: testes dos cenários de domínio.
- [x] 7.2 Criar a migração 008 e a localização de repositórios por pasta, com subpastas e worktrees, sem escrever neles. Verificar: repositórios temporários ficam idênticos antes e depois.
- [x] 7.3 Implementar as telas de projeto e a gravação no brain do projeto inteiro ou de notas escolhidas. Verificar: nota não escolhida fica fora da busca e nenhum rascunho de card é criado.
- [x] 7.4 Implementar o escopo por repositório no `rodolfo-second-brain-mcp` e documentar a configuração em `docs/mcp.md`. Verificar: iniciar em uma subpasta encontra o projeto; repositório em dois projetos exige indicar um.

## 8. Google Calendar

- [x] 8.1 Implementar o contexto `classes`: regras por título, ocorrências recorrentes, conflito entre estudos e preservação de notas (`calendar-classes`). Verificar: testes dos cenários com relógio falso.
- [x] 8.2 Implementar a migração 009 e o `CalendarSource` com `calendar.readonly`, atualização incremental e dados locais. Verificar: servidor falso com remarcação, exclusão, recorrência, expiração e queda de rede; nenhuma chamada de escrita existe no adaptador.
- [ ] 8.3 Implementar as telas de conexão, regras e aulas. Verificar: criar nota da aula, reabrir a mesma nota e, com autorização do usuário, conferir com a agenda real. **[PENDENTE: telas prontas e testadas com servidor falso; falta conferir com a agenda real do usuário, ver `docs/pendencias.md`]** **Movida para `real-use-validation`, tarefa 1.1.**

## 9. Frequência adaptativa

- [x] 9.1 Implementar em `cards` os três níveis de modelo, o prazo de 30 dias, os mínimos e o histórico de versões (`adaptive-scheduling`). Verificar: testes dos cenários com relógio falso.
- [x] 9.2 Implementar o treino e a comparação da decisão 12 em `adapter-fsrs`, com corte temporal e bootstrap por card. Verificar: nenhuma revisão posterior ao corte entra no treino, inclusive de outros estudos.
- [x] 9.3 Validar com simulações de usuários de memória conhecida. Verificar: com memória diferente do padrão e dados suficientes, o candidato é ativado; com memória igual ao padrão, a ativação indevida ocorre em no máximo 5% das simulações.
- [x] 9.4 Implementar a migração 010, a ativação sem mudar datas, a reversão e a execução em segundo plano. Verificar: fila de hoje idêntica antes e depois da ativação e reversão sem perda de histórico.
- [x] 9.5 Implementar a tela do modelo e as sugestões de retenção com carga estimada. Verificar: três valores exibidos e nenhum aplicado sem confirmação.

## 10. Substituição do Obsidian e do Anki

- [x] 10.1 Resolver com o usuário a revisão de francês sem computador prevista em `D:\dev\projects\aprendizados\roadmap\2027\WRITER_RULES.md`. Verificar: decisão registrada em `docs/decisoes/0005-frances.md`.
- [x] 10.2 Preparar em `docs/skill-aula/SKILL.md` uma versão de `C:\Users\rodol\.agents\skills\aula\SKILL.md` e, só com o ok do usuário, substituir a original após guardar cópia. Atualizar as fases 0, 4 e 5, a descrição e a lista de arquivos para usar o `rodolfo-second-brain-mcp`, mantendo a regra de nunca editar notas do usuário. Verificar: nenhuma menção a Obsidian, Anki ou `TARGET DECK` permanece.
- [ ] 10.3 Atualizar `D:\dev\projects\aprendizados\AGENTS.md` e listar para o usuário os textos do roadmap e do Calendar que citam Obsidian ou Anki, sem alterar a agenda. Verificar: lista entregue e mudanças do `AGENTS.md` revisadas pelo usuário. **Movida para `real-use-validation`, tarefa 1.4.**
- [ ] 10.4 Executar uma aula real do início ao fim com a skill atualizada. Verificar: nota no estudo certo, rascunhos aprovados e cards na fila. **Movida para `real-use-validation`, tarefa 1.5.**
- [ ] 10.5 Rodar todos os testes, o script de cenários sem exceções e uma restauração de backup após duas semanas de uso. Verificar: tudo passa e o usuário confirma que o app atende ao uso diário. **Movida para `real-use-validation`, tarefa 1.6.**
- [x] 10.6 Listar programas e pastas a remover, com o conteúdo de cada uma, perguntar se o usuário quer guardar uma cópia dos dados do Anki e, só após confirmação explícita, desinstalar Obsidian e Anki. Verificar: os dois não constam mais nos programas instalados e nada fora da lista confirmada foi removido.
- [ ] 10.7 Limpar o que os agentes geraram durante a implementação, depois de todas as outras tarefas (pedido do usuário). Dentro do repositório: worktrees de `.agent-tmp`, branches temporárias já juntadas à `main`, `target/agente-*`, `target/experimentar` e o modelo de medição. Fora dele: pastas temporárias dos testes, capturas e sobras de execuções de teste, e o cache de build `ort.pyke.io`. Corrigir antes a causa: os testes não podem deixar pastas temporárias para trás. Listar tudo com tamanho e conteúdo, separar o que não foi criado pelos agentes e só apagar com o ok do usuário; preservar os dados reais do app, os backups, o modelo em uso e trabalho não comitado. Verificar: a suíte completa não aumenta o número de pastas temporárias, o app compila e abre a partir de um clone limpo, e a lista final mostra o que foi apagado e o espaço liberado. **Movida para `real-use-validation`, tarefa 1.7.**

## Workflow follow-up

- Publicar o repositório `rodolfo-second-brain` no GitHub, com `gh auth login` feito pelo usuário e revisão do histórico em busca de dados pessoais.
- Arquivar a change após todas as fases.
