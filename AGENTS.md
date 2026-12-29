# AGENTS.md: rodolfo-second-brain

App desktop só para Windows, de um único usuário, em Rust (Dioxus Desktop) com SQLite local. O contexto do produto está em `openspec/config.yaml`; as especificações, em `openspec/specs/`; o que está em andamento, em `openspec/changes/`.

## Arquitetura

1. Hexagonal com DDD. Contextos de domínio dependem só de `kernel`; `brain` também depende de `spaces`. `sync` e `backup` orquestram contextos. Só `app` conhece adaptadores. `crates/arch-tests` falha se isso mudar.
2. Domínio sem SQLite, UI, rede, sistema de arquivos, relógio ou provedor de LLM. Tudo entra por portas síncronas.
3. Todo conteúdo pertence a um espaço. Busca, grafo e cards nunca cruzam espaços sem ligação explícita, e a ligação não é transitiva. O filtro por espaço vem antes do ranking.
4. Nenhuma espera por rede ou LLM dentro de transação. Migrações publicadas não mudam.
5. `review_log` é imutável.

## Código

- TDD: teste que falha, implementação mínima, refatoração. Nunca enfraquecer um teste.
- Cada cenário de spec tem ao menos um teste com nome equivalente.
- Sem comentários explicativos. No máximo uma linha para uma invariante escondida.
- Versões exatas nas dependências. Licença nova só entra no `deny.toml` após análise.
- Não copiar código do Readest (AGPL).

## Portão

Toda tarefa só termina com estes comandos passando:

```
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
node scripts/check-test-leftovers.mjs
cargo deny check
```

O script roda `cargo test --locked` numa pasta temporária própria e falha se algum teste deixar pasta para trás.

## Dados e privacidade

- Nunca versionar tokens, bancos, notas pessoais, EPUBs ou modelos. Testes usam conteúdo sintético ou de domínio público.
- Logs identificam operação e id, nunca o texto do usuário.
- Credenciais só no cofre do Windows.

## Git

Commits só em nome do autor do repositório, sem coautoria nem menção a ferramentas de IA. Publicar e fazer push só a pedido.
