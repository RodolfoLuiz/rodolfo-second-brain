# Pendências

O que foi construído e ainda depende de uma ação sua para ser dado como verificado.

A lista oficial de tarefas é `openspec/changes/real-use-validation/tasks.md`: o que falta está com `- [ ]`. Os números abaixo são os da change original, `our-app`, já arquivada.

| Tarefa | O que falta | Onde está o passo a passo |
|---|---|---|
| 4.6 | Backup com uma conta real do Google | nesta página |
| 8.3 | Aulas com a agenda real do Google | nesta página |
| 6.10 | 60 perguntas reais para avaliar a busca | nesta página |
| 10.3 | Revisar o `AGENTS.md` dos estudos e trocar o Anki no plano | `tasks.md` |
| 10.4 | Uma aula real com a skill nova | `tasks.md` |
| 10.5 | Duas semanas de uso, todos os testes e uma restauração | `tasks.md` |
| 10.7 | Limpeza final do que os agentes geraram | `tasks.md` |

## 4.6: backup com uma conta real do Google

**O que falta.** Tudo o que envolve o Google foi testado só contra um servidor falso. Falta enviar um backup para o
Drive de uma conta real, restaurá-lo em um perfil limpo e comparar. Falta também conferir o diálogo de escolha de
pasta, que os testes não acionam.

**Passo a passo.**

1. Crie o seu cliente OAuth seguindo `docs/google.md`.
2. Abra o app, vá em **Configurações > Backup e restauração**, salve o cliente e conecte a conta.
3. Clique em **Enviar backup agora** e espere "Backup concluído".
4. Feche o app. Abra um perfil limpo, sem tocar nos seus dados:
   `rodolfo-second-brain.exe --home <pasta vazia>`
5. No perfil limpo, salve o mesmo cliente, conecte a mesma conta, clique em **Ver backups do Drive**, depois em
   **Restaurar…** e confirme. O app fecha e abre de novo.
6. No app reaberto, conecte de novo quando ele pedir.

**Como conferir.**

- A tela de confirmação mostra a mesma quantidade de estudos, notas, livros, marcações, cards e revisões do seu app.
- No perfil limpo, abra uma nota com imagem, um livro com marcações e um estudo com cards: tudo deve estar lá.
- No Google Drive aparece a pasta criada pelo app; em <https://myaccount.google.com/connections> aparece o seu
  cliente.
- O backup diário: deixe o app aberto e conectado mais de 24 horas depois do último envio; a data do último backup
  concluído muda sozinha.
- **Escolher pasta…** abre o diálogo do Windows e preenche o campo com a pasta escolhida.

## Modelo de busca por significado na sua pasta de dados

**O que falta.** A tarefa 6.5 está concluída; esta é uma conferência com os seus dados. O BGE-M3 real já foi baixado para uma pasta de teste, carregou e teve tempos e memória medidos. Falta
baixá-lo pela tela do app, na sua pasta de dados, e conferir a retomada de um download interrompido.

**Passo a passo.**

1. Abra o app, vá em **Configurações > Busca por significado** e clique em **Baixar modelo…**.
2. Confira tamanho, origem e licença, e clique em **Baixar agora** (2,12 GB).
3. No meio do download, feche o app, abra de novo e baixe outra vez.
4. Espere "O modelo BGE-M3 está instalado".
5. Ao fim do download o app indexa o que já foi sincronizado; a tela mostra "Indexando o conteúdo sincronizado…".

**Como conferir.**

- No passo 3 o progresso continua de onde parou, e não do zero.
- Em `%LOCALAPPDATA%\rodolfo-second-brain\models` ficam os sete arquivos, sem nenhum `.part`.
- As medições na placa de vídeo e na CPU estão em `docs/decisoes/0003-embeddings.md`.

## 6.7: busca por significado com o seu conteúdo

**O que falta.** "Outra formulação" e "Idiomas diferentes" de `brain-search` foram verificados uma vez com o BGE-M3
real e sete notas sintéticas, por um teste que fica desligado por padrão. A nota em inglês sobre overfitting ficou em
primeiro pelo significado, mas em quinto na lista combinada: a busca por palavras aceita qualquer palavra da pergunta,
inclusive "de" e "que". Falta ver com o seu conteúdo e, na avaliação (6.9), decidir se palavras muito comuns saem da
pergunta.

**Passo a passo.**

1. Para repetir o teste: `BRAIN_TEST_MODEL_FOLDER=<pasta com BAAI--bge-m3-5617a9f6> cargo test -p app --test search
   -- --include-ignored --nocapture`.
2. No app, com o modelo instalado, grave na busca algumas notas suas em português, inglês e francês
   (**Gerar cards > Gravar só na busca** ou um Sync completo).
3. Em **Busca**, pergunte com palavras diferentes das usadas nas notas e em outro idioma.

**Como conferir.**

- A nota certa aparece entre os primeiros resultados; anote as perguntas em que não aparece, para a avaliação.

## 6.10: perguntas reais para avaliar a busca

**O que falta.** A avaliação está pronta, mas só foi exercitada com perguntas sintéticas. Faltam as suas: ao menos 60,
com 15 ou mais em cada idioma (português, inglês e francês). Sem elas nenhum recurso novo de busca é ligado.

