# card-authoring Specification

## Purpose

Garante que todo card gerado por LLM ou por ferramenta externa siga o mesmo padrão de qualidade e só entre na revisão depois de aprovado pelo usuário.

## Requirements

### Requirement: Padrão único de cards
O app MUST aplicar as mesmas validações a todo card proposto, seja qual for o provedor ou a ferramenta de origem.

#### Scenario: Mesma proposta por caminhos diferentes
- **WHEN** o mesmo card inválido chega pelo Sync e por uma ferramenta externa
- **THEN** os dois são recusados pelo mesmo motivo

### Requirement: Validações do card
O app MUST recusar card proposto sem origem, com pergunta ou resposta vazia, com pergunta acima de 300 caracteres, com resposta acima de 600 caracteres ou de tipo lacuna sem lacuna.

#### Scenario: Card sem origem
- **WHEN** é proposto um card que não indica nota, trecho ou aula de origem
- **THEN** o card é recusado com um motivo que permite a correção

#### Scenario: Lote com erro parcial
- **WHEN** um lote tem oito cards válidos e dois inválidos
- **THEN** os oito viram rascunho e os dois são devolvidos com o motivo de cada um

### Requirement: Orientações de escrita
O app SHALL fornecer a quem gera cards as orientações de escrita e exemplos do estudo, incluindo uma ideia por card, preferência por "por quê" e "o que acontece se" e ausência de perguntas de sim ou não.

#### Scenario: Consultar orientações
- **WHEN** uma ferramenta pede as orientações de "ML"
- **THEN** recebe as regras e exemplos somente de "ML"

### Requirement: Quantidade por origem
O app MUST limitar a 10 os cards propostos por trecho em cada geração.

#### Scenario: Excesso de cards
- **WHEN** são propostos 15 cards para o mesmo trecho
- **THEN** os 10 primeiros válidos são aceitos e o restante é recusado por excesso

### Requirement: Duplicatas
O app MUST recusar card com a mesma pergunta de outro card do estudo e SHALL sinalizar os muito parecidos para o usuário decidir.

#### Scenario: Pergunta idêntica
- **WHEN** é proposta uma pergunta que difere de uma existente só por maiúsculas, acentos ou espaços
- **THEN** a proposta é recusada como duplicata

#### Scenario: Duplicata em outro estudo
- **WHEN** a mesma pergunta existe apenas em outro estudo
- **THEN** a proposta é aceita e o app não revela a existência do outro card

### Requirement: Aprovação pelo usuário
Cards gerados MUST entrar como rascunho e MUST NOT aparecer na revisão antes da aprovação do usuário.

#### Scenario: Aprovar com edição
- **WHEN** o usuário edita e aprova um rascunho
- **THEN** a versão editada entra como card novo no estudo

#### Scenario: Descartar
- **WHEN** o usuário descarta um rascunho
- **THEN** ele não vira card, e o mesmo trecho sem mudanças não o gera de novo

### Requirement: Aprendizado com as decisões
O app SHALL usar rascunhos aprovados, editados e descartados de um estudo como exemplos nas próximas gerações daquele estudo.

#### Scenario: Correção recorrente
- **WHEN** o usuário editou rascunhos de "Francês" e gera cards de novo em "Francês"
- **THEN** as orientações incluem exemplos dessas edições, e as de "ML" não

### Requirement: Origem visível
O app SHALL permitir ir de um card ou rascunho à nota, ao trecho do livro ou à aula que o originou.

#### Scenario: Origem alterada
- **WHEN** a nota de origem mudou depois da criação do card
- **THEN** o card continua ativo e é sinalizado como tendo origem alterada
