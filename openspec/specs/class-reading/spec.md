# class-reading Specification

## Purpose

Permite estudar uma aula com um livro ao lado e reunir na aula as marcações feitas durante a leitura, sem tirá-las do livro.

## Requirements

### Requirement: Livro e aula lado a lado
O app SHALL permitir ver e usar ao mesmo tempo um livro e uma aula do mesmo estudo, abrindo o par a partir da aula ou do livro.

#### Scenario: Abrir um livro pela aula
- **WHEN** o usuário escolhe um livro do estudo em uma aula
- **THEN** o livro abre na última posição de leitura, com a nota da aula ao lado, pronta para edição

#### Scenario: Abrir uma aula pelo livro
- **WHEN** o usuário está lendo um livro e escolhe uma aula do estudo
- **THEN** a aula aparece ao lado e o livro continua na mesma posição

#### Scenario: Escrever com o livro aberto
- **WHEN** o usuário escreve na nota da aula e avança no livro
- **THEN** o texto é salvo e o livro avança, sem que um interrompa o outro

#### Scenario: Escolha limitada ao estudo
- **WHEN** o usuário de "ML" abre a lista de livros de uma aula ou a lista de aulas de um livro
- **THEN** só aparecem livros e aulas de "ML"

### Requirement: Livro opcional e trocável
O app MUST NOT exigir um livro para usar uma aula, e SHALL permitir trocar ou fechar o livro ou a aula a qualquer momento sem alterar a nota nem as marcações já feitas.

#### Scenario: Aula sem livro
- **WHEN** o usuário abre a nota de uma aula sem escolher livro
- **THEN** a nota abre sozinha e o app não pede um livro

#### Scenario: Trocar de livro na mesma aula
- **WHEN** o usuário marca um trecho em um livro e troca para outro livro na mesma aula
- **THEN** a nota da aula continua aberta e a marcação do primeiro livro continua na aula

#### Scenario: Troca com texto que não salva
- **WHEN** a nota da aula não pode ser salva e o usuário troca de livro ou de aula
- **THEN** o app mantém o texto na tela e avisa antes de trocar

### Requirement: Último livro da aula
O app SHALL oferecer primeiro o último livro aberto em cada aula, sem abri-lo sozinho.

#### Scenario: Voltar a uma aula
- **WHEN** o usuário volta a uma aula em que tinha aberto um livro
- **THEN** esse livro aparece como primeira opção e os demais livros do estudo continuam disponíveis

#### Scenario: Último livro removido do estudo
- **WHEN** o último livro aberto em uma aula é removido do estudo
- **THEN** a aula deixa de oferecê-lo e sua nota não muda

### Requirement: Marcações vinculadas à aula aberta
Com uma aula aberta ao lado, o app SHALL manter no livro toda marcação ou nota de trecho feita nele e vinculá-la também a essa aula. A aula em uso MUST estar sempre identificada na tela.

#### Scenario: Marcar com a aula aberta
- **WHEN** o usuário realça um trecho com a aula "ML T1" aberta
- **THEN** o realce aparece no livro e na lista de marcações de "ML T1"

#### Scenario: Marcar sem aula aberta
- **WHEN** o usuário realça um trecho sem aula aberta
- **THEN** o realce aparece só no livro

#### Scenario: Anotar um trecho antigo na aula
- **WHEN** o usuário escreve uma nota em uma marcação sem aula, com "ML T1" aberta
- **THEN** a marcação passa a aparecer também em "ML T1"

#### Scenario: Trecho de outra aula
- **WHEN** o usuário altera, com "ML T2" aberta, uma marcação vinculada a "ML T1"
- **THEN** a alteração vale e a marcação continua em "ML T1"

### Requirement: Marcações reunidas na aula
O app SHALL listar as marcações de uma aula com livro, capítulo, trecho e nota, e SHALL permitir abrir o livro no trecho.

#### Scenario: Marcações de dois livros
- **WHEN** uma aula tem marcações feitas em dois livros
- **THEN** as duas aparecem na aula, cada uma com o nome do seu livro

#### Scenario: Ir ao trecho pela aula
- **WHEN** o usuário escolhe uma marcação da aula feita em outro livro
- **THEN** esse livro abre no trecho marcado, com a mesma aula ao lado

