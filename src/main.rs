mod access;
mod bot;
mod telegram_inbox;

use anyhow::{Context, Result};
use gastos_bot::{report, sqlite_import, store};
use std::{env, path::PathBuf};
use teloxide::prelude::*;

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    if args.next().as_deref() == Some(std::ffi::OsStr::new("import-sqlite")) {
        let path = PathBuf::from(args.next().context("Informe o caminho do backup SQLite")?);
        let apply = match args.next().as_deref().and_then(|arg| arg.to_str()) {
            Some("--apply") => true,
            Some("--dry-run") => false,
            _ => anyhow::bail!("Use import-sqlite CAMINHO --dry-run ou --apply"),
        };
        anyhow::ensure!(
            args.next().is_none(),
            "Argumentos excedentes para import-sqlite"
        );
        let url = env::var("GASTOS_IMPORT_DATABASE_URL")
            .context("Defina GASTOS_IMPORT_DATABASE_URL para a importação")?;
        return sqlite_import::run(&path, &url, apply).await;
    }
    let token = env::var("TELOXIDE_TOKEN").context("Defina TELOXIDE_TOKEN")?;
    let owner: u64 = env::var("GASTOS_USER_ID")
        .context("Defina GASTOS_USER_ID")?
        .parse()
        .context("GASTOS_USER_ID deve ser um ID numérico do Telegram")?;
    anyhow::ensure!(owner > 0, "GASTOS_USER_ID deve ser positivo");
    let access = access::Access::from_env(UserId(owner))?;
    let (store, postgres) = match env::var("GASTOS_DATABASE_URL") {
        Ok(url) => (store::Store::open_postgres(&url).await?, true),
        Err(env::VarError::NotPresent)
            if env::var_os("GASTOS_REQUIRE_POSTGRES").is_some_and(|value| value == "1") =>
        {
            anyhow::bail!("Defina GASTOS_DATABASE_URL para iniciar o serviço do Debian");
        }
        Err(env::VarError::NotPresent) => {
            let path = env::var_os("GASTOS_DB")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data/gastos.sqlite3"));
            (store::Store::open(path)?, false)
        }
        Err(error) => return Err(error).context("GASTOS_DATABASE_URL inválida"),
    };
    let bot = Bot::new(token);
    let me = bot
        .get_me()
        .await
        .context("Não foi possível autenticar o bot no Telegram")?;
    let webhook = bot
        .get_webhook_info()
        .await
        .context("Não foi possível consultar o webhook")?;
    anyhow::ensure!(
        webhook.url.is_none(),
        "O bot já tem um webhook ativo. Remova-o antes de iniciar o long polling."
    );
    if postgres {
        return telegram_inbox::poll(bot, me.id, access, store).await;
    }

    let handler = dptree::entry()
        .branch(Update::filter_message().endpoint(bot::message))
        .branch(Update::filter_callback_query().endpoint(bot::callback));
    Dispatcher::builder(bot, handler)
        .dependencies(dptree::deps![store, access])
        .enable_ctrlc_handler()
        .build()
        .dispatch()
        .await;
    Ok(())
}
