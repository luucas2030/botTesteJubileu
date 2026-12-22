use anyhow::{Context, Result};
use chrono::NaiveDate;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use std::{path::PathBuf, time::Duration};

#[derive(Clone)]
pub struct Store(Backend);

#[derive(Clone)]
enum Backend {
    Sqlite(PathBuf),
    Postgres(sqlx_postgres::PgPool),
}

pub struct Expense {
    pub amount: i64,
    pub category: String,
    pub description: String,
    pub date: Option<NaiveDate>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::report::{Chart, Period, make};

    #[tokio::test]
    async fn only_confirmed_expenses_count_once_and_render_all_charts() -> Result<()> {
        let path = std::env::temp_dir().join(format!("gastos-test-{}.sqlite", std::process::id()));
        let result = check_reports(path.clone()).await;
        std::fs::remove_file(path)?;
        result
    }

    async fn check_reports(path: PathBuf) -> Result<()> {
        create_legacy_fixture(&path)?;
        check_bot_storage(Store::open(path)?).await
    }

    fn create_legacy_fixture(path: &std::path::Path) -> Result<()> {
        Connection::open(path)?.execute_batch(
            "CREATE TABLE expenses (
                id INTEGER PRIMARY KEY, chat INTEGER, source_message INTEGER,
                purchase_date TEXT, amount INTEGER, category TEXT, description TEXT, status TEXT,
                UNIQUE(chat, source_message)
             );
             CREATE INDEX expenses_report ON expenses(chat, status, purchase_date);
             INSERT INTO expenses VALUES
                (8, 101, 2, '2026-12-13', 250, 'Mercado', 'Gasto anterior', 'confirmed'),
                (9, 101, 3, '2026-12-13', 300, 'Mercado', 'Rascunho anterior', 'draft');",
        )?;
        Ok(())
    }

    #[tokio::test]
    #[ignore = "requer PostgreSQL local descartável com a migração aplicada"]
    async fn postgres_import_preserves_legacy_and_bot_reports() -> Result<()> {
        let path = std::env::temp_dir().join(format!(
            "gastos-postgres-test-{}.sqlite",
            std::process::id()
        ));
        let result = async {
            create_legacy_fixture(&path)?;
            let import_url = std::env::var("GASTOS_IMPORT_DATABASE_URL")?;
            crate::sqlite_import::run(&path, &import_url, false).await?;
            crate::sqlite_import::run(&path, &import_url, true).await?;
            crate::sqlite_import::run(&path, &import_url, true).await?;
            let store = Store::open_postgres(&std::env::var("GASTOS_DATABASE_URL")?).await?;
            store
                .record_telegram_update(1, 101, 100, "message", r#"{"text":"Compra"}"#)
                .await?;
            store
                .record_telegram_update(1, 101, 100, "message", r#"{"text":"Outra compra"}"#)
                .await?;
            let Backend::Postgres(pool) = &store.0 else {
                unreachable!("backend PostgreSQL obrigatório no teste");
            };
            let saved: Vec<String> = sqlx_core::query_scalar::query_scalar(
                "SELECT payload ->> 'text' FROM somma.telegram_inbox
                 WHERE bot_id = 1 AND chat_id = 101 AND update_id = 100",
            )
            .fetch_all(pool)
            .await?;
            assert_eq!(saved, ["Compra"]);
            check_bot_storage(store).await
        }
        .await;
        std::fs::remove_file(path)?;
        result
    }

    async fn check_bot_storage(store: Store) -> Result<()> {
        assert!(!store.is_tester(102).await?);
        assert!(store.claim_tester(102).await?);
        assert!(store.claim_tester(102).await?);
        assert!(!store.claim_tester(103).await?);
        assert!(store.is_tester(102).await?);
        assert!(!store.is_tester(103).await?);
        let previous = NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        assert_eq!(
            store.totals(101, previous, previous).await?.days,
            vec![(previous, 250, 1)]
        );
        assert_eq!(
            store.resolve(101, 9, true).await?.as_deref(),
            Some("confirmed")
        );
        assert_eq!(
            store.totals(101, previous, previous).await?.days,
            vec![(previous, 550, 2)]
        );
        let date = NaiveDate::from_ymd_opt(2026, 12, 14).unwrap();
        let grocery = || Expense {
            amount: 4290,
            category: "Mercado".into(),
            description: "Compra".into(),
            date: None,
        };

        let id = store
            .draft(101, 1, date, vec![grocery(), grocery()])
            .await?
            .unwrap();
        assert_eq!(store.draft(101, 1, date, vec![grocery()]).await?, Some(id));
        let cancelled = store
            .draft(101, 4, date, vec![grocery(), grocery()])
            .await?
            .unwrap();
        store.resolve(101, cancelled, false).await?;
        let totals = store.totals(101, date, date).await?;
        assert!(totals.days.is_empty());
        let (summary, png) = make(Period::Day, Chart::Pie, date, date, totals)?;
        assert!(summary.contains("Sem gastos no período."));
        assert_report_theme(&png)?;
        assert_eq!(store.resolve(999, id, true).await?, None);
        store.resolve(101, id, true).await?;
        store.resolve(101, id, true).await?;
        assert_eq!(store.draft(101, 1, date, vec![grocery()]).await?, None);

        for chart in [
            Chart::Bars,
            Chart::Continuous,
            Chart::Pie,
            Chart::Accumulated,
        ] {
            let totals = store.totals(101, date, date).await?;
            assert_eq!(totals.days, vec![(date, 8580, 2)]);
            let (summary, png) = make(Period::Day, chart, date, date, totals)?;
            assert!(summary.contains("Total: R$ 85,80 · 2 compras"));
            assert_report_theme(&png)?;
        }
        let individual = store
            .details(101, date, date, DetailKind::Individual, 0)
            .await?;
        assert_eq!(individual.len(), 2);
        let by_date = store
            .details(101, previous, date, DetailKind::Individual, 0)
            .await?;
        assert_eq!(
            by_date
                .iter()
                .map(|row| (row.date.as_str(), row.day_total))
                .collect::<Vec<_>>(),
            [
                ("2026-12-13", 550),
                ("2026-12-13", 550),
                ("2026-12-14", 8580),
                ("2026-12-14", 8580)
            ]
        );
        let (_, png) =
            crate::report::detail_table(previous, date, &by_date, DetailKind::Individual, 0)?;
        assert_report_theme(&png)?;
        assert!(
            individual
                .iter()
                .all(|row| row.amount == 4290 && row.count == 1 && row.category_total == 8580)
        );
        let grouped = store
            .details(101, date, date, DetailKind::Grouped, 0)
            .await?;
        assert_eq!(grouped.len(), 1);
        assert_eq!(
            (grouped[0].amount, grouped[0].count, grouped[0].period_total),
            (8580, 2, 8580)
        );
        let (summary, png) =
            crate::report::detail_table(date, date, &grouped, DetailKind::Grouped, 0)?;
        assert!(summary.contains("Total geral: R$ 85,80"));
        assert_report_theme(&png)?;
        assert!(
            store
                .details(999, date, date, DetailKind::Individual, 0)
                .await?
                .is_empty()
        );
        let tomorrow = date.succ_opt().unwrap();
        let future = Expense {
            date: Some(tomorrow),
            ..grocery()
        };
        let scheduled = store.draft(101, 5, date, vec![future]).await?.unwrap();
        store.resolve(101, scheduled, true).await?;
        assert_eq!(
            store.totals(101, date, date).await?.days,
            vec![(date, 8580, 2)]
        );
        let future = store
            .details(101, tomorrow, tomorrow, DetailKind::Future, 0)
            .await?;
        assert_eq!(
            (future[0].date.as_str(), future[0].period_total),
            ("2026-12-15", 4290)
        );
        let (summary, png) =
            crate::report::detail_table(tomorrow, tomorrow, &future, DetailKind::Future, 0)?;
        assert!(summary.contains("Total previsto: R$ 42,90"));
        assert_report_theme(&png)?;
        Ok(())
    }

    fn assert_report_theme(png: &[u8]) -> Result<()> {
        let image = image::load_from_memory(png)?.to_rgb8();
        assert_eq!(image.dimensions(), (960, 560));
        assert_eq!(image.get_pixel(0, 0).0, [255, 155, 69]);
        assert_eq!(image.get_pixel(0, 10).0, [11, 25, 46]);
        assert_eq!(image.get_pixel(0, 115).0, [19, 40, 68]);
        Ok(())
    }
}

pub struct Totals {
    pub days: Vec<(NaiveDate, i64, i64)>,
    pub categories: Vec<(String, i64)>,
}

pub const TABLE_PAGE_SIZE: usize = 7;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum DetailKind {
    Individual,
    Grouped,
    Future,
}

pub struct DetailRow {
    pub category: String,
    pub description: String,
    pub amount: i64,
    pub count: i64,
    pub category_total: i64,
    pub period_total: i64,
    pub row_count: i64,
    pub date: String,
    pub day_total: i64,
}

impl Store {
    pub async fn open_postgres(url: &str) -> Result<Self> {
        let pool = crate::postgres::connect(url).await?;
        sqlx_core::query::query("SELECT id FROM somma.expenses LIMIT 0")
            .execute(&pool)
            .await
            .context("Esquema do Somma indisponível para o bot")?;
        sqlx_core::query::query("SELECT slot FROM somma.test_access LIMIT 0")
            .execute(&pool)
            .await
            .context("Tabela de acesso do Somma indisponível para o bot")?;
        sqlx_core::query::query("SELECT update_id FROM somma.telegram_inbox LIMIT 0")
            .execute(&pool)
            .await
            .context("Aplique a migração da caixa de entrada do Telegram")?;
        Ok(Self(Backend::Postgres(pool)))
    }

    pub async fn record_telegram_update(
        &self,
        bot_id: i64,
        chat_id: i64,
        update_id: i64,
        kind: &str,
        payload: &str,
    ) -> Result<()> {
        let Backend::Postgres(pool) = &self.0 else {
            anyhow::bail!("A captação do Telegram requer PostgreSQL");
        };
        sqlx_core::query::query(
            "INSERT INTO somma.telegram_inbox (bot_id, chat_id, update_id, kind, payload)
             VALUES ($1, $2, $3, $4, $5::text::jsonb)
             ON CONFLICT (bot_id, chat_id, update_id) DO NOTHING",
        )
        .bind(bot_id)
        .bind(chat_id)
        .bind(update_id)
        .bind(kind)
        .bind(payload)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub fn open(path: PathBuf) -> Result<Self> {
        anyhow::ensure!(
            rusqlite::version_number() >= 3_051_003,
            "SQLite sem a correção WAL requerida"
        );
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let store = Self(Backend::Sqlite(path));
        let mut connection = store.connection()?;
        connection.execute_batch("PRAGMA journal_mode = WAL;")?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        anyhow::ensure!(version <= 2, "Versão do cofre incompatível: {version}");
        if version == 0 {
            tx.execute_batch(
                "CREATE TABLE expenses_v1 (
                 id INTEGER PRIMARY KEY,
                 chat INTEGER NOT NULL,
                 source_message INTEGER NOT NULL,
                 line_number INTEGER NOT NULL,
                 purchase_date TEXT NOT NULL,
                 amount INTEGER NOT NULL CHECK (amount > 0),
                 category TEXT NOT NULL,
                 description TEXT NOT NULL,
                 status TEXT NOT NULL CHECK (status IN ('draft', 'confirmed', 'cancelled')),
                 UNIQUE (chat, source_message, line_number)
             );",
            )?;
            let legacy: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'expenses')",
                [], |row| row.get(0),
            )?;
            if legacy {
                tx.execute_batch(
                    "INSERT INTO expenses_v1
                       (id, chat, source_message, line_number, purchase_date, amount, category, description, status)
                     SELECT id, chat, source_message, 0, purchase_date, amount, category, description, status
                       FROM expenses;
                     DROP TABLE expenses;",
                )?;
            }
            tx.execute_batch(
                "ALTER TABLE expenses_v1 RENAME TO expenses;
                 CREATE INDEX expenses_report ON expenses(chat, status, purchase_date);
                 PRAGMA user_version = 1;",
            )?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS test_access (
                 slot INTEGER PRIMARY KEY CHECK(slot = 1),
                 telegram_id INTEGER NOT NULL
             );",
        )?;
        if version < 2 {
            tx.execute_batch(include_str!("../migrations/002_finance.sql"))?;
            tx.pragma_update(None, "user_version", 2)?;
        }
        tx.commit()?;
        Ok(store)
    }

    pub(crate) fn connection(&self) -> Result<Connection> {
        let Backend::Sqlite(path) = &self.0 else {
            anyhow::bail!("O contrato financeiro M1.02 ainda requer SQLite");
        };
        let connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;
        Ok(connection)
    }

    pub async fn is_tester(&self, telegram_id: i64) -> Result<bool> {
        if let Backend::Postgres(pool) = &self.0 {
            return crate::postgres::is_tester(pool, telegram_id).await;
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            Ok(store.connection()?.query_row(
                "SELECT EXISTS (SELECT 1 FROM test_access WHERE slot = 1 AND telegram_id = ?1)",
                [telegram_id],
                |row| row.get(0),
            )?)
        })
        .await?
    }

    pub async fn claim_tester(&self, telegram_id: i64) -> Result<bool> {
        if let Backend::Postgres(pool) = &self.0 {
            return crate::postgres::claim_tester(pool, telegram_id).await;
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let changed = store.connection()?.execute(
                "INSERT INTO test_access(slot, telegram_id) VALUES (1, ?1)
                 ON CONFLICT(slot) DO UPDATE SET telegram_id = excluded.telegram_id
                 WHERE test_access.telegram_id = excluded.telegram_id",
                [telegram_id],
            )?;
            Ok(changed == 1)
        })
        .await?
    }

    pub async fn draft(
        &self,
        chat: i64,
        source_message: i32,
        date: NaiveDate,
        expenses: Vec<Expense>,
    ) -> Result<Option<i64>> {
        if let Backend::Postgres(pool) = &self.0 {
            return crate::postgres::draft(pool, chat, i64::from(source_message), date, expenses)
                .await;
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            anyhow::ensure!(!expenses.is_empty(), "Lote de gastos vazio");
            let mut connection = store.connection()?;
            let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let existing: Option<(i64, String)> = tx
                .query_row(
                    "SELECT id, status FROM expenses WHERE chat = ?1 AND source_message = ?2 AND line_number = 0",
                    params![chat, source_message],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            if let Some((id, status)) = existing {
                return Ok((status == "draft").then_some(id));
            }
            let mut id = None;
            {
                let mut statement = tx.prepare(
                    "INSERT INTO expenses(chat, source_message, line_number, purchase_date, amount, category, description, status)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'draft')",
                )?;
                for (index, expense) in expenses.into_iter().enumerate() {
                    let row = statement.insert(params![chat, source_message, i64::try_from(index)?, expense.date.unwrap_or(date).to_string(),
                        expense.amount, expense.category, expense.description])?;
                    if index == 0 {
                        id = Some(row);
                    }
                }
            }
            tx.commit()?;
            Ok(id)
        })
        .await?
    }

    pub async fn resolve(&self, chat: i64, id: i64, confirm: bool) -> Result<Option<String>> {
        if let Backend::Postgres(pool) = &self.0 {
            return crate::postgres::resolve(pool, chat, id, confirm).await;
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let connection = store.connection()?;
            let status = if confirm { "confirmed" } else { "cancelled" };
            connection.execute(
                "UPDATE expenses SET status = ?1
                 WHERE chat = ?2 AND status = 'draft' AND source_message = (
                     SELECT source_message FROM expenses WHERE chat = ?2 AND id = ?3
                 )",
                params![status, chat, id],
            )?;
            Ok(connection
                .query_row(
                    "SELECT status FROM expenses WHERE chat = ?1 AND id = ?2",
                    params![chat, id],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await?
    }

    pub async fn totals(&self, chat: i64, start: NaiveDate, end: NaiveDate) -> Result<Totals> {
        if let Backend::Postgres(pool) = &self.0 {
            return crate::postgres::totals(pool, chat, start, end).await;
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let mut connection = store.connection()?;
            let tx = connection.transaction()?;
            let start = start.to_string();
            let end = end.to_string();
            let filter = params![chat, start, end];
            let days = tx
                .prepare(
                    "SELECT purchase_date, SUM(amount), COUNT(*) FROM expenses
                 WHERE chat = ?1 AND status = 'confirmed' AND purchase_date BETWEEN ?2 AND ?3
                 GROUP BY purchase_date ORDER BY purchase_date",
                )?
                .query_map(filter, |row| {
                    Ok((row.get::<_, String>(0)?, row.get(1)?, row.get(2)?))
                })?
                .map(|row| {
                    let (date, amount, count) = row?;
                    Ok((
                        date.parse().context("Data inválida no cofre")?,
                        amount,
                        count,
                    ))
                })
                .collect::<Result<Vec<_>>>()?;
            let categories = tx
                .prepare(
                    "SELECT category, SUM(amount) AS total FROM expenses
                 WHERE chat = ?1 AND status = 'confirmed' AND purchase_date BETWEEN ?2 AND ?3
                 GROUP BY category ORDER BY total DESC, category",
                )?
                .query_map(filter, |row| Ok((row.get(0)?, row.get(1)?)))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            Ok(Totals { days, categories })
        })
        .await?
    }

    pub async fn details(
        &self,
        chat: i64,
        start: NaiveDate,
        end: NaiveDate,
        kind: DetailKind,
        page: u32,
    ) -> Result<Vec<DetailRow>> {
        if let Backend::Postgres(pool) = &self.0 {
            return crate::postgres::details(pool, chat, start, end, kind, page).await;
        }
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let conn = store.connection()?;
            let sql = details_sql(kind, "expenses");
            let offset = i64::from(page) * TABLE_PAGE_SIZE as i64;
            let rows = conn
                .prepare(&sql)?
                .query_map(
                    params![
                        chat,
                        start.to_string(),
                        end.to_string(),
                        TABLE_PAGE_SIZE as i64,
                        offset
                    ],
                    |row| {
                        Ok(DetailRow {
                            category: row.get(0)?,
                            description: row.get(1)?,
                            amount: row.get(2)?,
                            count: row.get(3)?,
                            category_total: row.get(4)?,
                            period_total: row.get(5)?,
                            row_count: row.get(6)?,
                            date: row.get(7)?,
                            day_total: row.get(8)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<_>>()?;
            Ok(rows)
        })
        .await?
    }
}

pub(crate) fn details_sql(kind: DetailKind, table: &str) -> String {
    let rows = if kind == DetailKind::Grouped {
        "SELECT category, description, CAST(SUM(amount) AS BIGINT) AS amount,
                COUNT(*) AS quantity, MIN(id) AS row_id, MIN(purchase_date) AS purchase_date
         FROM filtered GROUP BY category, description"
    } else {
        "SELECT category, description, amount, CAST(1 AS BIGINT) AS quantity,
                id AS row_id, purchase_date FROM filtered"
    };
    let order = match kind {
        DetailKind::Grouped => "category, description, row_id",
        DetailKind::Individual => "purchase_date, category, row_id",
        DetailKind::Future => "purchase_date, row_id",
    };
    format!(
        "WITH filtered AS (
             SELECT id, category, description, amount, purchase_date FROM {table}
             WHERE chat = $1 AND status = 'confirmed' AND purchase_date BETWEEN $2 AND $3
         ), detail AS ({rows})
         SELECT category, description, amount, quantity,
                CAST(SUM(amount) OVER (PARTITION BY category) AS BIGINT),
                CAST(SUM(amount) OVER () AS BIGINT), COUNT(*) OVER (), purchase_date,
                CAST(SUM(amount) OVER (PARTITION BY purchase_date) AS BIGINT)
         FROM detail ORDER BY {order} LIMIT $4 OFFSET $5"
    )
}
