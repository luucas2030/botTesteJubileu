use crate::store::Store;
use anyhow::{Context, Result};
use chrono::Utc;
use std::env;
use teloxide::types::UserId;

#[derive(Clone)]
pub struct Access {
    owner: UserId,
    invite: Option<(i64, String)>,
}

impl Access {
    pub fn from_env(owner: UserId) -> Result<Self> {
        let invite = match env::var("GASTOS_TEST_INVITE") {
            Ok(value) if !value.is_empty() => {
                let (expires, code) = value.split_once(':').context("Convite mal configurado")?;
                anyhow::ensure!(
                    (24..=64).contains(&code.len())
                        && code.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')),
                    "Código de convite inválido"
                );
                Some((
                    expires.parse().context("Validade do convite inválida")?,
                    code.to_owned(),
                ))
            }
            Err(env::VarError::NotPresent) | Ok(_) => None,
            Err(error) => return Err(error).context("GASTOS_TEST_INVITE inválido"),
        };
        Ok(Self { owner, invite })
    }

    pub async fn allows(&self, store: &Store, user: UserId) -> Result<bool> {
        if user == self.owner {
            return Ok(true);
        }
        store.is_tester(i64::try_from(user.0)?).await
    }

    pub async fn claim(&self, store: &Store, user: UserId, text: &str) -> Result<bool> {
        let Some((expires, code)) = &self.invite else {
            return Ok(false);
        };
        let mut words = text.split_whitespace();
        if Utc::now().timestamp() >= *expires
            || words.next() != Some("/start")
            || words.next() != Some(code.as_str())
            || words.next().is_some()
        {
            return Ok(false);
        }
        store.claim_tester(i64::try_from(user.0)?).await
    }
}
