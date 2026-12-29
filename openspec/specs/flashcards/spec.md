# flashcards Specification

## Purpose

Permite revisar cards com repetição espaçada por estudo e registra cada resposta de forma completa, para que o agendamento possa ser melhorado depois.

## Requirements

### Requirement: Cards por estudo
O app SHALL permitir criar, editar, suspender e excluir cards dos tipos básico, reversível e lacuna, cada um pertencente a um estudo.

#### Scenario: Criar card à mão
- **WHEN** o usuário cria um card básico em "Francês"
- **THEN** o card entra como novo na fila de "Francês"

#### Scenario: Card reversível
- **WHEN** o usuário cria um card reversível
- **THEN** cada direção é revisada e agendada separadamente

#### Scenario: Editar o texto
- **WHEN** o usuário corrige o texto de um card já revisado
- **THEN** o histórico e o agendamento são mantidos

### Requirement: Fila de revisão
O app SHALL montar a fila do dia com os cards vencidos e novos, por estudo ou de todos os estudos ativos, respeitando um limite diário de cards novos por estudo.

#### Scenario: Limite de cards novos
- **WHEN** o limite de "Francês" é 10 e há 25 cards novos
- **THEN** a fila do dia inclui no máximo 10 cards novos de "Francês"

#### Scenario: Card suspenso
- **WHEN** um card está suspenso
- **THEN** ele não aparece na fila

### Requirement: Avaliação da resposta
O app SHALL mostrar a pergunta, revelar a resposta sob comando e aceitar as avaliações Errei, Difícil, Bom e Fácil, com o próximo intervalo de cada uma.

#### Scenario: Responder um card
- **WHEN** o usuário avalia o card como Bom
- **THEN** o card é reagendado para o intervalo mostrado naquele botão

#### Scenario: Errar um card
- **WHEN** o usuário avalia o card como Errei
- **THEN** o card volta a aparecer no mesmo dia

### Requirement: Agendamento por probabilidade de lembrar
O app SHALL agendar cada card para quando a chance prevista de lembrar chegar à retenção desejada do estudo.

#### Scenario: Retenção padrão
- **WHEN** um estudo é criado
- **THEN** sua retenção desejada é 90%

#### Scenario: Retenção maior
- **WHEN** o usuário aumenta a retenção desejada de um estudo
- **THEN** os próximos intervalos ficam iguais ou menores para o mesmo histórico

#### Scenario: Retenção acima do limite
- **WHEN** o usuário informa 97% ou mais
- **THEN** o app recusa e explica que a carga de revisão ficaria excessiva

### Requirement: Passos no mesmo dia
O app MUST manter os passos de aprendizado e reaprendizado mais curtos que um dia.

#### Scenario: Passo longo
- **WHEN** o usuário configura um passo de um dia ou mais
- **THEN** o app recusa a configuração

### Requirement: Registro completo das revisões
O app MUST registrar, para cada resposta: card, estudo, instante, dia de estudo, avaliação, tempo de resposta, intervalo anterior, intervalo dado, chance prevista de lembrar e versão do modelo usado.

#### Scenario: Registrar uma resposta
- **WHEN** o usuário responde um card
- **THEN** o registro com todos esses dados existe mesmo que o app seja fechado logo em seguida

### Requirement: Histórico imutável
O app MUST NOT alterar nem apagar registros de revisão ao editar cards, desfazer respostas ou trocar de modelo.

#### Scenario: Desfazer a última resposta
- **WHEN** o usuário desfaz a última resposta
- **THEN** o card volta ao estado anterior, e o histórico guarda a resposta e o fato de ter sido desfeita

### Requirement: Estatísticas por estudo
O app SHALL mostrar por estudo a carga prevista, a retenção observada e a retenção desejada.

#### Scenario: Comparar retenção
- **WHEN** o usuário abre as estatísticas de "Francês"
- **THEN** vê a porcentagem real de acertos ao lado da desejada, calculada só com revisões de "Francês"
