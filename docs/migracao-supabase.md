# Migração do bot para o Supabase Somma

O bot em Rust aceita `GASTOS_DATABASE_URL` para usar PostgreSQL. Sem essa variável, usa `GASTOS_DB` (SQLite). Se a URL estiver configurada e a conexão falhar, o bot falha na inicialização para evitar gravações em dois bancos. A URL de importação é separada (`GASTOS_IMPORT_DATABASE_URL`) e só é necessária durante a migração.

A [migração SQL](../supabase/migrations/20261222002724_somma_private_postgres.sql) cria o esquema privado `somma`, com as tabelas do Telegram e a estrutura financeira da Fase 1. `expenses` e `test_access` mantêm seus IDs e estados; despesas antigas não são convertidas em pagamentos. A cópia também preserva registros da Fase 1, se existirem no SQLite. O fluxo atual do Telegram usa `expenses` e `test_access`; a API interna de gravação financeira M1.02 continua disponível em SQLite.

Com `GASTOS_DATABASE_URL` configurada, o polling grava mensagens, edições e cliques de conversas privadas autorizadas em `somma.telegram_inbox`, antes de confirmar o recebimento ao Telegram. Reenvios da mesma atualização não criam uma segunda linha. Fotos, áudios e documentos ficam registrados com os metadados entregues pelo Telegram; os arquivos não são baixados. Argumentos de `/start` são ocultados. Uma edição é registrada para consulta, sem alterar automaticamente uma despesa. O fluxo SQLite continua disponível para os testes locais e não grava nessa caixa de entrada.

Para conferir a captação no SQL Editor do Supabase:

```sql
SELECT kind, count(*) FROM somma.telegram_inbox GROUP BY kind ORDER BY kind;
```

## Prévia e implantação

1. Confirme o projeto de destino com `supabase db push --dry-run --remote --yes`. Depois da aprovação, `supabase db push --remote --yes` aplica a migração. Não é necessário publicar ajustes de Auth, Storage ou Functions para usar o PostgreSQL.
2. Prepare no Debian o executável da branch com `cargo build --release --locked --bin gastos-bot`. Use a conexão direta se o servidor tiver IPv6, ou o pooler **Session** na porta 5432 para IPv4. Use TLS com validação de certificado e hostname. Se precisar da CA fornecida pelo Supabase, acrescente `sslrootcert` à URL com o caminho do certificado no Debian. Chaves da API não autenticam uma conexão PostgreSQL.
3. Use um login dedicado para o bot e conceda `GRANT somma_bot TO <login_do_bot>`. O grupo `somma_bot` só pode consultar/inserir nas tabelas do Telegram, alterar os campos de estado e de acesso necessários e usar a sequência de despesas. A senha do importador, que tem direitos de escrita e alteração no esquema, fica em ambiente separado e não deve entrar no serviço permanente.
4. Para a virada, pare `gastos-bot.service` antes de gerar o backup final. Use `.backup` do SQLite para levar junto transações confirmadas em WAL. Em diretório privado, mantenha uma cópia do executável anterior e do backup; confira se o arquivo restaurado abre e passa em `PRAGMA integrity_check`.
5. Execute os comandos abaixo usando o novo binário, com `GASTOS_IMPORT_DATABASE_URL` já definido por um canal privado. A simulação carrega e compara os dados em uma transação que é revertida. A aplicação só confirma a transação depois de comparar todo o conteúdo. Em caso de erro, nenhuma tabela fica parcialmente importada. Repetir a operação com o mesmo backup é seguro até o destino receber novas gravações; um destino divergente é recusado.

   ```sh
   ./target/release/gastos-bot import-sqlite /caminho/privado/backup.sqlite3 --dry-run
   ./target/release/gastos-bot import-sqlite /caminho/privado/backup.sqlite3 --apply
   ```

6. Instale o binário e configure `GASTOS_DATABASE_URL` com a URL do login dedicado em `/etc/gastos-bot.env` (permissões `0600`), preservando as configurações do Telegram. Inicie o serviço e confira o log e um relatório já conhecido no Telegram. Os dados também podem ser inspecionados pelo SQL Editor do Supabase, por exemplo com `SELECT status, count(*) FROM somma.expenses GROUP BY status;`.

Se for preciso voltar antes de surgirem novas gravações no PostgreSQL, pare o serviço e use novamente o SQLite preservado. Depois de novas gravações, preserve ambos os bancos e reconcilie as mudanças antes de voltar, para não perder lançamentos.
