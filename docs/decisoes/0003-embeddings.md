# 0003: modelo de embeddings local

Tarefa 6.5, 27/12/2026. Modelo baixado e medido no mesmo dia, com a autorização do usuário.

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

## Medido com o modelo real

Máquina: Ryzen 5 3600 (6 núcleos), 32 GB de RAM, RTX 2060 de 6 GB. Build de release, com o mesmo código do app.
Download de 2,12 GB pelo `ModelStore`: cerca de 4 minutos, com os sete arquivos conferidos.

| | GPU (DirectML) | CPU |
|---|---:|---:|
| Carga e primeiro cálculo | 6,1 s | 6,3 s |
| Pergunta curta, mediana | 116 ms | 69 ms |
| 100 trechos de cerca de 400 tokens | 7,3 s | 55,8 s |
| Pico de RAM física na carga | 5,3 GB | 5,2 GB |
| Memória privada em uso, depois da carga | 2,9 GB | 2,6 GB |
| Memória de vídeo a mais | 2,5 GB | nenhuma |
| Memória privada depois de `release` | 0,3 GB | menos de 0,1 GB |

A coluna da CPU foi medida com a máquina livre (3% de uso por outros programas) em 27/12/2026. A da GPU é de uma rodada
anterior, então a diferença na pergunta curta não serve de comparação fina entre as duas. Com a máquina ocupada, a carga
pela GPU levou 17 s.

Amostra de cinco frases, só para ver se o significado atravessa idiomas: “como evitar que o modelo decore os dados de
treino?” ficou com 0,575 para a frase em inglês sobre overfitting e 0,568 para a francesa sobre surapprentissage, contra
0,39 ou menos para as outras três. A qualidade da busca é avaliada na 6.10.

**Defeito que só o modelo real mostrou:** o `tokenizer.json` do BGE-M3 usa expressão regular no normalizador, e o
`fastembed` sem a feature `fancy-regex` se recusa a carregá-lo.

Comparar com a versão int8, o Qwen3, o EmbeddingGemma e o reranker fica para a 6.10.
