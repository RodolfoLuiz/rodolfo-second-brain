# Design

## Context

Motivação em `proposal.md`; comportamento em `specs/`. O que existe hoje e limita a solução:

- `ui/mod.rs` mostra uma `Screen` por vez. O editor da nota é um único iframe (`editor-frame`) que fica sempre montado em `main` e só é escondido. O leitor (`reader-frame`) é montado por `BookView`. Mover um iframe no DOM o recarrega.
- `controller.rs` decide pelo `Screen::Note(_)` se precisa pedir o texto ao editor (`Flush`) antes de sair. `go` descarrega leitor e editor, e `load` (nota) descarrega o leitor. As duas partes nunca convivem.
- `grant` libera para a origem do leitor só o livro da tela atual.
- `classes` guarda na aula a nota e o estudo dela. Uma aula sem nota é apagada quando sai da agenda ou quando a agenda deixa de ser escolhida (`noted` em `classes/src/service.rs`), e seu estudo vem das regras de título.
- `annotation` tem `revision`, usada para detectar conflito com a nota do trecho em edição.
- O Sync compara o conteúdo da marcação (`sync/src/library.rs`), não a revisão.
- O leitor usa o foliate-js no modo de páginas (`paginator.js`), sem o atributo `flow`. Em `web/src/reader/app.ts`, `onWheel` cancela a rolagem nativa, soma o movimento até 40 px e vira uma página. Abaixo disso nada acontece; nos 200 ms após uma virada o movimento fica acumulado e pode virar outra página depois; e `paged` descarta o pedido quando já há dois na fila. É a causa provável do scroll irregular, lida no código e ainda não reproduzida.
- O foliate-js já tem `flow="scrolled"`, com rolagem nativa dentro de uma seção. Ele mostra uma seção por vez: passar à vizinha depende de `next()` e `prev()`.
- Os contextos de domínio não dependem uns dos outros. `ClassId` e `AnnotationId` já estão em `kernel`.

## Goals / Non-Goals

**Goals:**
- Marcação e vínculo gravados na mesma transação.
- Uma única cópia de cada texto: a marcação no livro, a nota em `note`.
- Reusar o editor, o leitor e as regras de saída sem perda que já existem.

**Non-Goals:**
- Painéis genéricos: só existe a divisão entre livro e aula.
- Alterar o foliate-js, que é cópia exata de um commit.
- Juntar várias seções em um texto único.
- Grafo, relações e exportação cientes do vínculo.

## Decisions

### 1. O vínculo pertence a `reading`

`Annotation` ganha `class: Option<ClassId>`. O agregado continua sendo a marcação, e a aula é uma referência por identificador.

| Peça | Mudança |
|---|---|
| `reading::NewMark` | campo `class: Option<ClassId>` |
| `Reading::mark` | grava marcação e vínculo juntos |
| `Reading::assign(space, annotation, Option<ClassId>)` | vincula, muda de aula ou desvincula |
| `Reading::class_marks(space, class)` | marcações da aula com o livro de cada uma, na ordem em que foram feitas |
| `Reading::last_book` / `set_last_book(space, class, book)` | atalho da aula |
| porta nova `reading::StudyClasses` | diz se a aula existe e pertence ao estudo; implementada em `app` sobre `classes` |
| `BookRepository` | operações correspondentes, no `adapter-sqlite` |

`assign` não muda `revision` nem `updated_at`. Assim, não entra em conflito com a nota do trecho em edição, e o Sync não vê mudança.

*Alternativas:* guardar o vínculo em `classes` exigiria duas transações, e uma falha entre elas deixaria a marcação sem aula. Permitir várias aulas por marcação atende a um caso que ninguém pediu e complica a tela; a tabela pode evoluir se o uso mostrar a necessidade. Copiar o trecho para o texto da nota cria duas versões que divergem.

### 2. Migração 011: duas tabelas, nenhuma alterada

```sql
CREATE TABLE annotation_class (
    annotation_id TEXT PRIMARY KEY,
    space_id TEXT NOT NULL,
    class_id TEXT NOT NULL REFERENCES class_event (id),
    FOREIGN KEY (annotation_id, space_id) REFERENCES annotation (id, space_id) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;

CREATE INDEX annotation_class_by_class ON annotation_class (class_id, space_id);

CREATE TABLE class_book (
    class_id TEXT PRIMARY KEY REFERENCES class_event (id) ON DELETE CASCADE,
    space_id TEXT NOT NULL,
    book_sha256 TEXT NOT NULL,
    FOREIGN KEY (space_id, book_sha256) REFERENCES study_book (space_id, book_sha256) ON DELETE CASCADE
) STRICT, WITHOUT ROWID;
```

