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

## 6.5: modelo de busca por significado real

**O que falta.** Nenhum modelo foi baixado. O download e o cálculo foram testados só com um servidor local e um modelo
mínimo. Falta baixar o BGE-M3, confirmar que ele carrega e medir tempos e memória.

**Passo a passo.**

1. Abra o app, vá em **Configurações > Busca por significado** e clique em **Baixar modelo…**.
2. Confira tamanho, origem e licença, e clique em **Baixar agora** (2,12 GB).
3. No meio do download, feche o app, abra de novo e baixe outra vez.
4. Espere "O modelo BGE-M3 está instalado".
5. Ao fim do download o app indexa o que já foi sincronizado; a tela mostra "Indexando o conteúdo sincronizado…".

**Como conferir.**

- No passo 3 o progresso continua de onde parou, e não do zero.
- Em `%LOCALAPPDATA%\rodolfo-second-brain\models` ficam os sete arquivos, sem nenhum `.part`.
- Anote em `docs/decisoes/0003-embeddings.md`, na CPU e na GPU: tempo da primeira carga, tempo de indexar
  100 trechos e o pico de memória no Gerenciador de Tarefas.
