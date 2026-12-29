# epub-reader Specification

## Purpose

Permite ler livros EPUB dentro de um estudo e registrar sublinhados e notas que continuam ancorados ao trecho original.

## Requirements

### Requirement: Adicionar livros a um estudo
O app SHALL permitir adicionar um ou mais arquivos EPUB a um estudo, guardando uma cópia própria do arquivo.

#### Scenario: Adicionar um livro
- **WHEN** o usuário adiciona um EPUB válido a "ML"
- **THEN** o livro aparece em "ML" com título, autor e capa, e continua disponível se o arquivo original for movido

#### Scenario: Arquivo inválido
- **WHEN** o usuário adiciona um arquivo corrompido ou que não é EPUB
- **THEN** o app recusa, explica o motivo e não altera a biblioteca

#### Scenario: Livro com DRM
- **WHEN** o EPUB é protegido por DRM
- **THEN** o app informa que não consegue abri-lo e não tenta remover a proteção

### Requirement: Mesmo livro em vários estudos
O app SHALL permitir usar o mesmo livro em mais de um estudo, com anotações e posição de leitura separadas.

#### Scenario: Anotações isoladas
- **WHEN** o usuário sublinha um trecho do livro em "ML" e abre o mesmo livro em "Estatística"
- **THEN** o sublinhado não aparece em "Estatística"

### Requirement: Remover livro de um estudo
O app SHALL permitir remover um livro de um estudo e MUST pedir confirmação quando houver marcações, informando quantas serão apagadas.

#### Scenario: Remover livro sem marcações
- **WHEN** o usuário remove de "ML" um livro sem marcações
- **THEN** o livro sai de "ML"

#### Scenario: Remover livro com marcações
- **WHEN** o usuário remove de "ML" um livro que tem marcações
- **THEN** o app informa quantas marcações e notas serão apagadas e só remove após a confirmação

#### Scenario: Livro usado em outro estudo
- **WHEN** o usuário remove de "ML" um livro que também está em "Estatística"
- **THEN** o livro, as marcações e a posição de leitura de "Estatística" não mudam

#### Scenario: Cards de livro removido
- **WHEN** o usuário remove um livro cujos trechos deram origem a cards
- **THEN** os cards mantêm histórico e agendamento, com a origem marcada como excluída

### Requirement: Leitura
O app SHALL oferecer sumário, avanço de página, tamanho de letra ajustável, busca no livro e retomada da última posição.

#### Scenario: Retomar a leitura
- **WHEN** o usuário fecha o livro no meio de um capítulo e o reabre
- **THEN** a leitura continua na mesma posição

### Requirement: Marcar trechos
O app SHALL permitir realçar com cores, sublinhar e marcar trechos ou páginas do livro.

#### Scenario: Sublinhado persistente
- **WHEN** o usuário sublinha uma frase, muda o tamanho da letra e reabre o app
- **THEN** o sublinhado aparece exatamente sobre a mesma frase

#### Scenario: Remover um sublinhado
- **WHEN** o usuário remove um sublinhado que tem nota
- **THEN** o app pede confirmação antes de remover os dois

### Requirement: Notas no trecho
O app SHALL permitir escrever uma nota ligada a um trecho marcado e voltar do texto da nota ao trecho.

#### Scenario: Voltar ao trecho
- **WHEN** o usuário abre a origem de uma nota feita no livro
- **THEN** o leitor abre no trecho marcado e o destaca

### Requirement: Âncora perdida
O app MUST preservar uma anotação cujo trecho não possa mais ser localizado.

#### Scenario: Trecho não localizado
- **WHEN** a posição salva não corresponde mais ao texto do livro
- **THEN** o app procura o trecho citado e, se não o achar, lista a anotação com o texto citado e o capítulo

### Requirement: Conteúdo do livro sem acesso ao sistema
O app MUST impedir que o conteúdo de um EPUB execute scripts, acesse a rede ou leia dados do app.

