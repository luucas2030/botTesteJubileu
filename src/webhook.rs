use crate::{access::Access, bot, store::Store};
use anyhow::{Context, Result, ensure};
use axum::{
    Json, Router,
    extract::{FromRequest, Request, State},
    http::StatusCode,
    routing::{get, post},
};
use std::{env, net::Ipv4Addr, sync::Arc};
use subtle::ConstantTimeEq;
use teloxide::{
    payloads::SetWebhookSetters,
    prelude::*,
    types::{AllowedUpdate, UpdateKind},
};
use tokio::{net::TcpListener, signal};
use url::Url;

const PATH: &str = "/telegram/webhook";
const SECRET_HEADER: &str = "x-telegram-bot-api-secret-token";

#[derive(Clone)]
struct Webhook {
    bot: Bot,
    access: Access,
    store: Store,
    secret: Arc<str>,
}

pub async fn serve(bot: Bot, access: Access, store: Store) -> Result<()> {
    let app = router(Webhook {
        bot,
        access,
        store,
        secret: secret()?.into(),
    });
    let port: u16 = env::var("PORT")
        .unwrap_or_else(|_| "8080".into())
        .parse()
        .context("PORT inválida")?;
    let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, port)).await?;
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

pub async fn register(bot: Bot, origin: &str) -> Result<()> {
    let mut url = Url::parse(origin).context("URL do serviço inválida")?;
    ensure!(
        url.scheme() == "https"
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && url.path() == "/"
            && url.query().is_none()
            && url.fragment().is_none(),
        "Informe apenas a URL HTTPS base do serviço"
    );
    url.set_path(PATH);
    bot.set_webhook(url)
        .secret_token(secret()?)
        .allowed_updates([AllowedUpdate::Message, AllowedUpdate::CallbackQuery])
        .max_connections(8)
        .await
        .map_err(|_| anyhow::anyhow!("O Telegram recusou o registro do webhook"))?;
    println!("Webhook registrado no Telegram.");
    Ok(())
}

fn secret() -> Result<String> {
    let value = env::var("TELEGRAM_WEBHOOK_SECRET").context("Defina TELEGRAM_WEBHOOK_SECRET")?;
    ensure!(
        (32..=256).contains(&value.len())
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')),
        "TELEGRAM_WEBHOOK_SECRET deve ter de 32 a 256 caracteres: letras, números, _ ou -"
    );
    Ok(value)
}

fn router(state: Webhook) -> Router {
    Router::new()
        .route("/healthz", get(|| async { StatusCode::NO_CONTENT }))
        .route(PATH, post(receive))
        .with_state(state)
}

async fn receive(State(state): State<Webhook>, request: Request) -> StatusCode {
    let valid = request
        .headers()
        .get(SECRET_HEADER)
        .is_some_and(|header| bool::from(header.as_bytes().ct_eq(state.secret.as_bytes())));
    if !valid {
        return StatusCode::UNAUTHORIZED;
    }
    let Ok(Json(update)) = Json::<Update>::from_request(request, &state).await else {
        return StatusCode::BAD_REQUEST;
    };
    let result = match update.kind {
        UpdateKind::Message(message) => {
            bot::message(state.bot, message, state.access, state.store).await
        }
        UpdateKind::CallbackQuery(query) => {
            bot::callback(state.bot, query, state.access, state.store).await
        }
        _ => Ok(()),
    };
    if result.is_err() {
        eprintln!(
            "Falha ao processar atualização do Telegram: update_id={}",
            update.id.0
        );
        return StatusCode::BAD_GATEWAY;
    }
    StatusCode::NO_CONTENT
}

async fn shutdown_signal() {
    #[cfg(unix)]
    if let Ok(mut terminate) = signal::unix::signal(signal::unix::SignalKind::terminate()) {
        tokio::select! {
            _ = signal::ctrl_c() => {},
            _ = terminate.recv() => {},
        }
        return;
    }
    let _ = signal::ctrl_c().await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use tower::ServiceExt;

    #[tokio::test]
    async fn webhook_rejects_unauthorized_requests_before_reading_the_body() -> Result<()> {
        let path = env::temp_dir().join(format!("gastos-webhook-{}.sqlite", std::process::id()));
        let secret = "somma_teste_local_hs5as9dEDcpqcy1xp6";
        let app = router(Webhook {
            bot: Bot::new("token-ficticio"),
            access: Access::from_env(UserId(1))?,
            store: Store::open(path.clone())?,
            secret: secret.into(),
        });
        for (provided, body, expected) in [
            ("incorreto", "{", StatusCode::UNAUTHORIZED),
            (secret, "{", StatusCode::BAD_REQUEST),
            (secret, r#"{"update_id":42}"#, StatusCode::NO_CONTENT),
        ] {
            let request = Request::post(PATH)
                .header(SECRET_HEADER, provided)
                .header("content-type", "application/json")
                .body(Body::from(body))?;
            assert_eq!(app.clone().oneshot(request).await?.status(), expected);
        }
        std::fs::remove_file(path)?;
        Ok(())
    }
}
