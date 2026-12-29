# llm-providers Specification

## Purpose

Permite trocar a ferramenta de LLM usada pelo app sem mudar o comportamento dos módulos e define os limites e as falhas dessa integração.

## Requirements

### Requirement: Provedor configurável
O app SHALL permitir escolher provedor, modelo e nível de esforço para cada tipo de tarefa de LLM, sendo o Claude Code o provedor inicial.

#### Scenario: Trocar o modelo
- **WHEN** o usuário muda o modelo da geração de cards
- **THEN** a próxima geração usa o novo modelo e as demais tarefas não mudam

#### Scenario: Provedor desconhecido
- **WHEN** a configuração indica um provedor que o app não conhece
- **THEN** o app informa o erro e não executa a tarefa com outro provedor

### Requirement: Verificar o provedor
O app SHALL mostrar se o provedor está instalado, autenticado e em versão compatível, e SHALL permitir testá-lo.

#### Scenario: Claude Code ausente
- **WHEN** o Claude Code não está instalado
- **THEN** o app mostra como resolver e mantém disponíveis todas as funções que não usam LLM

### Requirement: Uso da conta escolhida
O app MUST NOT usar uma chave de API cobrada à parte quando o usuário configurou o uso da própria assinatura.

#### Scenario: Chave presente no sistema
- **WHEN** existe uma chave de API nas variáveis do Windows e o provedor está configurado para a assinatura
- **THEN** a tarefa usa a assinatura ou falha com explicação, sem usar a chave

### Requirement: Falha deixa trabalho pendente
Quando o provedor falha, expira ou fica sem cota, o app MUST manter a tarefa pendente, sem perder notas nem deixar resultados parciais.

#### Scenario: Sem cota
- **WHEN** a cota acaba durante a geração de cards
- **THEN** os trechos concluídos ficam prontos, os demais ficam pendentes e o usuário pode retomar depois

#### Scenario: Tempo esgotado
- **WHEN** o provedor não responde no tempo limite configurado
- **THEN** a execução é encerrada e a tarefa fica pendente

#### Scenario: Resposta inválida
- **WHEN** o provedor devolve um resultado fora do formato esperado
- **THEN** nada desse resultado é gravado e a tarefa fica pendente com o motivo

### Requirement: Conteúdo tratado como dado
O app MUST impedir que instruções contidas em notas, livros ou aulas façam o provedor executar comandos, ler arquivos, acessar a rede ou sair do espaço da tarefa.

#### Scenario: Instrução escondida em livro
- **WHEN** um trecho contém um pedido para ler arquivos ou aprovar cards
- **THEN** a tarefa não dispõe de meios para fazê-lo e gera, no máximo, rascunhos do próprio estudo

### Requirement: Transparência do envio
O app SHALL informar qual provedor recebe o conteúdo e MUST NOT enviar conteúdo a um provedor sem uma ação ou configuração do usuário.

#### Scenario: Primeiro uso
- **WHEN** o usuário aciona pela primeira vez uma tarefa que usa LLM
- **THEN** o app informa o provedor e o tipo de conteúdo enviado e pede confirmação
