# Publicação do bot no Cloud Run

O [workflow do GitHub Actions](../.github/workflows/cloud-run.yml) testa os PRs e as mudanças que entram na `main`. Depois que uma alteração entra na `main` e os testes passam, ele envia uma imagem marcada com o SHA do commit ao Artifact Registry e atualiza o serviço Cloud Run. O Debian continua usando polling com outro bot do Telegram e banco de testes separado.

## Configuração inicial

1. No projeto Google Cloud, habilite Cloud Run, Artifact Registry, Secret Manager e as APIs de IAM Credentials e Security Token Service. Crie um repositório Docker no Artifact Registry e duas contas de serviço: uma para o deploy do GitHub e outra para executar o bot.
2. Configure [Workload Identity Federation](https://cloud.google.com/iam/docs/workload-identity-federation-with-deployment-pipelines#github-actions) para o GitHub. Restrinja o acesso a `luucas2030/somma-gastos` e `refs/heads/main`. Dê à conta de deploy acesso de escrita **ao repositório Docker**, `roles/run.admin` no projeto e `roles/iam.serviceAccountUser` na conta de execução. Conceda `roles/iam.workloadIdentityUser` à identidade federada na conta de deploy. O pipeline não usa arquivo de chave JSON.
3. Crie estes segredos no **Secret Manager**. Dê à conta de execução `roles/secretmanager.secretAccessor` nesses quatro segredos:

   | Segredo | Conteúdo |
   |---|---|
   | `somma-telegram-token` | Token do bot destinado ao Cloud Run. |
   | `somma-webhook-secret` | Valor aleatório exclusivo, de 32 a 256 caracteres; `openssl rand -hex 32` gera um valor compatível. |
   | `somma-telegram-owner` | ID numérico do dono autorizado no bot. |
   | `somma-database-url` | URL PostgreSQL do login dedicado com a função `somma_bot`. Para o pooler de sessão do Supabase, use a porta `5432`, TLS com verificação e o usuário no formato `<login>.<project-ref>`. |

4. No GitHub, em **Settings → Environments → production**, cadastre estas variáveis. O provedor é o nome completo `projects/.../locations/global/workloadIdentityPools/.../providers/...`:

   ```text
   GCP_PROJECT_ID
   GCP_REGION
   GCP_ARTIFACT_REPOSITORY
   GCP_WORKLOAD_IDENTITY_PROVIDER
   GCP_DEPLOY_SERVICE_ACCOUNT
   CLOUD_RUN_SERVICE
   CLOUD_RUN_RUNTIME_SERVICE_ACCOUNT
   ```

5. Depois do primeiro deploy, copie a URL base do Cloud Run. Para cadastrar o webhook, use o mesmo token e segredo do Cloud Run em um terminal autorizado, nas variáveis `TELOXIDE_TOKEN` e `TELEGRAM_WEBHOOK_SECRET`. Rode:

   ```sh
   cargo run --locked --bin gastos-bot -- register-webhook https://URL-DO-SERVICO
   ```

   O cadastro permanece válido entre novas revisões do mesmo serviço. Se hoje o token de produção estiver em polling no Debian, pare esse serviço antes de registrar o webhook. Para o Debian continuar recebendo mensagens de teste, configure um token de outro bot. Confirme o primeiro deploy enviando `/start` e registrando uma despesa fictícia no bot adequado.

O endpoint `/healthz` é público para a verificação HTTP. O endpoint do Telegram exige o segredo enviado no cabeçalho do webhook e responde depois que o processamento da mensagem termina. Configure o PostgreSQL e as credenciais de produção antes de usar o bot com dados reais; o pipeline só publica código e não carrega o seed do Supabase.
