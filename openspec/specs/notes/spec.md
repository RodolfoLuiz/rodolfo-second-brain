# notes Specification

## Purpose

Permite escrever e organizar notas em Markdown dentro de cada espaço, com ligações entre notas e exportação para que o usuário nunca fique preso ao app.

## Requirements

### Requirement: Escrever em Markdown
O app SHALL permitir criar e editar notas em Markdown, com títulos, listas, tabelas, código e fórmulas matemáticas.

#### Scenario: Nota com fórmula
- **WHEN** o usuário escreve uma fórmula entre cifrões e visualiza a nota
- **THEN** a fórmula aparece formatada e o texto original é preservado

### Requirement: Salvamento automático
O app SHALL salvar as alterações de uma nota em até 2 segundos após a última edição, sem depender do Sync.

#### Scenario: Reabrir o app
- **WHEN** o usuário edita uma nota, espera 2 segundos e reabre o app
- **THEN** a nota contém a última edição

#### Scenario: Falha ao salvar
- **WHEN** a gravação falha
- **THEN** o texto permanece na tela e o app avisa que ele não foi salvo

### Requirement: Imagens em notas
O app SHALL permitir colar ou anexar imagens a uma nota.

#### Scenario: Colar uma imagem
- **WHEN** o usuário cola uma imagem na nota
- **THEN** ela aparece na nota e continua disponível após reabrir o app

### Requirement: Ligações entre notas
O app SHALL reconhecer ligações no formato `[[título]]` e mostrar, em cada nota, quais notas apontam para ela.

#### Scenario: Seguir uma ligação
- **WHEN** a nota A contém `[[B]]` e B existe no mesmo espaço
- **THEN** o usuário abre B pela ligação e B lista A entre as notas que a citam

#### Scenario: Ligação para outro espaço
- **WHEN** a nota A cita uma nota que só existe em um espaço não ligado
- **THEN** a ligação aparece como não encontrada, sem revelar a nota do outro espaço

#### Scenario: Renomear nota citada
- **WHEN** o usuário renomeia uma nota citada por outras
- **THEN** as ligações existentes continuam levando a ela

### Requirement: Modelos de nota
O app SHALL permitir criar notas a partir de modelos e SHALL incluir os modelos "Minhas notas" e "Exercícios".

#### Scenario: Nota de aula a partir de modelo
- **WHEN** o usuário cria uma nota com o modelo "Minhas notas"
- **THEN** a nota já contém título, data e as seções do modelo

### Requirement: Tags e localização rápida
O app SHALL permitir marcar notas com tags e abrir uma nota do espaço atual digitando parte do título.

#### Scenario: Localizar por parte do título
- **WHEN** o usuário digita "regres" na localização rápida de "ML"
- **THEN** o app lista as notas de "ML" cujo título contém esse trecho

### Requirement: Lixeira
O app SHALL mover notas excluídas para uma lixeira da qual podem ser recuperadas por 30 dias.

#### Scenario: Recuperar uma nota
- **WHEN** o usuário restaura uma nota excluída há menos de 30 dias
- **THEN** ela volta ao espaço de origem com o mesmo conteúdo

### Requirement: Autoria das notas
O app MUST distinguir notas escritas pelo usuário de notas criadas por ferramentas externas, e ferramentas externas MUST NOT alterar notas do usuário.

#### Scenario: Nota criada por ferramenta
- **WHEN** uma ferramenta externa cria uma nota de aula
- **THEN** a nota aparece identificada como criada por ferramenta

### Requirement: Exportar para Markdown
O app SHALL exportar as notas de um espaço como arquivos Markdown com as imagens usadas. Em um estudo, a exportação SHALL incluir também as marcações e notas feitas nos livros, um arquivo por livro com marcações, sem o arquivo EPUB.

#### Scenario: Exportar um estudo
- **WHEN** o usuário exporta "ML" para uma pasta vazia
- **THEN** a pasta recebe um arquivo por nota e as imagens, sem conteúdo de outros espaços

#### Scenario: Exportar marcações dos livros
- **WHEN** o usuário exporta "ML", que tem um livro com realces, sublinhados, marcadores e notas no trecho
- **THEN** a pasta recebe um arquivo com título e autor do livro e, na ordem do livro, cada marcação com tipo, capítulo, trecho e nota, sem as marcações do mesmo livro em outros estudos

#### Scenario: Pasta com arquivos
- **WHEN** a exportação substituiria arquivos existentes
- **THEN** o app não os sobrescreve sem confirmação
