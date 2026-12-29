# mcp-access Specification

## Purpose

Permite que ferramentas como o Claude Code consultem o brain, criem notas e proponham cards por MCP, com escopo restrito aos espaços autorizados.

## Requirements

### Requirement: Escopo definido na conexão
O servidor MCP MUST limitar toda operação aos espaços autorizados na configuração da conexão, e uma ferramenta MUST NOT ampliar esse escopo.

#### Scenario: Espaço não autorizado
- **WHEN** uma conexão autorizada para "ML" pede dados de "Francês"
- **THEN** o pedido é recusado sem revelar se "Francês" existe

#### Scenario: Conexão sem escopo
- **WHEN** o servidor é iniciado sem espaço autorizado e fora de um repositório ligado
- **THEN** ele recusa as operações e explica como configurar

### Requirement: Um espaço por operação
Quando a conexão autoriza mais de um espaço, cada operação MUST indicar um deles.

#### Scenario: Espaço não indicado
- **WHEN** uma conexão autorizada para "ML" e "RL" cria uma nota sem indicar o espaço
- **THEN** a operação é recusada e a resposta lista os espaços autorizados

### Requirement: Escopo pelo repositório
O servidor SHALL reconhecer os projetos ligados ao repositório em que foi iniciado e usá-los como escopo quando nenhum outro for configurado.

#### Scenario: Repositório ligado a um projeto
- **WHEN** o servidor é iniciado em uma subpasta de um repositório ligado ao projeto "brain"
- **THEN** as buscas consultam "brain" e os espaços ligados diretamente a ele

### Requirement: Ferramentas de consulta
O servidor SHALL permitir listar espaços autorizados, buscar no brain e listar e ler notas.

#### Scenario: Buscar com origem
- **WHEN** uma ferramenta busca por um assunto
- **THEN** recebe os trechos com espaço, origem e identificador, na mesma ordem que o app mostraria

### Requirement: Ferramentas de cards
O servidor SHALL permitir obter as orientações de cards, procurar cards parecidos e propor cards, e MUST NOT permitir aprovar, editar ou excluir cards.

#### Scenario: Propor cards
- **WHEN** uma ferramenta propõe cards válidos para "ML"
- **THEN** eles aparecem no app como rascunhos de "ML"

#### Scenario: Proposta recusada
- **WHEN** uma proposta viola o padrão
- **THEN** a resposta indica o campo, o motivo e o limite, para que a ferramenta corrija

### Requirement: Criar notas
O servidor SHALL permitir criar notas e atualizar apenas notas criadas por ferramentas, e MUST NOT gravar no brain sem o Sync ou a gravação pedida pelo usuário no app.

#### Scenario: Alterar nota do usuário
- **WHEN** uma ferramenta tenta alterar uma nota escrita pelo usuário
- **THEN** a operação é recusada e a nota não muda

#### Scenario: Nota criada por ferramenta
- **WHEN** uma ferramenta cria uma nota em "ML"
- **THEN** a nota aparece no app e só entra nas buscas do brain após o Sync de "ML"

### Requirement: Escopo mínimo na geração
Durante a geração de cards pelo app, a conexão MUST oferecer somente as ferramentas de cards e somente o estudo da tarefa.

#### Scenario: Leitura de notas na geração
- **WHEN** o provedor tenta ler outras notas durante a geração
- **THEN** a ferramenta não está disponível

### Requirement: Uso com o app aberto ou fechado
O servidor SHALL funcionar com o app aberto ou fechado, sem corromper dados nem bloquear a edição.

#### Scenario: Escritas simultâneas
- **WHEN** uma ferramenta propõe cards enquanto o usuário edita uma nota
- **THEN** as duas gravações são concluídas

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
