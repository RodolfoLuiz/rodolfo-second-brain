# Seu próprio cliente OAuth do Google

O app não traz um cliente OAuth embutido. Para enviar o backup ao seu Google Drive ou ler a sua agenda, crie um
cliente no seu projeto do Google Cloud; o mesmo cliente serve às duas funções. Sem isso, o resto do app
funciona, inclusive o backup em uma pasta do computador.

Passos conferidos na documentação oficial do Google em 27/12/2026. As páginas não informavam a data da última
atualização, e os nomes dos menus podem mudar. O passo a passo foi revisto em 29/12/2026, a partir da tela de
**Credentials** de um projeto que já existia.

## O que o app pede

| Função | Escopo | O que permite |
| --- | --- | --- |
| Backup | `https://www.googleapis.com/auth/drive.file` | Ver e alterar apenas os arquivos que o próprio app criou no Drive. É classificado pelo Google como não sensível. |
| Agenda | `https://www.googleapis.com/auth/calendar.readonly` | Ver e baixar as agendas a que a conta tem acesso, sem alterar nada. Só é pedido quando você conecta a agenda. |

Nenhum outro escopo é necessário. Cada função pede a própria autorização: conectar a agenda não dá acesso ao
Drive, e o contrário também não.

## Passo a passo

Os links abrem direto a página certa. **Antes de cada passo, confira no alto da tela se o projeto selecionado é o do
app.**

1. **Crie um projeto só para o app**, mesmo que você já tenha outro: <https://console.cloud.google.com/projectcreate>.
   Use o nome `rodolfo-second-brain` e a conta que vai guardar o backup. A tela de autorização vale para o projeto
   inteiro, então um projeto à parte evita que mudanças ou uma revogação feitas aqui afetem outros programas.
2. **Selecione o projeto novo** no seletor ao lado de "Google Cloud".
3. **Ative as duas APIs**, com o botão **Enable** de cada página:
   - Drive: <https://console.cloud.google.com/apis/library/drive.googleapis.com>
   - Agenda: <https://console.cloud.google.com/apis/library/calendar-json.googleapis.com>
4. **Configure a tela de autorização**: <https://console.cloud.google.com/auth/overview>, botão **Get started**. No menu
   de **APIs & Services**, o caminho é **OAuth consent screen**.
   - **App Information**: o nome do app e o seu e-mail.
   - **Audience**: **External**.
   - **Contact Information**: o seu e-mail.
   - Aceite a política e clique em **Create**.

   Se o botão **Get started** não aparecer, o projeto já foi configurado: confira se é mesmo o projeto novo.
5. **Declare as permissões**: <https://console.cloud.google.com/auth/scopes>, **Add or remove scopes**. Marque
   `drive.file` e `calendar.readonly`, clique em **Update** e depois em **Save**.
6. **Publique**: <https://console.cloud.google.com/auth/audience>, **Publish app**, **Confirm**. Isso não divulga nada:
   só evita que a autorização expire em 7 dias. Não é preciso enviar o app para verificação.
7. **Crie o cliente**: <https://console.cloud.google.com/auth/clients>, **Create client**, tipo **Desktop app**, qualquer
   nome, **Create**. Em **APIs & Services > Credentials**, o mesmo se faz em **Create credentials > OAuth client ID**.
8. **Copie o client ID e o client secret** nessa hora: o segredo só é mostrado, ou baixado, no momento da criação. Se
   perder, crie outro segredo.
9. No app, abra **Configurações > Backup e restauração**, cole os dois valores e clique em **Salvar cliente**.
10. Clique em **Conectar ao Google** e aprove no navegador. Se aparecer o aviso de que o Google não verificou o app,
    confira se o nome é o do seu projeto e siga por **Advanced**.
11. Clique em **Enviar backup agora** para conferir.

O client secret fica no Cofre de Credenciais do Windows, assim como a autorização recebida. Eles não vão para o
banco, para os registros nem para o backup. Não os coloque em arquivos do repositório.

## Agenda das aulas

Com o cliente do passo a passo acima:

1. No app, abra **Configurações > Agenda do Google**, clique em **Conectar ao Google**, aprove no navegador e
   marque as agendas das aulas. Se o cliente ainda não foi salvo, a tela leva ao cadastro (o mesmo do backup).
2. Em cada estudo, abra **Aulas** e crie a regra pelo começo do título dos eventos.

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
7 dias**: o backup e a agenda param até você conectar de novo. Por isso o passo 6 publica o app.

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
