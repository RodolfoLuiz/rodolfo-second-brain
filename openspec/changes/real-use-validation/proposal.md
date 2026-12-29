# Proposal

## Why

O app foi construído e testado com dublês e conteúdo sintético na change `our-app`. Sete tarefas dela dependem de conta, conteúdo e uso reais do usuário, e não podem ser dadas como concluídas sem isso.

## What Changes

Módulos afetados: Estudo, Brain e Cards, sem mudança de comportamento. Esta change só confere o que já existe:

- backup, restauração e agenda com a conta real do Google;
- avaliação da busca com perguntas reais;
- uma aula real, duas semanas de uso e a troca do Anki no plano de estudos;
- limpeza do que os agentes geraram durante a implementação.

Fora do escopo: funcionalidade nova. Defeito encontrado vira correção pequena, ou outra change se mudar o comportamento especificado.

## Capabilities

### New Capabilities

Nenhuma.

### Modified Capabilities

Nenhuma. A change declara `skip_specs`.

## Impact

- `docs/pendencias.md`, `docs/decisoes/0004-busca.md` e `scripts/scenario-exceptions.json`.
- Configuração da busca, se a avaliação mostrar ganho em algum recurso.
- Fora do repositório: `D:\dev\projects\aprendizados\AGENTS.md` e as pastas da limpeza, só com o ok do usuário.
