# projects Specification

## Purpose

Permite registrar o que fazer, o que foi feito, a arquitetura e as pendências de um projeto, ligado aos repositórios em que ele vive.

## Requirements

### Requirement: Notas de projeto por tipo
O app SHALL organizar as notas de um projeto em A fazer, Feito, Arquitetura, Pendências e Geral.

#### Scenario: Concluir um item
- **WHEN** o usuário move uma nota de A fazer para Feito
- **THEN** ela aparece em Feito com a data da conclusão e mantém o conteúdo

### Requirement: Repositórios ligados
O app SHALL permitir ligar um projeto a um ou mais repositórios, por pasta local, endereço remoto ou ambos.

#### Scenario: Projeto com vários repositórios
- **WHEN** o usuário liga dois repositórios ao mesmo projeto
- **THEN** os dois aparecem no projeto e podem ser abertos a partir dele

#### Scenario: Pasta inexistente
- **WHEN** a pasta de um repositório ligado não existe mais
- **THEN** o app sinaliza a ligação como quebrada e mantém as notas

### Requirement: Repositório somente como referência
O app MUST NOT alterar os repositórios ligados nem copiar seu código para o brain.

#### Scenario: Ligar um repositório
- **WHEN** o usuário liga um repositório a um projeto
- **THEN** nenhum arquivo do repositório é criado, alterado ou indexado

### Requirement: Gravar no brain sob demanda
O app MUST levar as notas de um projeto para o brain somente quando o usuário pedir, para o projeto inteiro ou para notas escolhidas.

#### Scenario: Gravar uma nota
- **WHEN** o usuário pede para gravar só a nota de arquitetura
- **THEN** ela passa a aparecer nas buscas do projeto e as demais notas continuam fora

#### Scenario: Nota não gravada
- **WHEN** existem alterações ainda não gravadas
- **THEN** o app mostra quais notas estão diferentes do que está no brain

### Requirement: Projeto isolado
As notas de um projeto MUST NOT aparecer em buscas de estudos ou de outros projetos sem ligação explícita.

#### Scenario: Busca em estudo
- **WHEN** o projeto "brain" não está ligado a "ML" e o usuário busca em "ML"
- **THEN** nenhuma nota de "brain" aparece

### Requirement: Sem cards em projetos
O app MUST NOT gerar cards a partir de notas de projeto.

#### Scenario: Gravar projeto no brain
- **WHEN** o usuário grava um projeto no brain
- **THEN** nenhum rascunho de card é criado
