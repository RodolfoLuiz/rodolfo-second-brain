# desktop-shell Specification

## Purpose

Define como o app se comporta como programa de Windows: navegação, aparência, trabalho em segundo plano, uso offline e proteção dos dados locais.

## Requirements

### Requirement: Navegação pelos módulos
O app SHALL oferecer acesso a Estudos, Projetos, Revisão, Busca e Configurações a partir de uma única janela em português.

#### Scenario: Abrir um estudo
- **WHEN** o usuário escolhe um estudo na navegação
- **THEN** o app mostra notas, livros, aulas e cards apenas daquele estudo

### Requirement: Aparência minimalista e branca
O app SHALL usar fundo branco e SHALL manter contraste mínimo de 4,5:1 entre texto e fundo.

#### Scenario: Tela inicial
- **WHEN** o usuário abre o app
- **THEN** a janela aparece com fundo branco e sem painéis além da navegação e do conteúdo

### Requirement: Uso pelo teclado
O app SHALL permitir navegar entre módulos, criar nota, buscar e responder cards sem mouse.

#### Scenario: Sessão de revisão pelo teclado
- **WHEN** o usuário revisa cards usando só o teclado
- **THEN** consegue mostrar a resposta, avaliar e passar ao próximo card

### Requirement: Uma instância por vez
O app MUST impedir que duas janelas do app operem os mesmos dados ao mesmo tempo.

#### Scenario: Abrir o app duas vezes
- **WHEN** o usuário abre o app com ele já aberto
- **THEN** a janela existente recebe o foco e nenhuma segunda janela é criada

### Requirement: Tarefas longas não travam a tela
O app SHALL executar Sync, indexação, treino, download e backup em segundo plano, com estado visível e opção de cancelar.

#### Scenario: Escrever durante um Sync
- **WHEN** um Sync está em andamento e o usuário edita uma nota
- **THEN** a edição continua respondendo e é salva

#### Scenario: Fechar durante uma tarefa
- **WHEN** o usuário fecha o app com uma tarefa em andamento
- **THEN** a tarefa volta a ficar pendente na próxima abertura, sem gravação parcial visível

### Requirement: Funcionamento offline
O app MUST manter leitura, notas, revisão e busca disponíveis sem internet e sem provedor de LLM.

#### Scenario: Sem internet
- **WHEN** o computador está sem internet
- **THEN** o usuário lê, anota, revisa e busca normalmente, e só as ações que dependem da rede ficam pendentes

### Requirement: Credenciais no cofre do Windows
O app MUST guardar tokens e chaves somente no cofre de credenciais do Windows.

#### Scenario: Inspecionar os arquivos do app
- **WHEN** uma conta do Google está conectada
- **THEN** nenhum token aparece no banco, nas configurações, nos logs ou no backup

### Requirement: Logs sem conteúdo pessoal
O app MUST NOT gravar em log o texto de notas, livros, cards ou perguntas de busca.

#### Scenario: Falha ao processar uma nota
- **WHEN** ocorre um erro ao processar uma nota
- **THEN** o log identifica a operação e o identificador da nota, sem o texto

### Requirement: Atualização segura dos dados
Ao abrir uma versão nova que altere o formato dos dados, o app MUST criar uma cópia de segurança local antes de convertê-los.

#### Scenario: Conversão com falha
- **WHEN** a conversão dos dados falha
- **THEN** os dados anteriores permanecem intactos e o app informa onde está a cópia

#### Scenario: Dados de versão mais nova
- **WHEN** os dados foram criados por uma versão mais nova do app
- **THEN** o app se recusa a abri-los e não os altera
