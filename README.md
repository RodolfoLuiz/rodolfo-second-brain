<div align="center">

# rodolfo-second-brain

**Ler, anotar, revisar e encontrar, no mesmo lugar e no seu computador.**

Leitor de EPUB, notas em Markdown, repetição espaçada e um brain local pesquisável, em um app desktop para Windows.

[![ci](https://github.com/RodolfoLuiz/rodolfo-second-brain/actions/workflows/ci.yml/badge.svg)](https://github.com/RodolfoLuiz/rodolfo-second-brain/actions/workflows/ci.yml)
![Rust 1.99.1](https://img.shields.io/badge/Rust-1.99.1-b7410e)
![Windows](https://img.shields.io/badge/Windows-11-0078d4)
[![MIT OR Apache-2.0](https://img.shields.io/badge/licen%C3%A7a-MIT%20OR%20Apache--2.0-blue)](#licença)

<img src="docs/imagens/leitor.png" alt="Leitor de EPUB com um trecho selecionado e a barra de cores, sublinhado e nota" width="820">

</div>

> **Em desenvolvimento.** As funções estão implementadas e testadas. Falta conferir com contas e dados reais, veja
> [`docs/pendencias.md`](docs/pendencias.md).

## O que faz

- **Leitura:** livros EPUB com marcações, sublinhados e notas no trecho. Cada livro volta de onde parou.
- **Notas:** Markdown com fórmulas, código, imagens, tags e ligações `[[assim]]`, organizadas por estudo ou projeto.
- **Revisão:** cards com [FSRS](https://github.com/open-spaced-repetition), que se ajusta à sua memória só quando há ganho comprovado.
- **Cards a partir das notas:** o Claude Code propõe rascunhos, e nada entra na revisão sem a sua aprovação.
- **Busca:** por palavras e por significado, também entre idiomas, sempre com a origem de cada resultado.
- **Projetos:** notas ligadas a repositórios Git, que o Claude Code consulta pelo [servidor MCP](docs/mcp.md).
- **Aulas:** a nota de cada aula nasce da sua Google Agenda, que o app só lê.
- **Backup:** em uma pasta ou no Google Drive, conferido antes de restaurar.

<table>
<tr>
<td width="50%"><img src="docs/imagens/nota.png" alt="Nota com fórmula, tabela e código"></td>
<td width="50%"><img src="docs/imagens/busca.png" alt="Resultados da busca com a nota de origem"></td>
</tr>
<tr>
<td align="center">Notas com fórmulas, tabelas e código</td>
<td align="center">Busca com a origem de cada resultado</td>
</tr>
</table>

## Privacidade

- Notas, livros, cards e histórico ficam em um banco SQLite no seu computador.
- O modelo de busca (BGE-M3) roda localmente. Ele é baixado uma vez, depois de você confirmar.
- Para gerar cards, o texto das notas é enviado ao Claude pelo Claude Code, com prévia e confirmação.
- O Google é opcional, e as credenciais ficam no cofre do Windows.
- Um estudo só enxerga outro se você ligar os dois.

## Como rodar

Você precisa do Windows 11, do [Rust](https://rustup.rs) e das Build Tools do Visual Studio com C++.

```powershell
git clone https://github.com/RodolfoLuiz/rodolfo-second-brain
cd rodolfo-second-brain
cargo run --release --locked -p app --bin rodolfo-second-brain
```

Para experimentar sem tocar nos seus dados, use uma pasta à parte:

```powershell
cargo run --release --locked -p app --bin rodolfo-second-brain -- --home C:\caminho\de\teste
```

Guias: [Google Drive e Agenda](docs/google.md) · [Claude Code por MCP](docs/mcp.md)

## Como é por dentro

Arquitetura hexagonal com DDD. O domínio não conhece banco, tela, rede nem relógio, e um teste falha se alguma
dependência furar essa regra.

```mermaid
flowchart LR
    T[Tela<br>Dioxus Desktop] --> D
    M[Servidor MCP] --> D
    subgraph D[Domínio]
        direction TB
        N[notas · leitura · cards<br>brain · projetos · aulas] --> E[espaços]
    end
    D --> P{{portas}}
    P --> A[SQLite · EPUB · FSRS<br>embeddings · Claude Code · Google]
```

| Pasta | Conteúdo |
|---|---|
| `crates/` | Workspace Rust: domínio, adaptadores, entradas e app |
| `web/` | Leitor e editor em JavaScript |
| `docs/` | Guias, pendências e [decisões](docs/decisoes) |
| `openspec/` | Especificação, design e tarefas |
| `scripts/` | Verificações do repositório |

## Desenvolvimento

```powershell
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
node scripts/check-test-leftovers.mjs
cargo deny --locked check
node scripts/check-scenarios.mjs
```

O terceiro comando roda todos os testes e falha se algum deixar arquivos para trás. O último confere se cada cenário da
especificação tem um teste. As regras do projeto estão em [`AGENTS.md`](AGENTS.md).

## Licença

[MIT](LICENSE-MIT) ou [Apache 2.0](LICENSE-APACHE), à sua escolha. O leitor usa o
[foliate-js](https://github.com/johnfactotum/foliate-js); as licenças de terceiros da parte web estão em
[`web/dist/THIRD_PARTY_LICENSES.txt`](web/dist/THIRD_PARTY_LICENSES.txt).
