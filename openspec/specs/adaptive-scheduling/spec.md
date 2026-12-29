# adaptive-scheduling Specification

## Purpose

Ajusta automaticamente o modelo de memória do usuário a partir das próprias revisões, por estudo, trocando-o apenas quando houver evidência de melhora.

## Requirements

### Requirement: Níveis de modelo
Cada estudo SHALL usar um de três níveis de modelo de memória: padrão, geral do usuário ou próprio do estudo.

#### Scenario: Estudo novo
- **WHEN** um estudo não tem revisões e não existe modelo geral ativo
- **THEN** ele usa o modelo padrão

#### Scenario: Estudo novo com modelo geral
- **WHEN** um estudo é criado e já existe um modelo geral ativo
- **THEN** ele começa com o modelo geral

### Requirement: Treino periódico automático
O app SHALL avaliar novos modelos em segundo plano, no máximo uma vez a cada 30 dias por estudo, e SHALL permitir que o usuário desligue o ajuste automático.

#### Scenario: Prazo cumprido
- **WHEN** passaram 30 dias desde a última avaliação de um estudo com revisões suficientes
- **THEN** o app avalia novos modelos sem interromper o uso

#### Scenario: Ajuste desligado
- **WHEN** o usuário desliga o ajuste automático de um estudo
- **THEN** o modelo daquele estudo não muda sozinho

### Requirement: Dados mínimos
O app MUST NOT avaliar troca de modelo sem a quantidade mínima de revisões configurada, inicialmente 400 para treino e 100 para validação.

#### Scenario: Poucas revisões
- **WHEN** um estudo tem 74 revisões
- **THEN** o modelo não muda e o app mostra quantas revisões faltam

### Requirement: Troca só com melhora comprovada
O app MUST comparar o candidato com o modelo ativo em revisões mais recentes que as usadas no treino e ativá-lo somente se a melhora for estatisticamente consistente.

#### Scenario: Candidato melhor
- **WHEN** o candidato prevê melhor as revisões recentes, com consistência
- **THEN** ele é ativado e a troca é registrada com data, dados usados e métricas

#### Scenario: Diferença inconclusiva
- **WHEN** o candidato é melhor na média, mas a diferença pode ser acaso
- **THEN** o modelo ativo é mantido e a avaliação fica registrada

### Requirement: Isolamento do conteúdo no treino
O modelo geral MUST usar somente avaliações, intervalos e tempos, e MUST NOT usar texto, tags ou origem dos cards.

#### Scenario: Treino com vários estudos
- **WHEN** o modelo geral é treinado com revisões de "Francês" e "ML"
- **THEN** nenhum conteúdo dos cards participa do treino nem aparece em outro estudo

### Requirement: Troca sem sobrecarga
Ao ativar um modelo, o app MUST manter as datas já marcadas e aplicar o novo modelo a partir da próxima resposta de cada card.

#### Scenario: Ativação com cards agendados
- **WHEN** um modelo é ativado e há 300 cards agendados
- **THEN** a fila de hoje não muda por causa da troca

### Requirement: Voltar ao modelo anterior
O app SHALL mostrar o histórico de modelos de cada estudo e permitir reativar um anterior.

#### Scenario: Reverter
- **WHEN** o usuário reativa o modelo anterior
- **THEN** as próximas respostas usam aquele modelo e nenhuma revisão é perdida

### Requirement: Retenção desejada sob controle do usuário
O app SHALL sugerir valores de retenção desejada com a carga estimada de cada um, e MUST NOT alterá-la sem confirmação.

#### Scenario: Sugestão de retenção
- **WHEN** há dados suficientes para estimar a carga de "Francês"
- **THEN** o app mostra o tempo diário previsto para pelo menos três valores e mantém o atual até o usuário escolher
