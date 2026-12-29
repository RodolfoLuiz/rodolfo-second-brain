# calendar-classes Specification

## Purpose

Permite tomar notas por aula a partir dos eventos do Google Calendar, sem nunca alterar a agenda do usuário.

## Requirements

### Requirement: Conectar o Google Calendar
O app SHALL permitir conectar e desconectar uma conta do Google com permissão somente de leitura da agenda.

#### Scenario: Conectar
- **WHEN** o usuário conclui a autorização no navegador
- **THEN** o app lista as agendas disponíveis para escolha

#### Scenario: Autorização negada
- **WHEN** o usuário cancela ou nega a autorização
- **THEN** o app volta ao estado desconectado e explica como tentar de novo

#### Scenario: Desconectar
- **WHEN** o usuário desconecta a conta
- **THEN** as credenciais são removidas e as notas de aula permanecem

### Requirement: Ligar aulas a um estudo
O app SHALL permitir escolher agendas e regras de título que associam eventos a um estudo, e MUST NOT associar eventos que não correspondam a elas.

#### Scenario: Regra por título
- **WHEN** a regra de "ML" é o título começar com "ML" e a agenda tem eventos "ML T1" e "Dentista"
- **THEN** só "ML T1" aparece em "ML"

#### Scenario: Título que começa com emoji
- **WHEN** a regra de "ML" é o título começar com "ML" e a agenda tem o evento "💼 ML T1"
- **THEN** ele aparece em "ML"

#### Scenario: Evento em dois estudos
- **WHEN** um evento corresponde às regras de dois estudos
- **THEN** o app pede que o usuário escolha um

### Requirement: Nota por aula
O app SHALL criar, a partir de uma aula, uma nota já ligada a ela com título e data.

#### Scenario: Criar nota da aula de hoje
- **WHEN** o usuário escolhe uma aula sem nota e pede para anotar
- **THEN** a nota é criada no estudo e aberta para edição

#### Scenario: Aula com nota
- **WHEN** a aula já tem nota
- **THEN** o app abre a nota existente

#### Scenario: Aula recorrente
- **WHEN** o evento se repete toda semana
- **THEN** cada ocorrência tem sua própria nota

### Requirement: Mudanças na agenda
O app MUST preservar a nota quando a aula for alterada ou excluída na agenda.

#### Scenario: Aula remarcada
- **WHEN** uma aula com nota muda de horário e a agenda é atualizada
- **THEN** a aula mostra o novo horário e continua ligada à mesma nota

#### Scenario: Aula excluída
- **WHEN** uma aula com nota é excluída da agenda
- **THEN** a nota permanece, com a aula marcada como removida

### Requirement: Agenda somente leitura
O app MUST NOT criar, alterar ou excluir eventos.

#### Scenario: Permissão solicitada
- **WHEN** o app pede autorização
- **THEN** o pedido inclui apenas leitura da agenda

### Requirement: Falha da integração
Quando o Google estiver indisponível ou a autorização expirar, o app SHALL mostrar as aulas já conhecidas e o que fazer para reconectar.

#### Scenario: Autorização expirada
- **WHEN** a autorização expira
- **THEN** as aulas já carregadas e suas notas continuam acessíveis e o app oferece reconectar
