# study-sync Specification

## Purpose

Define o Sync, a ação com que o usuário leva o que estudou para o brain e pede a criação dos cards correspondentes.

## Requirements

### Requirement: Sync acionado pelo usuário
O app MUST executar o Sync de um estudo somente quando o usuário pedir.

#### Scenario: Editar sem sincronizar
- **WHEN** o usuário edita notas de "ML" e não aciona o Sync
- **THEN** as notas ficam salvas, o brain não muda e nenhum card é gerado

### Requirement: Prévia do Sync
Antes de executar, o app SHALL mostrar quantas notas, marcações e notas de livro novas ou alteradas serão processadas e permitir excluir itens.

#### Scenario: Excluir um item
- **WHEN** o usuário desmarca uma nota na prévia
- **THEN** ela não vai para o brain nem gera cards, e continua listada como pendente no próximo Sync

### Requirement: Processar só o que mudou
O Sync SHALL processar somente trechos novos ou alterados desde o último Sync concluído.

#### Scenario: Sync repetido
- **WHEN** o usuário aciona o Sync duas vezes sem mudar nada
- **THEN** a segunda execução não chama o LLM, não cria rascunhos e não altera o brain

#### Scenario: Alterar um parágrafo
- **WHEN** o usuário altera um parágrafo de uma nota longa
- **THEN** só o trecho que contém esse parágrafo é reprocessado

### Requirement: Progresso de revisão preservado
O Sync MUST NOT apagar, duplicar ou reagendar cards existentes.

#### Scenario: Nota alterada com cards em revisão
- **WHEN** uma nota que já gerou cards é alterada e sincronizada
- **THEN** os cards anteriores mantêm histórico e agendamento, e as novidades entram como rascunhos

### Requirement: Brain independente do LLM
O Sync SHALL gravar as anotações no brain mesmo que a geração de cards falhe ou esteja desativada.

#### Scenario: Provedor indisponível
- **WHEN** o provedor de LLM está indisponível durante o Sync
- **THEN** as anotações ficam pesquisáveis e a geração de cards fica pendente

### Requirement: Remoção refletida no brain
O Sync MUST retirar do brain o conteúdo de notas e marcações excluídas.

#### Scenario: Nota excluída
- **WHEN** o usuário exclui uma nota sincronizada e aciona o Sync
- **THEN** a nota deixa de aparecer nas buscas e seus cards permanecem, com a origem marcada como excluída

### Requirement: Resultado do Sync
Ao terminar, o app SHALL mostrar o que foi gravado, quantos rascunhos aguardam aprovação e o que ficou pendente.

#### Scenario: Sync parcial
- **WHEN** parte dos trechos falha
- **THEN** o resumo separa concluídos de pendentes e oferece retomar só os pendentes

### Requirement: Sync restrito ao estudo
O Sync MUST ler e gravar somente no estudo em que foi acionado, mesmo que ele esteja ligado a outros espaços.

#### Scenario: Estudo ligado
- **WHEN** o usuário aciona o Sync de "ML", ligado a "Estatística"
- **THEN** nada de "Estatística" é lido, enviado ao LLM ou alterado
