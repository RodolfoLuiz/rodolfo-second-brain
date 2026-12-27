# 0003: modelo de embeddings local

Tarefa 6.5, 27/12/2026. **Nenhum modelo foi baixado.** O que depende dos pesos reais está como não medido.

## Decisão

- **Modelo:** BGE-M3 completo, `BAAI/bge-m3`, revisão `5617a9f61b028005a4858fdac845db406aefb181`, 1024 dimensões,
  licença MIT declarada no Hugging Face. Pooling CLS, até 1024 tokens por trecho.
- **Carga:** `fastembed` `=8.1.2` com `try_new_from_user_defined`, a partir de arquivos locais. A feature `hf-hub` fica
  desligada: a biblioteca não tem código para baixar modelos. O download é do app (`adapter-embeddings`).
- **Onde fica:** `<raiz do app>\models\BAAI--bge-m3-5617a9f6`, fora de `data`, e portanto fora do backup.
- **Download:** só depois da confirmação em Configurações, com tamanho, origem e licença. Pedaços de 8 MiB com
  `Range`; o que veio fica em `.part` e continua dali. Antes de começar, o app reserva o espaço que falta. Cada
  arquivo é conferido e, se não bater, apagado.
- **GPU:** tenta DirectML e, se o registro ou a execução falhar, usa a CPU.
- **Memória:** o modelo é carregado no primeiro cálculo e liberado ao fim de cada indexação.
- **Indexação (6.6):** os trechos são os do Sync (`excerpt-v1`), com título e caminho dos títulos. Os vetores são
  calculados em segundo plano, em lotes de 16; o modelo novo só passa a valer quando nenhum trecho falta.

## Arquivos fixados

Tamanhos e resumos vêm dos metadados públicos do Hugging Face.

| Arquivo | Bytes | Resumo |
|---|---:|---|
| `onnx/model.onnx` | 724923 | SHA-256 `f8425123…4435b` |
| `onnx/model.onnx_data` | 2266820608 | SHA-256 `1eebfb28…416b4` |
| `onnx/Constant_7_attr__value` | 65552 | blob Git (SHA-1) `3cdc05e5…169c8` |
| `tokenizer.json` | 17098108 | SHA-256 `21106b6d…0dd08` |
| `config.json` | 687 | blob Git (SHA-1) `e6eda1c7…7a7ad` |
| `special_tokens_map.json` | 964 | blob Git (SHA-1) `b1879d70…a9385` |
| `tokenizer_config.json` | 444 | blob Git (SHA-1) `dc69ac55…1789a` |

Os valores completos estão em `crates/adapter-embeddings/src/manifest.rs`. Para os quatro arquivos que o repositório
guarda no próprio Git, o Hugging Face **não publica SHA-256**; eles são conferidos pelo identificador do blob, preso à
mesma revisão. Total: 2284711286 bytes (2,12 GiB).

## ONNX Runtime

- **Origem:** o `ort-sys` `2.0.0-rc.15` baixa no build
  `https://cdn.pyke.io/0/pyke:ort-rs/ms@1.31.0/x86_64-pc-windows-msvc+directml.tar.lzma2` (32457673 bytes) para
  `%LOCALAPPDATA%\ort.pyke.io`.
- **Integridade:** o SHA-256 `f99aaef23f12986abb05924c944d8433521263ad756b462df762a5a982c98405` está fixado no
  `dist.tsv` do crate, protegido pela soma do `Cargo.lock`, e é conferido antes do uso. É um binário compilado por
  terceiros (pyke), não pela Microsoft.
- **Conteúdo:** `onnxruntime.lib` (ligado estaticamente) e `DirectML.dll` 1.15.4, assinada pela Microsoft.
- **Licenças:** ONNX Runtime é MIT. A `DirectML.dll` segue os "Microsoft Software License Terms" do DirectML
  ([texto](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4/License)): permite distribuir junto de
  aplicações de aprendizado de máquina para Windows e Xbox, e tem cláusula de coleta de dados. Não é software livre.
- **Telemetria:** o ambiente do ONNX Runtime é criado com `with_telemetry(false)`.

## O que precisa acompanhar o `.exe`

Os dois executáveis passam a importar, na abertura, `DirectML.dll`, `dxgi.dll`, `d3d12.dll`, `MSVCP140.dll` e
`MSVCP140_1.dll`.

- **Runtime do Visual C++ 2015-2022 (x64):** precisa estar instalado na máquina.
- **`DirectML.dll`:** nesta máquina vale a do Windows (1.15.6). O ONNX Runtime foi distribuído com a 1.15.4; em um
  Windows mais antigo, a do sistema pode ser velha demais. A distribuição deve levar a 1.15.4 ao lado dos `.exe`. O
  build ainda não a copia.

## Dependências

- Licenças liberadas só para o crate: `colored` (MPL-2.0), `xxhash-rust` (BSL-1.0) e `webpki-root-certs`
  (CDLA-Permissive-2.0, só no build).
- `RUSTSEC-2025-0057` (`fxhash` sem manutenção) ignorado com o motivo no `deny.toml`.
- A resolução baixou os crates `icu_*` de 2.4.0 para 2.3.0, exigência da árvore do `tokenizers`.

## Verificado

Com servidor local e arquivos sintéticos: download interrompido e retomado, servidor sem `Range`, arquivo corrompido,
arquivo estragado depois de instalado, falta de espaço (injetada), cancelamento e sem rede. Com um ONNX mínimo escrito
pelos testes, com pesos externos: inferência real pelo `fastembed`, na CPU e por DirectML nesta máquina, carga no
primeiro uso e liberação. A queda para a CPU sem GPU foi testada com o carregamento simulado.

## Não medido

- Tempo de download, de carga e de cálculo com o BGE-M3, na CPU e na GPU.
- Memória em uso com o modelo carregado. O `fastembed` recebe os arquivos em memória, então o pico da carga deve
  passar do tamanho dos pesos.
- Se o BGE-M3 real funciona com o DirectML desta máquina.
- Tempo para indexar o conteúdo sincronizado.

Comparar com a versão int8, o Qwen3, o EmbeddingGemma e o reranker fica para a 6.10.