#### Scenario: Remover uma marcação vinculada
- **WHEN** o usuário remove do livro uma marcação vinculada a uma aula
- **THEN** ela sai do livro e da aula, e a nota da aula não muda

### Requirement: Vínculo editável
O app SHALL permitir vincular uma marcação a uma aula do mesmo estudo, mudá-la de aula e desvinculá-la. Cada marcação MUST ter no máximo uma aula.

#### Scenario: Vincular uma marcação antiga
- **WHEN** o usuário escolhe "ML T1" para uma marcação feita sem aula
- **THEN** a marcação aparece em "ML T1" e não muda no livro

#### Scenario: Mudar de aula
- **WHEN** o usuário muda uma marcação de "ML T1" para "ML T2"
- **THEN** ela aparece só em "ML T2" e não muda no livro

#### Scenario: Desvincular
- **WHEN** o usuário desvincula uma marcação da aula
- **THEN** ela sai da aula e continua no livro com sua nota

#### Scenario: Aula de outro estudo
- **WHEN** uma marcação de "ML" é vinculada a uma aula que pertence a "RL"
- **THEN** a operação é recusada e a marcação não muda

#### Scenario: Estudo arquivado
- **WHEN** o estudo está arquivado
- **THEN** o livro e as marcações das aulas podem ser lidos, mas nenhum vínculo pode mudar

### Requirement: Vínculo preservado quando a agenda muda
O app MUST preservar as marcações, seus vínculos e o estudo da aula quando ela for alterada ou excluída na agenda, mesmo que a aula não tenha nota.

#### Scenario: Aula marcada e remarcada
- **WHEN** uma aula com marcações muda de título e horário e a agenda é atualizada
- **THEN** ela mostra os novos dados e mantém as marcações no mesmo estudo

#### Scenario: Aula marcada e excluída
- **WHEN** uma aula sem nota, mas com marcações, é excluída da agenda
- **THEN** ela continua no estudo como removida da agenda, com suas marcações

#### Scenario: Agenda indisponível
- **WHEN** a autorização do Google expira ou não há internet
- **THEN** o usuário abre livro e aula lado a lado e marca trechos normalmente

### Requirement: Vínculo fora do conhecimento gravado
Vincular, mudar ou desvincular uma marcação MUST NOT alterar o que está no brain nem os cards, e MUST NOT tornar a marcação visível em outro espaço.

#### Scenario: Sync depois de vincular
- **WHEN** o usuário só vincula à aula uma marcação já sincronizada e pede um Sync
- **THEN** o Sync não encontra mudança nessa marcação e nenhum card é criado ou alterado

#### Scenario: Vínculo não cruza estudos
- **WHEN** o mesmo livro está em "ML" e "RL" e o usuário marca um trecho em uma aula de "ML"
- **THEN** a marcação não aparece no livro, nas aulas nem nas buscas de "RL"

### Requirement: Espaço dividido entre livro e aula
O app MUST manter livro e aula visíveis lado a lado em qualquer largura permitida da janela, SHALL recolher o menu enquanto os dois estão abertos e SHALL permitir ajustar a divisão entre eles.

#### Scenario: Menor largura da janela
- **WHEN** a janela está na menor largura permitida, com livro e aula abertos
- **THEN** os dois continuam visíveis e utilizáveis, sem rolagem horizontal da janela

#### Scenario: Menu recolhido
- **WHEN** o usuário abre livro e aula lado a lado
- **THEN** o menu se recolhe, continua acessível por um controle e pelos atalhos, e volta ao fechar um dos dois

#### Scenario: Ajustar a divisória
- **WHEN** o usuário muda a divisão entre livro e aula, com o mouse ou o teclado, e abre outra aula com livro
- **THEN** a divisão escolhida é mantida, e o livro continua no mesmo trecho

### Requirement: Alternar o foco pelo teclado
O app SHALL permitir levar o foco do livro à aula e de volta sem mouse.

#### Scenario: Alternar pelo teclado
- **WHEN** o usuário está no livro e aciona o atalho de alternar
- **THEN** o foco vai para a aula, e o mesmo atalho volta ao livro
