# Pendências

O que foi construído e ainda depende de uma ação sua para ser dado como verificado.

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