**Como cadastrar.**

1. Grave na busca o que você quer avaliar (**Gerar cards > Gravar só na busca** ou um Sync completo).
2. Em **Busca**, clique em **Avaliação da busca**. A última pergunta feita na busca já vem preenchida.
3. Escreva a pergunta como você a faria, escolha o idioma e o estudo.
4. Marque a resposta certa (uma ou mais notas ou trechos) na lista, que mostra tudo o que há no estudo e nos ligados a
   ele. Escolha pelo conteúdo, mesmo que a busca não a encontre: marcar só o que ela já acha torna a medida viciada.
5. Clique em **Guardar pergunta**.

As perguntas ficam no banco do app, entram no backup e não vão para o log nem para o repositório.

**Como conferir.** Em **Comparar duas configurações**, clique em **Avaliar**. A tela diz, item por item, se a segunda
configuração cumpre a regra para substituir a primeira: 60 perguntas, 15 por idioma, ganho de nDCG@10 com o intervalo
de 95% acima de zero e p95 abaixo de 1,5 s. Cada execução fica guardada com a data, para comparar antes e depois de
mudar o conteúdo ou o modelo. Só os resultados agregados, sem conteúdo pessoal, vão para
`docs/decisoes/0004-busca.md`.

### Limiar de cards parecidos no sentido

**O que falta.** Dois cards são sinalizados como parecidos quando o cosseno das perguntas, pelo BGE-M3, chega a 0,83.
O valor é provisório e precisa ser calibrado com cards reais: nas medições com pares sintéticos, ele não separa
paráfrases de perguntas diferentes.

| Par de perguntas | Mesma resposta? | Cosseno |
|---|---|---|
| Qual a capital da França? / Que cidade é a capital francesa? | sim | 0,970 |
| Para que serve a regularização L2? / Para que serve a regularização L1? | não | 0,877 |
| O que é a descida do gradiente? / Como funciona o gradient descent? | sim | 0,840 |
| O que é overfitting? / O que é underfitting? | não | 0,822 |
| Para que serve a regularização L2? / Qual o objetivo da penalização L2? | sim | 0,806 |
| O que é a descida do gradiente? / O que é a descida do gradiente estocástica? | não | 0,806 |
| What does the learning rate control? / Qual é o papel da taxa de aprendizado? | sim | 0,753 |
| Qual a capital da França? / Qual a capital da Itália? | não | 0,704 |
| O que é overfitting? / Quando dizemos que um modelo sofre sobreajuste? | sim | 0,681 |
| O que é a descida do gradiente? / Explique o método do gradiente descendente. | sim | 0,660 |
| O que o SARSA atualiza? / O que o Q-learning atualiza? | não | 0,580 |
| O que é precisão em classificação? / O que é revocação em classificação? | não | 0,567 |
| O que é a descida do gradiente? / Qual a capital da França? | não | 0,274 |

**Como conferir.** Aprove alguns cards, gere outros sobre o mesmo conteúdo e anote os avisos "Muito parecido com" que
estiverem errados e os que faltarem.

## 8.3: aulas com a agenda real do Google

**O que falta.** A agenda foi testada só contra um servidor falso. Falta conferir com uma conta real, sobretudo o
que depende do comportamento do Google: a leitura incremental depois de uma leitura com janela, a resposta à
consulta de um evento excluído, e os eventos de dia inteiro e recorrentes.

**Passo a passo.**

1. Siga a parte "Agenda das aulas" de `docs/google.md` e conecte a conta.
2. Marque a agenda das aulas e crie, em um estudo, a regra pelo começo do título.
3. Crie uma nota a partir de uma aula.
4. Na agenda do Google (no navegador, não no app): remarque essa aula para outro dia, exclua outra ocorrência de
   uma aula recorrente e crie um evento de dia inteiro que a regra pegue.
5. Volte ao app, abra **Aulas** e clique em **Atualizar agora**.
6. Remarque a aula com nota para mais de 90 dias à frente e atualize de novo.

**Como conferir.**

- A lista mostra só os eventos que a regra pega, com data e hora iguais às da agenda; o de dia inteiro aparece no
  dia certo.
- A aula remarcada mostra o novo horário e **Abrir nota** abre a mesma nota.
- A ocorrência excluída some; se ela tinha nota, aparece como "removida da agenda" e a nota continua.
- Na agenda do Google nada foi criado nem alterado pelo app.
- **Desconectar** tira o acesso em <https://myaccount.google.com/connections> (confira se o backup continuou
  conectado) e as aulas e notas continuam no app.

## 7.4: o servidor MCP no Claude Code

**O que falta.** O escopo pelo repositório foi testado com o binário real e um cliente de teste. Falta conferir com o
Claude Code, sobretudo em que pasta ele inicia o servidor registrado para todos os projetos.

**Passo a passo.**

1. No app, abra um projeto e ligue a pasta de um repositório seu.
2. Registre o servidor como em `docs/mcp.md`, sem `--space`.
3. Abra o Claude Code em uma subpasta desse repositório e peça para listar os espaços do brain.

**Como conferir.**

- `/mcp` mostra o servidor conectado e a lista traz só o projeto ligado.
- Em uma pasta sem repositório ligado, a resposta explica como configurar.
