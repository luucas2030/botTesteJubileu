use crate::store::{DetailKind, DetailRow, Expense, TABLE_PAGE_SIZE, Totals, details_sql};
use anyhow::{Context, Result, ensure};
use chrono::NaiveDate;
use sqlx_core::{query::query, query_as::query_as, query_scalar::query_scalar};
use sqlx_postgres::{PgConnectOptions, PgPool, PgPoolOptions, PgSslMode};
use std::time::Duration;

pub(crate) async fn connect(url: &str) -> Result<PgPool> {
    let mut options = url
        .parse::<PgConnectOptions>()
        .map_err(|_| anyhow::anyhow!("URL PostgreSQL inválida"))?;
    if !matches!(options.get_host(), "localhost" | "127.0.0.1" | "::1") {
        options = options.ssl_mode(PgSslMode::VerifyFull);
    }
    Ok(PgPoolOptions::new()
        .max_connections(4)
        .acquire_timeout(Duration::from_secs(10))
        .connect_with(options)
        .await
        .context("Não foi possível conectar ao PostgreSQL")?)
}

pub(crate) async fn is_tester(pool: &PgPool, telegram_id: i64) -> Result<bool> {
    Ok(query_scalar(
        "SELECT EXISTS (SELECT 1 FROM somma.test_access WHERE slot = 1 AND telegram_id = $1)",
    )
    .bind(telegram_id)
    .fetch_one(pool)
    .await?)
}

pub(crate) async fn claim_tester(pool: &PgPool, telegram_id: i64) -> Result<bool> {
    let changed = query(
        "INSERT INTO somma.test_access(slot, telegram_id) VALUES (1, $1)
         ON CONFLICT(slot) DO UPDATE SET telegram_id = excluded.telegram_id
         WHERE test_access.telegram_id = excluded.telegram_id",
    )
    .bind(telegram_id)
    .execute(pool)
    .await?;
    Ok(changed.rows_affected() == 1)
}

pub(crate) async fn draft(
    pool: &PgPool,
    chat: i64,
    source_message: i64,
    date: NaiveDate,
    expenses: Vec<Expense>,
) -> Result<Option<i64>> {
    ensure!(!expenses.is_empty(), "Lote de gastos vazio");
    let mut tx = pool.begin().await?;
    let mut first_id = None;
    for (index, expense) in expenses.into_iter().enumerate() {
        let id: Option<i64> = query_scalar(
            "INSERT INTO somma.expenses
                (chat, source_message, line_number, purchase_date, amount, category, description, status)
             VALUES ($1, $2, $3, $4, $5, $6, $7, 'draft')
             ON CONFLICT (chat, source_message, line_number) DO NOTHING RETURNING id",
        )
        .bind(chat)
        .bind(source_message)
        .bind(i64::try_from(index)?)
        .bind(expense.date.unwrap_or(date))
        .bind(expense.amount)
        .bind(expense.category)
        .bind(expense.description)
        .fetch_optional(&mut *tx)
        .await?;
        if index == 0 {
            if id.is_none() {
                let (existing_id, status): (i64, String) = query_as(
                    "SELECT id, status FROM somma.expenses
                     WHERE chat = $1 AND source_message = $2 AND line_number = 0",
                )
                .bind(chat)
                .bind(source_message)
                .fetch_one(&mut *tx)
                .await?;
                tx.commit().await?;
                return Ok((status == "draft").then_some(existing_id));
            }
            first_id = id;
        } else {
            ensure!(id.is_some(), "O lote de gastos tem linhas conflitantes");
        }
    }
    tx.commit().await?;
    Ok(first_id)
}

pub(crate) async fn resolve(
    pool: &PgPool,
    chat: i64,
    id: i64,
    confirm: bool,
) -> Result<Option<String>> {
    let mut tx = pool.begin().await?;
    query(
        "UPDATE somma.expenses SET status = $1
         WHERE chat = $2 AND status = 'draft' AND source_message = (
             SELECT source_message FROM somma.expenses WHERE chat = $2 AND id = $3
         )",
    )
    .bind(if confirm { "confirmed" } else { "cancelled" })
    .bind(chat)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    let status = query_scalar("SELECT status FROM somma.expenses WHERE chat = $1 AND id = $2")
        .bind(chat)
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(status)
}

pub(crate) async fn totals(
    pool: &PgPool,
    chat: i64,
    start: NaiveDate,
    end: NaiveDate,
) -> Result<Totals> {
    let mut tx = pool.begin().await?;
    query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
        .execute(&mut *tx)
        .await?;
    let days = query_as(
        "SELECT purchase_date, CAST(SUM(amount) AS BIGINT), COUNT(*) FROM somma.expenses
         WHERE chat = $1 AND status = 'confirmed' AND purchase_date BETWEEN $2 AND $3
         GROUP BY purchase_date ORDER BY purchase_date",
    )
    .bind(chat)
    .bind(start)
    .bind(end)
    .fetch_all(&mut *tx)
    .await?;
    let categories = query_as(
        "SELECT category, CAST(SUM(amount) AS BIGINT) AS total FROM somma.expenses
         WHERE chat = $1 AND status = 'confirmed' AND purchase_date BETWEEN $2 AND $3
         GROUP BY category ORDER BY total DESC, category",
    )
    .bind(chat)
    .bind(start)
    .bind(end)
    .fetch_all(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Totals { days, categories })
}

pub(crate) async fn details(
    pool: &PgPool,
    chat: i64,
    start: NaiveDate,
    end: NaiveDate,
    kind: DetailKind,
    page: u32,
) -> Result<Vec<DetailRow>> {
    let sql = details_sql(kind, "somma.expenses");
    let rows = query_as::<_, (String, String, i64, i64, i64, i64, i64, NaiveDate, i64)>(&sql)
        .bind(chat)
        .bind(start)
        .bind(end)
        .bind(TABLE_PAGE_SIZE as i64)
        .bind(i64::from(page) * TABLE_PAGE_SIZE as i64)
        .fetch_all(pool)
        .await?;
    Ok(rows
        .into_iter()
        .map(
            |(
                category,
                description,
                amount,
                count,
                category_total,
                period_total,
                row_count,
                date,
                day_total,
            )| {
                DetailRow {
                    category,
                    description,
                    amount,
                    count,
                    category_total,
                    period_total,
                    row_count,
                    date: date.to_string(),
                    day_total,
                }
            },
        )
        .collect())
}
