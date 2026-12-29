# Servidor MCP

O `rodolfo-second-brain-mcp` deixa uma ferramenta como o Claude Code consultar o brain, criar notas e propor cards.
Ele fala MCP por stdio, usa os mesmos dados do app e funciona com o app aberto ou fechado. Propostas de card viram
rascunhos, que só você aprova, no app.

## Instalar no Claude Code

Gere o executável na raiz do repositório:

```powershell
cargo build --release --locked -p app
```

Ele fica em `target\release\rodolfo-second-brain-mcp.exe`. Abra o app ao menos uma vez antes, para os dados
existirem. Depois registre o servidor para todos os seus projetos, trocando o caminho:

```powershell
claude mcp add --transport stdio --scope user brain -- "<pasta>\rodolfo-second-brain-mcp.exe"
```

Sem `--space`, o escopo vem do repositório em que o Claude Code foi aberto, então esse registro único serve a todos.

Para fixar os espaços de um repositório, registre-o nele. As opções do servidor vêm depois do caminho:

```powershell
claude mcp add --transport stdio brain -- "<pasta>\rodolfo-second-brain-mcp.exe" --space ML --space RL
```

O equivalente em `.mcp.json`, na raiz do projeto:

```json
{
  "mcpServers": {
    "brain": {
      "command": "<pasta>\\rodolfo-second-brain-mcp.exe",
      "args": ["--space", "ML"]
    }
  }
}
```

Não versione um `.mcp.json` com caminhos da sua máquina. Confira a conexão com `claude mcp list` ou `/mcp`.

## O que a conexão alcança

O escopo é decidido na configuração, e nenhuma ferramenta o amplia.

1. Com `--space <nome ou identificador>`, repetível, valem só os espaços indicados.
2. Sem `--space`, valem os projetos ativos ligados ao repositório em que o servidor foi iniciado. Para ligar, abra o
   projeto no app e use **Ligar repositório** com a pasta. A raiz, as subpastas e os worktrees contam como o mesmo
   repositório; um submódulo ou outro repositório dentro da pasta, não. Quando o cliente informa a pasta do projeto
   em `CLAUDE_PROJECT_DIR`, ela vale no lugar do diretório atual.
3. Sem um nem outro, as operações são recusadas com a explicação de como configurar.

Quando há mais de um espaço (por exemplo, um repositório ligado a dois projetos), cada operação precisa do campo
`space`; a recusa lista os autorizados. A ligação com o repositório é lida quando o servidor inicia: depois de ligar
um repositório no app, reconecte o servidor (`/mcp`).

Ligações entre espaços ampliam só a busca: não autorizam listar, ler nem gravar no espaço ligado.

## Ferramentas

| Ferramenta | O que faz |
|---|---|
| `list_spaces` | Lista os espaços autorizados. |
| `list_notes`, `read_note` | Lista e lê notas. |
| `list_classes`, `read_class` | Lista as aulas de um estudo e lê uma aula: a nota e as marcações de livro ligadas a ela. |
| `create_note`, `update_tool_note` | Cria notas e altera só as criadas por ferramenta e nunca editadas por você. |
| `get_card_rules`, `find_similar_cards`, `propose_cards` | Orientações, cards parecidos e propostas. |
| `search_brain` | Busca por palavras e significado no que foi gravado, no espaço e nos ligados a ele, na ordem do app. |

Uma nota criada por aqui só entra na busca quando você a grava no app (projeto) ou faz o Sync (estudo).

Cada marcação de `read_class` traz livro, capítulo, trecho, nota e `source`, que serve de origem em `propose_cards`.
Datas vêm em UTC; aula de dia inteiro traz só a data. As ferramentas não criam, alteram nem desvinculam marcações.

A primeira busca por significado carrega o modelo no processador: levou cerca de 12 segundos e 2,5 GB de memória por
cliente na máquina de desenvolvimento. A memória é liberada depois de 5 minutos sem busca. Sem o modelo instalado, a
busca é só por palavras e a resposta diz o motivo.

`--home <pasta>` aponta para outra pasta de dados, e `--profile cards` oferece só as ferramentas de cards.

Referência do Claude Code: <https://code.claude.com/docs/en/mcp>