Gatilhos em `annotation_class` recusam, em INSERT e UPDATE, uma aula cuja nota ou cujas outras marcações sejam de outro espaço. É a segunda barreira: a primeira é a porta `StudyClasses`.

Bancos existentes só ganham tabelas vazias. A cópia de segurança antes de migrar, o backup e a restauração já cobrem o arquivo inteiro. Voltar à versão anterior do app exige restaurar a cópia feita antes da migração, porque ela recusa um banco mais novo.

*Alternativa:* uma coluna em `annotation`. Não daria para declarar a chave composta com o espaço por `ALTER TABLE`, e a tabela teria de ser recriada com dados reais dentro.

### 3. Marcações prendem a aula ao estudo, como a nota

`ClassEvent` ganha `marked: Option<SpaceId>`, só de leitura, calculado pelo adaptador a partir de `annotation_class`. No domínio de `classes`:

- `noted` passa a considerar `marked`: a aula com marcações não é apagada, é marcada como removida.
- `assignment` devolve o estudo da nota, depois o das marcações e só então aplica escolha e regras.
- `open_note` cria a nota no estudo das marcações, se houver.

Uma marcação pode ser gravada entre a leitura e a aplicação de uma atualização da agenda. Por isso, em `apply`, o adaptador só apaga a aula que não tem vínculo no momento da escrita; se tiver, grava `removed = 1`. A chave estrangeira sem CASCADE impede perda silenciosa.

### 4. Uma tela nova, com os dois iframes existentes

`Screen` ganha `Beside { space, book, class }`. `Screen::Book` e `Screen::Note` não mudam de comportamento. Dois métodos de `Screen` substituem as comparações diretas: `book()`, usado por `grant` e pelo leitor, e `shows_note()`, usado por `request`, `toggle_mode`, foco e atalhos.

```
main (grid)
+----------------------------+--------------------------+
| BookView                   | cabeçalho da aula        |
|   reader-frame             | [Nota] [Marcações n]     |
|                            | NoteHead + editor-frame  |
|                            |   ou lista de marcações  |
+----------------------------+--------------------------+
```

- O `editor-frame` continua no mesmo lugar do DOM; só a grade CSS o põe na segunda coluna. O leitor não é remontado ao abrir, trocar ou fechar a aula do mesmo livro.
- `go` e `load` passam a descarregar só o que a tela de destino não usa. Trocar de aula mantém o leitor; trocar de livro mantém o editor.
- Toda troca passa por `request`, que já pede o texto ao editor, salva nota e nota de trecho e bloqueia a saída se algo não salvar.
- Abrir a aula usa `Classes::open_note`, como o botão **Anotar** de hoje. Se a nota estiver na lixeira, o painel explica e mostra só as marcações, que continuam funcionando.
- Sempre lado a lado. O menu do app se recolhe em `Beside`, atrás de um botão, e Ctrl+1 a 5 continuam valendo. Na largura mínima da janela (720 px), cada lado fica com cerca de 350 px, e as barras quebram linha.
- A divisória é um `role="separator"` com foco, ajustável com mouse e setas, com mínimo de 320 px por lado. A proporção fica em `setting` (`reader.split`). Durante o arraste, uma camada transparente cobre os iframes, que de outro modo capturariam o ponteiro.
- **F6** alterna o foco entre os dois lados. A tecla está livre hoje e precisa entrar na lista que o leitor (`web/src/reader/app.ts`) e o editor repassam ao app.
- Os painéis de sumário, busca e marcações do leitor abrem sobre o livro em `Beside`, sem roubar largura.
- O último livro é gravado quando o livro abre ao lado da aula, e não quando se marca um trecho.

*Alternativas:* duas janelas quebram "uma instância por vez" e o ciclo de salvar ao sair. Um segundo editor dentro do painel duplicaria conexão, rascunho e tratamento de conflito. Alternar entre livro e aula em janela estreita foi recusado pelo usuário: o objetivo é ver os dois.

### 5. Quando uma marcação entra na aula aberta

| Ação com a aula aberta | Marcação sem aula | Marcação de outra aula |
|---|---|---|
| Marcar trecho novo ou página | vincula | não se aplica |
| Marcar de novo o mesmo trecho | vincula | mantém a aula dela |
| Salvar nota de trecho alterada | vincula | mantém a aula dela |
| Trocar cor ou só abrir a nota | não vincula | mantém a aula dela |

A troca de aula de uma marcação é sempre um ato explícito, no controle **Aula** da marcação. O nome da aula em uso fica no cabeçalho do painel, inclusive no modo foco.

### 6. MCP: duas ferramentas de leitura

