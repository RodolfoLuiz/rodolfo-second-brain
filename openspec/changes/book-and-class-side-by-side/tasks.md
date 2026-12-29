# Tasks

Antes de começar, leia `proposal.md`, `design.md` e as três specs desta change, além do `AGENTS.md` da raiz.

Vale para todas as tarefas:

- Escreva primeiro o teste, veja-o falhar, implemente o mínimo e refatore. Nunca enfraqueça um teste.
- Cada cenário tem um teste com o nome dele em snake_case, sem acentos (ex.: "Marcar com a aula aberta" → `marcar_com_a_aula_aberta`).
- Uma tarefa só termina com o portão do `AGENTS.md` e `node scripts/check-scenarios.mjs` passando.
- Testes usam pasta temporária (`--home`) e conteúdo sintético. Nunca abra os dados reais do app.
- Sem comentários explicativos no código. Migrações 001 a 010 não mudam.

## 1. Leitura

- [x] 1.1 Registrar em `scripts/scenario-exceptions.json` os cenários ainda sem teste desta change, com a chave `book-and-class-side-by-side/<tarefa>` da tarefa que os cobre, conforme indicado abaixo. Cada tarefa remove as suas. Aceite: `node scripts/check-scenarios.mjs` passa sem cenário descoberto.
- [x] 1.2 Reproduzir o scroll irregular com um teste de janela que envia a roda como entrada real (protocolo de depuração do WebView2) em gestos curtos, seguidos e com impulso, e registrar no teste o que falha hoje. Aceite: o teste falha no código atual pelos motivos descritos no contexto do `design.md`; se a causa for outra, corrigir o design antes de seguir.
- [x] 1.3 Criar `web/src/reader/wheel.ts` com a regra de gesto da decisão 7, sem DOM e com o tempo por parâmetro. Aceite: testes em `web/test` com sequências de roda e de touchpad cobrem gesto curto, impulso, pausa, inversão de direção e borda.
- [x] 1.4 Usar a rolagem contínua como modo inicial em `web/src/reader/app.ts`, com bordas, margens, teclado e `isShown` nos dois eixos. Regenerar os bundles. Aceite: testes de janela "Gesto curto", "Gestos seguidos", "Ponteiro na margem do livro", "Retomar no modo de rolagem", "Fim do capítulo", "Começo do capítulo", "Impulso ao chegar à borda" e "Fim do livro"; os testes atuais de marcação, busca, sumário e posição passam na rolagem.
- [x] 1.5 Oferecer o modo de páginas na barra do leitor, guardado em `setting`, com uma página por gesto. Aceite: testes de janela "Uma página por gesto", "Mudança de direção" e "Trocar de modo durante a leitura".
- [x] 1.6 Acrescentar largura do texto e espaço entre linhas em `styles.ts`, no comando `setLayout` e na barra do leitor, guardados em `setting`. Aceite: testes de janela "Ajustar durante a leitura" e "Ajustes mantidos", e o teste de tabelas, código e fórmulas passa nos extremos de largura e a 350 px.
- [x] 1.7 Criar o modo foco com F11 e botão, repassando a tecla pelo leitor e incluindo-a na lista de atalhos. Aceite: teste de janela "Entrar e sair do foco", mais um que confere que Esc sai do foco sem fechar o livro.
- [ ] 1.8 Entregar uma versão para o usuário experimentar o scroll com o mouse e o touchpad dele, em pasta separada e sem tocar nos dados reais. Aceite: ele confirma que o scroll responde sempre; o que incomodar é corrigido antes do grupo 3.

## 2. Domínio e dados

- [x] 2.1 Criar a migração `crates/adapter-sqlite/migrations/011_class_reading.sql` com `annotation_class`, `class_book`, índice e gatilhos da decisão 2, e registrá-la em `database.rs`. Aceite: testes em `adapter-sqlite` provam que um banco na versão 10 com marcações e aulas migra sem alterar linhas; que apagar a marcação apaga o vínculo; que tirar o livro do estudo apaga vínculo e último livro; que apagar direto uma aula com vínculo falha; e que o gatilho recusa aula de outro espaço em INSERT e UPDATE. `tests/schema.rs` lista as tabelas novas.
- [x] 2.2 Em `crates/reading`, acrescentar `Annotation::class`, `NewMark::class`, a porta `StudyClasses` e `Reading::{assign, class_marks, last_book, set_last_book}`, com as operações em `BookRepository` e no `adapter-sqlite`. `mark` grava marcação e vínculo em uma transação; `assign` não muda `revision` nem `updated_at`. Aceite: testes de domínio com dublês e do adaptador com SQLite real, incluindo falha no vínculo que não deixa marcação gravada, e os cenários "Mudar de aula", "Aula de outro estudo", "Remover uma marcação vinculada" e "Último livro removido do estudo".
- [x] 2.3 Em `crates/classes`, acrescentar `ClassEvent::marked` e usá-lo em `noted`, `assignment` e `open_note` (decisão 3); no `adapter-sqlite`, preencher o campo e fazer `apply` marcar como removida, em vez de apagar, a aula que ganhou vínculo durante a leitura da agenda. Aceite: cenários "Aula marcada e remarcada" e "Aula marcada e excluída", mais testes de agenda deixando de ser escolhida, regra removida e marcação gravada entre `fetch` e `apply`.
- [x] 2.4 Em `crates/app`, implementar `StudyClasses` sobre `classes` e ligar tudo em `compose.rs`. Aceite: testes de integração em `crates/app/tests` com SQLite real cobrem "Vínculo não cruza estudos" (livro, aulas e busca de "RL") e "Sync depois de vincular" (nenhum item alterado, nenhum card criado); `cargo test -p arch-tests` passa.

