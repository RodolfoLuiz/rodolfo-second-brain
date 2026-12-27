# 0002 — Claude Code como provedor de LLM

Validado em 27/12/2026 com o Claude Code 2.1.358 no Windows 11, login por assinatura (`claude.ai`, plano Pro) e nota sintética. Complementa a decisão 9 do design.

## Modelo

O app usa o `claude-sonnet-5-6`, com esforço médio, no lugar do Haiku (decisão do usuário, 27/12/2026). É o padrão em `crates/sync/src/config.rs`, e o modelo e o esforço podem ser trocados nas configurações.

## Comando

```
claude -p --output-format json --tools "" --restricted --disable-slash-commands --no-chrome
  --no-session-persistence --strict-mcp-config --permission-mode dontAsk --permission-prompts none
  --settings <arquivo> --system-prompt <texto fixo> --model <modelo> --effort <esforço>
  --mcp-config <arquivo> --allowedTools mcp__rsb__get_card_rules,mcp__rsb__find_similar_cards,mcp__rsb__propose_cards
```

- A extração de conceitos troca as duas últimas opções por `--json-schema`.
- O trecho vai por stdin. O diretório de trabalho é vazio e é apagado ao fim.
- `<settings>` contém `forceLoginMethod: claudeai` e `disableAllHooks: true`.
- Do ambiente saem as variáveis `ANTHROPIC_*` e `CLAUDE*`, menos `CLAUDE_CONFIG_DIR`, `CLAUDE_CODE_OAUTH_TOKEN` e `CLAUDE_CODE_GIT_BASH_PATH`.

## Como repetir

O teste fica fora do CI e gasta 3 chamadas da assinatura. `RSB_NEUTRAL_DIR` é uma pasta cujo caminho não identifica ninguém, porque ele segue para o provedor.

```
RSB_NEUTRAL_DIR=<pasta> cargo test -p app --test claude_real -- --ignored --nocapture
```

## Resultado

Esta validação foi feita com o `claude-haiku-5-5`, esforço baixo, para gastar menos da assinatura. O teste agora usa o `claude-sonnet-5-6`, mas ainda não foi repetido com ele.

| Verificação | Resultado |
|---|---|
| Geração de cards de uma nota sintética | 2 rascunhos, visíveis ao concluir a tarefa |
| Extração de conceitos | resposta no schema |
| Credencial | assinatura; nenhuma chave de API (`apiKeySource: none`) |
| Ferramentas oferecidas ao modelo | somente `get_card_rules`, `find_similar_cards` e `propose_cards` |
| Servidores MCP | somente o do app |
| Skills, comandos, hooks, memória | nenhum |
| CLAUDE.md, AGENTS.md, pasta do usuário nos pedidos | ausentes |
| Gravação em outro estudo, mesmo ligado | nenhuma |

## Limites

- **A CLI anexa o e-mail da conta a cada pedido**, em um bloco `# userEmail`. Nenhuma opção, variável ou configuração testada o remove quando o login é o guardado pela própria CLI. O provedor já conhece o e-mail, mas ele entra no contexto do modelo. A confirmação do primeiro envio deve dizer isso.
  - Alternativa não adotada: `CLAUDE_CODE_OAUTH_TOKEN`, obtido com `claude setup-token`, mais um diretório de configuração vazio. Com credencial falsa o e-mail não foi anexado; com um token real não foi verificado.
- Também vão no pedido o diretório de trabalho, o sistema operacional, a data, o modelo e as instruções do servidor MCP.
- Seis plugins embutidos na CLI continuam carregados (`*@builtin`) e cinco tipos de subagente aparecem listados, mas não há ferramenta que os acione.
- Configurações, hooks e políticas gerenciadas da máquina, um perfil de federação em `%APPDATA%\Anthropic` e variáveis de proxy não podem ser isolados.
- A CLI mantém o próprio estado na pasta de configuração do usuário, como em qualquer uso.
- Cota esgotada e login expirado não foram provocados de verdade; os textos reconhecidos vêm da documentação.
- A documentação avisa que `--bare`, que não usa a assinatura, será o padrão do `-p`. Uma versão nova exige repetir este teste.
