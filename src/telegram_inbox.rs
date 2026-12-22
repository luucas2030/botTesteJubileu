use crate::{access::Access, bot, store::Store};
use anyhow::{Context, Result};
use serde_json::{Value, json};
use std::{fmt, time::Duration};
use teloxide::{
    payloads::GetUpdatesSetters,
    prelude::*,
    types::{AllowedUpdate, UpdateKind},
};

#[derive(Clone, Copy)]
pub struct Capture {
    bot_id: i64,
    update_id: i64,
}

#[derive(Debug)]
struct InboxUnavailable;

impl fmt::Display for InboxUnavailable {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Falha ao autorizar ou gravar a atualização na caixa de entrada")
    }
}

impl Capture {
    pub fn check<T>(capture: &Option<Self>, result: Result<T>) -> Result<T> {
        if capture.is_some() {
            result.context(InboxUnavailable)
        } else {
            result
        }
    }

    pub async fn message(&self, store: &Store, message: &Message, edited: bool) -> Result<()> {
        let mut payload = serde_json::to_value(message).context(InboxUnavailable)?;
        remove_invite_arguments(&mut payload);
        let kind = if edited { "edited_message" } else { "message" };
        self.record(store, message.chat.id.0, kind, payload).await
    }

    pub async fn callback(
        &self,
        store: &Store,
        query: &CallbackQuery,
        message: &Message,
    ) -> Result<()> {
        let payload = json!({
            "query_id": query.id.0,
            "user_id": query.from.id.0,
            "message_id": message.id.0,
            "data": query.data,
        });
        self.record(store, message.chat.id.0, "callback_query", payload)
            .await
    }

    async fn record(&self, store: &Store, chat: i64, kind: &str, payload: Value) -> Result<()> {
        store
            .record_telegram_update(
                self.bot_id,
                chat,
                self.update_id,
                kind,
                &payload.to_string(),
            )
            .await
            .context(InboxUnavailable)
    }
}

pub async fn poll(bot: Bot, bot_id: UserId, access: Access, store: Store) -> Result<()> {
    let bot_id = i64::try_from(bot_id.0)?;
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);
    let mut offset = 0;
    loop {
        let updates = tokio::select! {
            result = &mut shutdown => return Ok(result?),
            result = bot.get_updates().offset(offset).timeout(15).allowed_updates([
                AllowedUpdate::Message, AllowedUpdate::EditedMessage, AllowedUpdate::CallbackQuery,
            ]).send() => result,
        };
        let updates = match updates {
            Ok(updates) => updates,
            Err(error) => {
                eprintln!("Não foi possível receber atualizações do Telegram.");
                let delay = match error {
                    teloxide::RequestError::RetryAfter(seconds) => seconds.duration(),
                    _ => Duration::from_secs(3),
                };
                tokio::select! {
                    result = &mut shutdown => return Ok(result?),
                    _ = tokio::time::sleep(delay) => continue,
                }
            }
        };
        for update in updates {
            let capture = Capture {
                bot_id,
                update_id: i64::from(update.id.0),
            };
            let result = handle(&bot, &access, &store, capture, update.kind).await;
            if let Err(error) = result {
                if error.downcast_ref::<InboxUnavailable>().is_some() {
                    eprintln!(
                        "Caixa de entrada indisponível: update_id={}",
                        capture.update_id
                    );
                    tokio::select! {
                        result = &mut shutdown => return Ok(result?),
                        _ = tokio::time::sleep(Duration::from_secs(3)) => {},
                    }
                    // Do not acknowledge this update or the rest of this batch.
                    break;
                }
                eprintln!("Falha após a captação: update_id={}", capture.update_id);
            }
            offset = i32::try_from(capture.update_id + 1)?;
        }
    }
}

async fn handle(
    telegram: &Bot,
    access: &Access,
    store: &Store,
    capture: Capture,
    kind: UpdateKind,
) -> Result<()> {
    match kind {
        UpdateKind::Message(message) => {
            bot::handle_message(
                telegram.clone(),
                message,
                access.clone(),
                store.clone(),
                Some(capture),
            )
            .await
        }
        UpdateKind::CallbackQuery(query) => {
            bot::handle_callback(
                telegram.clone(),
                query,
                access.clone(),
                store.clone(),
                Some(capture),
            )
            .await
        }
        UpdateKind::EditedMessage(message) if message.chat.is_private() => {
            if let Some(user) = &message.from
                && access
                    .allows(store, user.id)
                    .await
                    .context(InboxUnavailable)?
            {
                capture.message(store, &message, true).await?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn remove_invite_arguments(value: &mut Value) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(remove_invite_arguments),
        Value::Object(fields) => {
            for (key, value) in fields {
                if matches!(key.as_str(), "text" | "caption")
                    && value
                        .as_str()
                        .and_then(|text| text.split_whitespace().next())
                        .is_some_and(|command| {
                            command == "/start" || command.starts_with("/start@")
                        })
                {
                    *value = Value::String("/start".into());
                } else {
                    remove_invite_arguments(value);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_invite_arguments_but_preserves_other_messages_and_metadata() {
        let mut payload = json!({
            "text": "42,90 | Mercado | Compra",
            "reply_to_message": {"text": "/start@teste codigo-do-convite"},
            "caption": "/start outro-codigo",
            "document": {"file_id": "arquivo-fictício"}
        });
        remove_invite_arguments(&mut payload);
        assert_eq!(payload["text"], "42,90 | Mercado | Compra");
        assert_eq!(payload["reply_to_message"]["text"], "/start");
        assert_eq!(payload["caption"], "/start");
        assert_eq!(payload["document"]["file_id"], "arquivo-fictício");
    }
}