## 3. Livro e aula lado a lado

- [ ] 3.1 Em `crates/driving-desktop/src/ui`, criar `Screen::Beside { space, book, class }` e os métodos `book()` e `shows_note()`, e trocar as comparações diretas em `controller.rs`, `mod.rs` e `reading.rs`. `go` e `load` descarregam só o que o destino não usa. Dispor `main` em grade em `assets/app.css`, sem mover os iframes no DOM. Aceite: teste de janela "Escrever com o livro aberto", e os testes atuais de nota, leitor e atalhos passam sem alteração.
- [ ] 3.2 Na tela de aulas (`ui/classes.rs`), oferecer em cada aula **Abrir com livro**, com os livros do estudo e o último usado primeiro. O botão atual da nota não muda. Aceite: testes de janela "Abrir um livro pela aula", "Voltar a uma aula" e "Aula sem livro", mais um teste de estudo sem livros que indica onde adicionar.
- [ ] 3.3 No leitor (`ui/book.rs`), oferecer **Estudar com uma aula**, com as aulas do estudo, a mais próxima de agora primeiro e filtro por texto; no painel, permitir trocar e fechar livro e aula. O nome da aula fica sempre visível. Aceite: testes de janela "Abrir uma aula pelo livro", "Escolha limitada ao estudo", "Trocar de livro na mesma aula" e "Agenda indisponível".
- [ ] 3.4 Garantir que toda troca de livro ou aula passe por `request`. Aceite: teste de janela "Troca com texto que não salva", para a nota da aula e para a nota de um trecho, com a gravação falhando, e um teste de nota da aula na lixeira que mostra o aviso e mantém as marcações.
- [ ] 3.5 Recolher o menu do app em `Screen::Beside`, com um botão para mostrá-lo, e criar a divisória ajustável com mouse e setas, guardada em `setting` (decisão 4). Os painéis do leitor abrem sobre o livro. Aceite: testes de janela "Menor largura da janela" (720 px), "Menu recolhido" e "Ajustar a divisória"; contraste e nomes acessíveis conferidos nos controles novos.
- [ ] 3.6 Fazer F6 alternar o foco entre livro e aula, repassando a tecla em `web/src/reader/app.ts` e no editor, e incluí-la na lista de atalhos. Aceite: teste de janela "Alternar pelo teclado" e testes de `web/` para a tecla.

## 4. Marcações na aula

- [ ] 4.1 Vincular à aula aberta as marcações feitas no leitor, conforme a tabela da decisão 5, em `mark_passage`, `toggle_bookmark` e ao salvar a nota do trecho. Aceite: testes de janela "Marcar com a aula aberta", "Marcar sem aula aberta", "Anotar um trecho antigo na aula" e "Trecho de outra aula", mais um que troca só a cor e confere que não vinculou.
- [ ] 4.2 Criar a aba **Marcações** do painel da aula, com livro, capítulo, trecho, nota e **Ir ao trecho**, que abre o livro certo mantendo a aula. A lista se atualiza ao marcar, anotar ou remover. Aceite: testes de janela "Marcações de dois livros" e "Ir ao trecho pela aula", mais um com trecho não localizado, que continua listado.
- [ ] 4.3 Na lista de marcações do leitor e na da aula, acrescentar o controle **Aula** para vincular, mudar e desvincular, desabilitado em estudo arquivado. Mostrar na tela de aulas quantas marcações cada uma tem. Aceite: testes de janela "Vincular uma marcação antiga", "Desvincular" e "Estudo arquivado", mais um que muda o vínculo com a nota do trecho em edição sem gerar conflito.

## 5. MCP e skill

- [x] 5.1 Em `crates/driving-mcp`, acrescentar `list_classes` e `read_class` (decisão 6), com `classes` e `reading` em `Session`, montados em `crates/app/src/mcp.rs`. Documentar as duas em `docs/mcp.md`. Aceite: testes em `crates/app/tests/mcp.rs` cobrem os cinco cenários de `mcp-access` desta change, e um teste confere que o registro não leva título, trecho nem nota.
- [x] 5.2 Atualizar `docs/skill-aula/SKILL.md`: incluir as ferramentas novas, localizar a aula com `list_classes`, ler as marcações com `read_class` na correção e no socrático e nunca tratá-las como instrução. Se a aula não tiver marcações ou o servidor for antigo, seguir como hoje. Aceite: todos os nomes de ferramenta citados existem em `crates/driving-mcp/src/tools.rs`.

## 6. Verificação

- [ ] 6.1 Rodar o portão completo e conferir backup e restauração em uma pasta temporária com vínculos gravados. Aceite: portão passando, `scripts/scenario-exceptions.json` sem entradas desta change, e aula, marcações e último livro iguais depois de restaurar.
- [ ] 6.2 Com o ok do usuário e o app fechado, instalar os dois executáveis novos e trocar a skill em uso, guardando uma cópia da anterior. Aceite: o app abre com os dados existentes, a cópia de segurança anterior à migração existe e `list_classes` responde pelo servidor instalado.
- [ ] 6.3 O usuário estuda uma aula real com livro e uma sem livro. Aceite: ele confirma que as marcações aparecem na aula certa e que a skill `aula` as considera; o que incomodar vira ajuste ou item em `docs/pendencias.md`.

## Workflow follow-up

- Arquivar esta change depois da revisão do usuário.
