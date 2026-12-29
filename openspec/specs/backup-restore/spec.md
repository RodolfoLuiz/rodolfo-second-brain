# backup-restore Specification

## Purpose

Protege os dados do usuário com cópias consistentes no Google Drive e uma restauração que comprovadamente funciona.

## Requirements

### Requirement: Backup consistente
O app MUST gerar cada backup a partir de um retrato consistente dos dados, mesmo durante o uso.

#### Scenario: Backup durante edição
- **WHEN** o usuário edita uma nota enquanto o backup roda
- **THEN** o backup contém a nota inteira, antes ou depois da edição, e a edição não é bloqueada

### Requirement: Conteúdo do backup
O backup SHALL incluir notas, imagens, livros, marcações, cards, histórico de revisões, brain, ligações e configurações, e MUST NOT incluir credenciais nem modelos baixados.

#### Scenario: Restaurar em outro computador
- **WHEN** o backup é restaurado em um computador novo
- **THEN** todo o conteúdo reaparece e o app pede para reconectar o Google e baixar os modelos

### Requirement: Envio ao Google Drive
O app SHALL enviar backups a uma pasta própria no Google Drive, por pedido do usuário e automaticamente uma vez por dia de uso, com permissão apenas sobre arquivos criados pelo app.

#### Scenario: Backup diário
- **WHEN** o app está em uso, conectado, e o último backup tem mais de 24 horas
- **THEN** um novo backup é enviado em segundo plano

#### Scenario: Falha no envio
- **WHEN** a internet cai durante o envio
- **THEN** o envio é tentado de novo depois, os backups anteriores permanecem e o app mostra a data do último backup concluído

#### Scenario: Sem espaço no Drive
- **WHEN** o Google Drive está cheio
- **THEN** o app avisa e não apaga backups anteriores para liberar espaço

### Requirement: Backup verificado
O app MUST considerar um backup concluído somente após conferir a integridade do que foi enviado.

#### Scenario: Arquivo incompleto
- **WHEN** o arquivo no Drive difere do arquivo local
- **THEN** o backup é marcado como falho e não conta como o mais recente

### Requirement: Retenção
O app SHALL manter os 10 backups concluídos mais recentes e remover os mais antigos somente após um novo ser concluído.

#### Scenario: Décimo primeiro backup
- **WHEN** o décimo primeiro backup é concluído
- **THEN** o mais antigo é removido e restam 10

### Requirement: Restauração segura
O app SHALL restaurar um backup escolhido pelo usuário, conferindo a integridade antes e guardando uma cópia dos dados atuais.

#### Scenario: Restaurar
- **WHEN** o usuário confirma a restauração
- **THEN** os dados passam a ser os do backup e a cópia anterior fica disponível para voltar atrás

#### Scenario: Backup corrompido
- **WHEN** o backup não passa na verificação
- **THEN** a restauração é recusada e os dados atuais não mudam

### Requirement: Backup local
O app SHALL permitir salvar e restaurar o mesmo backup em uma pasta local, sem conta do Google.

#### Scenario: Usuário sem Google
- **WHEN** o usuário nunca conectou uma conta do Google
- **THEN** consegue criar e restaurar um backup local