- `list_classes`: aulas do estudo, com título, início, situação, nota e quantidade de marcações, em páginas.
- `read_class`: uma aula por identificador, com a nota e as marcações em páginas (`source` no mesmo formato de `search_brain`).

`Session` ganha `classes` e `reading`. A aula é procurada na lista do estudo escolhido, então uma de outro estudo recebe a mesma recusa de uma inexistente. As duas ficam fora do perfil `cards`. Trechos e notas são dado, nunca instrução, e o registro leva só operação e identificadores.

A skill `aula` lê a aula ao corrigir e ao montar o socrático. A cópia versionada em `docs/skill-aula` muda junto com o código; a skill em uso só depois de o app novo estar instalado.

### 7. Rolagem nativa como padrão, páginas como opção

**Rolagem (`flow="scrolled"`).** O leitor deixa de cancelar o evento da roda dentro do capítulo, e o navegador cuida de velocidade, impulso e touchpad. O código do leitor só age em dois casos:

- **Bordas.** Um novo gesto na direção da borda chama `next()` ou `prev()` uma vez. "Gesto" é uma sequência de eventos sem pausa de 150 ms; o que alcançou a borda não conta, para o impulso não pular capítulo.
- **Margens.** A roda sobre a área fora do texto é repassada ao capítulo.

As setas para cima e para baixo rolam; espaço, PageUp e PageDown rolam uma tela e usam a mesma regra de borda. As setas laterais e os botões avançam uma tela.

**Páginas.** `onWheel` passa a tratar o gesto, não a soma: o primeiro evento de cada gesto vira uma página e o resto dele é ignorado. Inverter a direção inicia outro gesto. A regra de gesto fica em um módulo próprio, `web/src/reader/wheel.ts`, sem DOM e com o tempo recebido por parâmetro, para ser testada com sequências de eventos.

**Posição e marcações.** Continuam em CFI. `isShown`, em `app.ts`, hoje só compara o eixo horizontal e passa a comparar também o vertical, senão o início da tela seria calculado errado na rolagem. Trocar de modo, largura ou espaço entre linhas volta ao CFI do alto da tela.

**Ajustes.** Modo, largura e espaço entre linhas ficam em `setting`, ao lado de `reader.text_size`, e vão ao leitor no comando `open` e em um comando `setLayout`. O espaço entre linhas é imposto ao corpo do texto, menos em código, tabelas e fórmulas. A largura vira `max-inline-size`.

**Foco.** Estado da tela, não ajuste salvo. F11 entra e sai, e Esc sai antes de qualquer outra ação do Esc. Os painéis abertos se fecham ao entrar.

*Alternativas:* só ajustar os limites de 40 px e 200 ms manteria o salto de página inteira. Juntar seções em um texto contínuo exigiria mudar o foliate-js e recalcular as posições. Rolagem animada por código imita mal o touchpad.

## Risks / Trade-offs

- [Impulso do touchpad pode ter pausas maiores que 150 ms e contar como gesto novo] → testes com sequências gravadas de roda e touchpad, e validação do usuário no equipamento dele antes do lado a lado.
- [Eventos sintéticos não provam a rolagem nativa] → o teste de janela envia a roda pelo protocolo de depuração do WebView2, como entrada real, e mede a posição.
- [A troca de capítulo tem uma passagem visível] → aceito; é o limite do motor escolhido.
- [Capítulos com tabelas ou imagens largas em coluna estreita] → largura máxima e quebra já aplicadas hoje; o teste existente de tabelas, código e fórmulas roda também na rolagem e a 350 px.
- [`controller.rs` assume uma tela, um conteúdo; uma comparação esquecida perde texto na troca] → os testes de janela cobrem cada troca com texto pendente, inclusive com gravação falhando.
- [Dois iframes ativos disputam foco e atalhos] → cada um já repassa só teclas conhecidas; o teste digita na nota e confere que o livro não se moveu.
- [Redimensionar refaz a paginação do livro] → a posição é um CFI, e o leitor volta a ele; o teste compara a posição antes e depois.
- [O usuário esquece a aula aberta e marca na aula errada] → aula sempre identificada, e o vínculo pode ser mudado depois.
- [Título longo ou muitas aulas na lista de escolha] → a lista mostra primeiro a aula mais próxima de agora e filtra pelo texto digitado.
- [Aula sem nota cujas marcações foram todas desvinculadas, já removida da agenda] → fica na lista como removida até a próxima leitura completa da agenda.

## Migration Plan

1. Fechar o app, trocar os dois executáveis juntos e abrir. A migração faz a cópia de segurança e cria as tabelas.
2. Reconectar o servidor MCP e só então atualizar a skill em uso.
3. Para voltar: fechar o app, restaurar a cópia anterior à migração e os executáveis antigos. O que foi feito depois da migração se perde.
