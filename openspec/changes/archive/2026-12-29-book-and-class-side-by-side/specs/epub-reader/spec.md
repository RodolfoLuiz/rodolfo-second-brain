# Spec Delta

## ADDED Requirements

### Requirement: Rolagem contínua
O leitor SHALL rolar o texto na vertical acompanhando a roda do mouse, o touchpad e o teclado, e esse MUST ser o modo inicial.

#### Scenario: Gesto curto
- **WHEN** o usuário faz um movimento curto no touchpad, menor que um passo da roda
- **THEN** o texto se move na mesma direção, na proporção do gesto

#### Scenario: Gestos seguidos
- **WHEN** o usuário gira a roda várias vezes seguidas sem pausa
- **THEN** todos os movimentos contam e o texto para quando o gesto termina

#### Scenario: Ponteiro na margem do livro
- **WHEN** o usuário gira a roda com o ponteiro na margem ao lado do texto
- **THEN** o texto rola como se o ponteiro estivesse sobre ele

#### Scenario: Retomar no modo de rolagem
- **WHEN** o usuário rola até o meio de um capítulo, fecha o livro e o reabre
- **THEN** o livro abre no mesmo trecho

### Requirement: Passagem entre capítulos na rolagem
No modo de rolagem, o leitor SHALL passar ao capítulo vizinho quando o usuário chega à borda do capítulo e faz um novo gesto na mesma direção. Cada gesto MUST passar no máximo um capítulo.

#### Scenario: Fim do capítulo
- **WHEN** o usuário está no fim de um capítulo e faz um novo gesto para baixo
- **THEN** o capítulo seguinte abre no início

#### Scenario: Começo do capítulo
- **WHEN** o usuário está no começo de um capítulo e faz um novo gesto para cima
- **THEN** o capítulo anterior abre no fim

#### Scenario: Impulso ao chegar à borda
- **WHEN** um gesto longo alcança o fim do capítulo antes de terminar
- **THEN** o texto para no fim, e o resto desse gesto não abre o capítulo seguinte

#### Scenario: Fim do livro
- **WHEN** o usuário continua rolando no fim do último capítulo
- **THEN** a posição não muda e nenhum erro aparece

### Requirement: Modo de páginas
O leitor SHALL oferecer o modo de páginas como opção, em que cada gesto da roda ou do touchpad avança ou volta exatamente uma página, e SHALL manter o modo escolhido nas próximas leituras.

#### Scenario: Uma página por gesto
- **WHEN** o usuário faz um gesto no modo de páginas, curto ou com impulso
- **THEN** o livro muda exatamente uma página

#### Scenario: Mudança de direção
- **WHEN** o usuário avança uma página e logo faz um gesto na direção contrária
- **THEN** o livro volta uma página

#### Scenario: Trocar de modo durante a leitura
- **WHEN** o usuário troca entre rolagem e páginas no meio de um capítulo
- **THEN** o trecho que estava no alto da tela continua visível e as marcações continuam sobre o mesmo texto

### Requirement: Conforto do texto
O leitor SHALL permitir ajustar a largura do texto e o espaço entre linhas, além do tamanho da letra, e SHALL manter os ajustes nas próximas leituras.

#### Scenario: Ajustar durante a leitura
- **WHEN** o usuário muda a largura ou o espaço entre linhas no meio de um capítulo
- **THEN** o texto se reorganiza, o trecho que estava no alto da tela continua visível e as marcações continuam sobre o mesmo texto

#### Scenario: Ajustes mantidos
- **WHEN** o usuário ajusta o texto, fecha o app e abre outro livro
- **THEN** o livro abre com os mesmos ajustes

### Requirement: Modo foco
O leitor SHALL oferecer um modo que esconde o menu do app e as barras do leitor, mantendo visível o nome da aula em uso, quando houver.

#### Scenario: Entrar e sair do foco
- **WHEN** o usuário entra no modo foco e aperta Esc
- **THEN** o menu e as barras voltam, e o livro continua aberto no mesmo trecho
