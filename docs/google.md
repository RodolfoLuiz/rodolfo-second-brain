# Seu próprio cliente OAuth do Google

O app não traz um cliente OAuth embutido. Para enviar o backup ao seu Google Drive, crie um cliente no seu
projeto do Google Cloud. Sem isso, o resto do app funciona, inclusive o backup em uma pasta do computador.

Passos conferidos na documentação oficial do Google em 27/12/2026. As páginas não informavam a data da última
atualização, e os nomes dos menus podem mudar.

## O que o app pede

| Função | Escopo | O que permite |
| --- | --- | --- |
| Backup | `https://www.googleapis.com/auth/drive.file` | Ver e alterar apenas os arquivos que o próprio app criou no Drive. É classificado pelo Google como não sensível. |
| Agenda (ainda não está no app) | `https://www.googleapis.com/auth/calendar.readonly` | Ler a agenda. Só será pedido quando essa função for ativada. |

Nenhum outro escopo é necessário.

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

## Publicar ou deixar em teste

Com o app em **Testing**, só entram as contas cadastradas em **Audience > Test users**, e a autorização **expira em
7 dias**: o backup para até você conectar de novo. Por isso o passo 5 publica o app.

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
- <https://support.google.com/cloud/answer/15549945>
- <https://support.google.com/cloud/answer/15549257>
