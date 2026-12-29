# brain-search Specification

## Purpose

Define como o conhecimento gravado no brain local é indexado, relacionado e encontrado com precisão, sempre dentro dos espaços permitidos.

## Requirements

### Requirement: Busca híbrida
O app SHALL combinar busca por palavras e busca por significado em uma única lista ordenada.

#### Scenario: Termo exato
- **WHEN** o usuário busca por uma sigla ou identificador presente em uma única nota
- **THEN** essa nota aparece entre os primeiros resultados

#### Scenario: Outra formulação
- **WHEN** o usuário descreve uma ideia com palavras diferentes das usadas na nota
- **THEN** a nota ainda aparece nos resultados

#### Scenario: Idiomas diferentes
- **WHEN** a pergunta está em português e a nota correspondente está em inglês ou francês
- **THEN** a nota pode ser encontrada pelo significado

### Requirement: Espaço aplicado antes do ranking
O app MUST restringir os candidatos aos espaços permitidos antes de ordenar os resultados.

#### Scenario: Espaço pequeno ao lado de um grande
- **WHEN** "Francês" tem 5 trechos relevantes, "ML" tem milhares e o usuário busca em "Francês" sem ligação
- **THEN** os 5 trechos relevantes são retornados, sem perda causada por resultados de "ML"

#### Scenario: Espaços ligados
- **WHEN** a busca parte de um espaço ligado a outro
- **THEN** os resultados dos dois são combinados e cada um mostra o espaço de origem

### Requirement: Origem dos resultados
Cada resultado MUST mostrar o trecho, o espaço e a origem, e SHALL permitir abri-la.

#### Scenario: Resultado vindo de livro
- **WHEN** o usuário abre um resultado que veio de uma marcação em livro
- **THEN** o leitor abre naquele trecho

### Requirement: Grafo de conhecimento
O app SHALL relacionar notas, trechos, livros, aulas, repositórios e tags e SHALL mostrar as relações de um item com sua origem.

#### Scenario: Relações de uma nota
- **WHEN** o usuário abre as relações de uma nota
- **THEN** vê os itens ligados a ela, quem fez cada relação e onde ela foi escrita

#### Scenario: Tag com o mesmo nome em outro espaço
- **WHEN** a tag "atenção" existe em "ML" e em "Francês", sem ligação entre os espaços
- **THEN** são duas tags distintas, e cada uma mostra só as notas do seu espaço

### Requirement: Recursos avançados só com ganho medido
A expansão pelo grafo e a reordenação por modelo MUST ficar desligadas por padrão até melhorarem a qualidade medida no conjunto de avaliação.

#### Scenario: Recurso sem ganho
- **WHEN** a avaliação com o grafo não supera a avaliação sem ele
- **THEN** o grafo continua disponível para navegação, mas não altera a ordem da busca

### Requirement: Avaliação da busca
O app SHALL medir a qualidade da busca com perguntas e respostas esperadas do usuário em português, inglês e francês, informando recall, MRR e nDCG.

#### Scenario: Comparar configurações
- **WHEN** o usuário executa a avaliação com duas configurações
- **THEN** recebe as três métricas e o tempo de resposta de cada uma, no geral e por idioma

#### Scenario: Conjunto privado
- **WHEN** o usuário cria perguntas de avaliação com conteúdo próprio
- **THEN** elas ficam somente nos dados locais, fora do repositório público

### Requirement: Modelos locais
O app MUST calcular os vetores no próprio computador, funcionando sem placa de vídeo, e SHALL pedir confirmação antes de baixar modelos, informando o tamanho.

#### Scenario: Modelo ausente
- **WHEN** o modelo ainda não foi baixado
- **THEN** a busca por palavras funciona e o app informa que a busca por significado está indisponível

#### Scenario: Download corrompido
- **WHEN** o arquivo baixado não passa na verificação de integridade
- **THEN** ele é descartado e o app oferece tentar de novo

### Requirement: Troca de modelo
O app MUST NOT comparar vetores de modelos diferentes e SHALL reindexar o conteúdo ao trocar de modelo, mantendo a busca disponível durante a troca.

#### Scenario: Reindexação interrompida
- **WHEN** o app é fechado durante a reindexação
- **THEN** a busca continua usando o modelo anterior e a reindexação é retomada depois
