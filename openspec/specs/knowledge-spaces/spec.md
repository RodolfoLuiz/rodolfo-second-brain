# knowledge-spaces Specification

## Purpose

Define os espaços de conhecimento, que são estudos ou projetos, e garante que o conteúdo de um nunca apareça em outro sem ligação explícita do usuário.

## Requirements

### Requirement: Criar e gerenciar espaços
O app SHALL permitir criar, renomear, arquivar e reativar espaços do tipo estudo ou projeto.

#### Scenario: Criar um estudo
- **WHEN** o usuário cria o estudo "Francês"
- **THEN** ele aparece em Estudos, vazio e sem ligação com outros espaços

#### Scenario: Nome repetido
- **WHEN** o usuário cria um espaço com o nome de outro espaço ativo do mesmo tipo
- **THEN** o app recusa e explica o motivo

#### Scenario: Arquivar um estudo
- **WHEN** o usuário arquiva um estudo
- **THEN** seus cards saem da fila de revisão, seu conteúdo sai das buscas e nada é apagado

### Requirement: Dono único do conteúdo
Todo conteúdo criado no app MUST pertencer a exatamente um espaço.

#### Scenario: Criar uma nota
- **WHEN** o usuário cria uma nota dentro de "ML"
- **THEN** a nota pertence somente a "ML"

### Requirement: Isolamento por padrão
O app MUST NOT usar conteúdo de um espaço ao buscar, relacionar ou gerar cards em outro espaço que não esteja ligado a ele.

#### Scenario: Termo existente em dois estudos
- **WHEN** "Francês" e "ML" contêm a palavra "modelo" e o usuário busca por ela em "ML"
- **THEN** os resultados vêm somente de "ML"

#### Scenario: Ranking independente
- **WHEN** o conteúdo de "Francês" muda e "ML" não está ligado a ele
- **THEN** a ordem dos resultados de uma mesma busca em "ML" não muda

### Requirement: Ligação explícita entre espaços
O app SHALL permitir que o usuário ligue dois espaços e desfaça a ligação, e MUST NOT criar ligações sozinho.

#### Scenario: Ligar um projeto a um estudo
- **WHEN** o usuário liga o projeto "brain" ao estudo "ML"
- **THEN** a busca em qualquer um dos dois passa a incluir o outro e identifica a origem de cada resultado

#### Scenario: Desfazer a ligação
- **WHEN** o usuário remove a ligação
- **THEN** a próxima busca em cada espaço volta a incluir só o próprio conteúdo

### Requirement: Ligação não transitiva
O app MUST limitar o alcance de um espaço a ele mesmo e aos espaços ligados diretamente a ele.

#### Scenario: Cadeia de ligações
- **WHEN** A está ligado a B e B está ligado a C, mas A não está ligado a C
- **THEN** uma busca em A inclui A e B e não inclui C

### Requirement: Cards separados mesmo com ligação
O app MUST manter cards, filas e modelo de memória separados por estudo, mesmo quando os espaços estão ligados.

#### Scenario: Gerar cards em estudo ligado
- **WHEN** "ML" está ligado a "Estatística" e o usuário gera cards em "ML"
- **THEN** os cards usam somente conteúdo de "ML" e ficam somente em "ML"
