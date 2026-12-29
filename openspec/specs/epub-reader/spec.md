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
