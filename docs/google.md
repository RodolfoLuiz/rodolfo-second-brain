# Seu próprio cliente OAuth do Google

O app não traz um cliente OAuth embutido. Para enviar o backup ao seu Google Drive ou ler a sua agenda, crie um
cliente no seu projeto do Google Cloud; o mesmo cliente serve às duas funções. Sem isso, o resto do app
funciona, inclusive o backup em uma pasta do computador.

Passos conferidos na documentação oficial do Google em 27/12/2026. As páginas não informavam a data da última
atualização, e os nomes dos menus podem mudar.

## O que o app pede

| Função | Escopo | O que permite |
| --- | --- | --- |
| Backup | `https://www.googleapis.com/auth/drive.file` | Ver e alterar apenas os arquivos que o próprio app criou no Drive. É classificado pelo Google como não sensível. |
| Agenda | `https://www.googleapis.com/auth/calendar.readonly` | Ver e baixar as agendas a que a conta tem acesso, sem alterar nada. Só é pedido quando você conecta a agenda. |

Nenhum outro escopo é necessário. Cada função pede a própria autorização: conectar a agenda não dá acesso ao
Drive, e o contrário também não.

## Passo a passo

1. Entre em <https://console.cloud.google.com/> com a conta que vai guardar o backup e crie um projeto.
2. Na biblioteca de APIs (**APIs & Services > Library**), ative a **Google Drive API**.
3. Abra **Menu > Google Auth platform > Branding** e clique em **Get Started**:
   - **App Information**: um nome para o app e o e-mail de suporte.
   - **Audience**: **External**.
   - **Contact Information**: o e-mail para avisos do projeto.
   - Aceite a política de dados de usuário e clique em **Create**.
4. Em **Data Access**, clique em **Add or Remove Scopes**, marque o escopo `drive.file` da tabela acima e salve.
5. Em **Audience**, clique em **Publish app** para passar o app para **In production** (veja a seção seguinte).
6. Em **Clients**, clique em **Create client**, escolha o tipo **Desktop app**, dê um nome e clique em **Create**.
7. Copie o **client ID** e o **client secret** na hora: o segredo só é mostrado, ou baixado, no momento da criação.
   Se perder, crie outro segredo ou outro cliente.
8. No app, abra **Configurações > Backup e restauração**, cole os dois valores e clique em **Salvar cliente**.
9. Clique em **Conectar ao Google**, aprove no navegador que abrir e volte ao app.
10. Clique em **Enviar backup agora** para conferir.

O client secret fica no Cofre de Credenciais do Windows, assim como a autorização recebida. Eles não vão para o
banco, para os registros nem para o backup. Não os coloque em arquivos do repositório.

## Agenda das aulas

Com o cliente do passo a passo acima:

1. No mesmo projeto, em **APIs & Services > Library**, ative a **Google Calendar API**.
2. Em **Google Auth platform > Data Access**, clique em **Add or Remove Scopes**, marque também
   `calendar.readonly` e salve.
3. No app, abra **Configurações > Agenda do Google**, clique em **Conectar ao Google**, aprove no navegador e
   marque as agendas das aulas. Se o cliente ainda não foi salvo, a tela leva ao cadastro (o mesmo do backup).
4. Em cada estudo, abra **Aulas** e crie a regra pelo começo do título dos eventos.

A página de escopos da Calendar API não diz em que categoria o `calendar.readonly` cai; a tela **Data Access**
mostra. Se ele aparecer como sensível, um app publicado e não verificado exibe um aviso na aprovação e fica
limitado a 100 usuários, o que não impede o uso pessoal.

O app só faz leituras. De cada evento guarda o identificador, o título e o horário, além do identificador das
agendas escolhidas (o da agenda principal é o próprio e-mail da conta). Descrição, participantes e local não são
pedidos ao Google. Esses dados entram no backup; a autorização não.

A agenda é lida ao conectar, ao mudar a escolha, em **Atualizar agora** e a cada 30 minutos com o app aberto, na
janela de 30 dias atrás a 90 dias à frente.

## Publicar ou deixar em teste

Com o app em **Testing**, só entram as contas cadastradas em **Audience > Test users**, e a autorização **expira em
7 dias**: o backup e a agenda param até você conectar de novo. Por isso o passo 5 publica o app.

Publicado, o Google pode avisar que o app não foi verificado quando ele pede escopos sensíveis ou restritos, e
apps não verificados nessa situação têm limite de 100 usuários. O `drive.file` não é sensível.

A autorização também deixa de valer se você revogar o acesso, se ficar seis meses sem uso ou se a conta atingir o
limite de autorizações por cliente. Nesses casos o app mostra que é preciso reconectar.

## Desconectar

**Desconectar** apaga a autorização deste computador e pede ao Google para revogá-la. Se o app avisar que a
revogação não foi confirmada, remova o acesso em <https://myaccount.google.com/connections>.

## Fontes

- <https://developers.google.com/identity/protocols/oauth2/native-app>
- <https://developers.google.com/identity/protocols/oauth2>
- <https://developers.google.com/workspace/guides/configure-oauth-consent>
- <https://developers.google.com/workspace/drive/api/guides/api-specific-auth>
- <https://developers.google.com/workspace/calendar/api/auth>
- <https://developers.google.com/workspace/calendar/api/v3/reference/events/list>
- <https://developers.google.com/workspace/calendar/api/guides/sync>
- <https://developers.google.com/workspace/calendar/api/guides/errors>
- <https://developers.google.com/workspace/calendar/api/guides/quota>
- <https://support.google.com/cloud/answer/15549945>
- <https://support.google.com/cloud/answer/15549257>
