mod access;
mod bot;
mod webhook;

use anyhow::{Context, Result};
use gastos_bot::{report, sqlite_import, store};
use std::{env, path::PathBuf};
use teloxide::prelude::*;

#[tokio::main]
async fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let command = args.next();
    if command.as_deref() == Some(std::ffi::OsStr::new("import-sqlite")) {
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
    let bot = Bot::new(token);
    if command.as_deref() == Some(std::ffi::OsStr::new("register-webhook")) {
        let origin = args
            .next()
            .context("Informe a URL HTTPS do serviço Cloud Run")?;
        anyhow::ensure!(
            args.next().is_none(),
            "Argumentos excedentes para register-webhook"
        );
        return webhook::register(bot, origin.to_str().context("URL inválida")?).await;
    }
    anyhow::ensure!(command.is_none(), "Comando desconhecido");
    let mode = env::var("GASTOS_TELEGRAM_MODE").unwrap_or_else(|_| "polling".into());
    anyhow::ensure!(
        matches!(mode.as_str(), "polling" | "webhook"),
        "Modo Telegram inválido"
    );
    let owner: u64 = env::var("GASTOS_USER_ID")
        .context("Defina GASTOS_USER_ID")?
        .parse()
        .context("GASTOS_USER_ID deve ser um ID numérico do Telegram")?;
    anyhow::ensure!(owner > 0, "GASTOS_USER_ID deve ser positivo");
    let access = access::Access::from_env(UserId(owner))?;
    let store = match env::var("GASTOS_DATABASE_URL") {
        Ok(url) => store::Store::open_postgres(&url).await?,
        Err(env::VarError::NotPresent) if mode == "webhook" => {
            anyhow::bail!("Defina GASTOS_DATABASE_URL para o modo webhook");
        }
        Err(env::VarError::NotPresent) => {
            let path = env::var_os("GASTOS_DB")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("data/gastos.sqlite3"));
            store::Store::open(path)?
        }
        Err(error) => return Err(error).context("GASTOS_DATABASE_URL inválida"),
    };
    if mode == "webhook" {
        return webhook::serve(bot, access, store).await;
    }
    bot.get_me()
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
