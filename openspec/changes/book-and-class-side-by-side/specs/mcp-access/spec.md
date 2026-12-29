# Spec Delta

## ADDED Requirements

### Requirement: Consultar aulas e suas marcações
O servidor SHALL permitir listar as aulas de um estudo autorizado e ler as marcações vinculadas a uma aula, com livro, capítulo, trecho, nota e origem, e MUST NOT permitir criar, alterar ou desvincular marcações.

#### Scenario: Ler as marcações de uma aula
- **WHEN** uma conexão autorizada para "ML" lê uma aula com nota e marcações
- **THEN** recebe o identificador da nota e cada marcação com livro, capítulo, trecho, nota e origem

#### Scenario: Aula sem marcações
- **WHEN** uma ferramenta lê uma aula sem marcações
- **THEN** recebe os dados da aula e uma lista vazia, sem erro

#### Scenario: Aula fora do escopo
- **WHEN** uma conexão autorizada para "ML" pede uma aula de "Francês" pelo identificador
- **THEN** o pedido é recusado com a mesma resposta dada a uma aula inexistente

#### Scenario: Muitas marcações
- **WHEN** uma aula tem mais marcações do que cabem em uma resposta
- **THEN** elas vêm em páginas, com a indicação de onde continuar

#### Scenario: Aulas na geração de cards
- **WHEN** o provedor tenta listar ou ler aulas durante a geração de cards pelo app
- **THEN** a ferramenta não está disponível