#### Scenario: Livro com script
- **WHEN** um EPUB contém scripts ou imagens remotas
- **THEN** o texto é exibido, os scripts não executam e nenhuma conexão de rede é feita

### Requirement: Rolagem contínua
O leitor SHALL rolar o texto na vertical acompanhando a roda do mouse, o touchpad e o teclado, e esse MUST ser o modo inicial.

#### Scenario: Gesto curto
- **WHEN** o usuário faz um movimento curto no touchpad, menor que um passo da roda
- **THEN** o texto se move na mesma direção, na proporção do gesto

#### Scenario: Gestos seguidos
- **WHEN** o usuário gira a roda várias vezes seguidas sem pausa
- **THEN** todos os movimentos contam e o texto para quando o gesto termina

#### Scenario: Ponteiro na margem do livro
- **WHEN** o usuário gira a roda com o ponteiro na margem ao lado do texto
- **THEN** o texto rola como se o ponteiro estivesse sobre ele

#### Scenario: Retomar no modo de rolagem
- **WHEN** o usuário rola até o meio de um capítulo, fecha o livro e o reabre
- **THEN** o livro abre no mesmo trecho

### Requirement: Passagem entre capítulos na rolagem
No modo de rolagem, o leitor SHALL passar ao capítulo vizinho quando o usuário chega à borda do capítulo e faz um novo gesto na mesma direção. Cada gesto MUST passar no máximo um capítulo.

#### Scenario: Fim do capítulo
- **WHEN** o usuário está no fim de um capítulo e faz um novo gesto para baixo
- **THEN** o capítulo seguinte abre no início

#### Scenario: Começo do capítulo
- **WHEN** o usuário está no começo de um capítulo e faz um novo gesto para cima
- **THEN** o capítulo anterior abre no fim

#### Scenario: Impulso ao chegar à borda
- **WHEN** um gesto longo alcança o fim do capítulo antes de terminar
- **THEN** o texto para no fim, e o resto desse gesto não abre o capítulo seguinte

#### Scenario: Fim do livro
- **WHEN** o usuário continua rolando no fim do último capítulo
- **THEN** a posição não muda e nenhum erro aparece

### Requirement: Modo de páginas
O leitor SHALL oferecer o modo de páginas como opção, em que cada gesto da roda ou do touchpad avança ou volta exatamente uma página, e SHALL manter o modo escolhido nas próximas leituras.

#### Scenario: Uma página por gesto
- **WHEN** o usuário faz um gesto no modo de páginas, curto ou com impulso
- **THEN** o livro muda exatamente uma página

#### Scenario: Mudança de direção
- **WHEN** o usuário avança uma página e logo faz um gesto na direção contrária
- **THEN** o livro volta uma página

#### Scenario: Trocar de modo durante a leitura
- **WHEN** o usuário troca entre rolagem e páginas no meio de um capítulo
- **THEN** o trecho que estava no alto da tela continua visível e as marcações continuam sobre o mesmo texto

### Requirement: Conforto do texto
O leitor SHALL permitir ajustar a largura do texto e o espaço entre linhas, além do tamanho da letra, e SHALL manter os ajustes nas próximas leituras.

#### Scenario: Ajustar durante a leitura
- **WHEN** o usuário muda a largura ou o espaço entre linhas no meio de um capítulo
- **THEN** o texto se reorganiza, o trecho que estava no alto da tela continua visível e as marcações continuam sobre o mesmo texto

#### Scenario: Ajustes mantidos
- **WHEN** o usuário ajusta o texto, fecha o app e abre outro livro
- **THEN** o livro abre com os mesmos ajustes

### Requirement: Modo foco
O leitor SHALL oferecer um modo que esconde o menu do app e as barras do leitor, mantendo visível o nome da aula em uso, quando houver.

#### Scenario: Entrar e sair do foco
- **WHEN** o usuário entra no modo foco e aperta Esc
- **THEN** o menu e as barras voltam, e o livro continua aberto no mesmo trecho
