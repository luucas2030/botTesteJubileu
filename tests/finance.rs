use anyhow::Result;
use chrono::{NaiveDate, Utc};
use chrono_tz::America::Sao_Paulo;
use gastos_bot::{finance::*, store::Store};
use rusqlite::Connection;
use std::{fs, path::Path};

#[test]
fn migrates_without_reinterpreting_legacy_expenses_and_records_atomically() -> Result<()> {
    let path =
        std::env::temp_dir().join(format!("caixa-finance-test-{}.sqlite3", std::process::id()));
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let result = check_finance(&path);
    fs::remove_file(path)?;
    result
}

fn check_finance(path: &Path) -> Result<()> {
    Connection::open(path)?.execute_batch(
        "PRAGMA user_version=1;
         CREATE TABLE expenses(id INTEGER PRIMARY KEY, chat INTEGER, source_message INTEGER, line_number INTEGER,
             purchase_date TEXT, amount INTEGER, category TEXT, description TEXT, status TEXT,
             UNIQUE(chat, source_message, line_number));
         INSERT INTO expenses VALUES(1, 101, 2, 0, '2026-12-10', 8500, 'Estoque', 'Legado fictício', 'confirmed');",
    )?;
    let store = Store::open(path.to_path_buf())?;
    let db = Connection::open(path)?;
    assert!(rusqlite::version_number() >= 3_051_003);
    assert_eq!(
        db.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))?,
        2
    );
    assert_eq!(
        db.query_row("SELECT amount FROM expenses", [], |row| row
            .get::<_, i64>(0))?,
        8500
    );
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM operations", [], |row| row
            .get::<_, i64>(0))?,
        0
    );

    let business = store.create_business("Loja de teste", "BRL", Sao_Paulo)?;
    let other = store.create_business("Outro negócio", "BRL", Sao_Paulo)?;
    store.link_channel_account(business, Channel::Telegram, "bot-teste")?;
    let foreign_category = db
        .prepare("INSERT INTO categories(business_id,name) VALUES (?1,'Categoria externa')")?
        .insert([other])?;
    let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    let mut input = FinanceInput {
        version: CONTRACT_VERSION,
        origin: Origin {
            business_id: business,
            channel: Channel::Telegram,
            account_key: "bot-teste".into(),
            conversation_key: "chat-teste".into(),
            event_key: "mensagem-1".into(),
            sender_key: "remetente-teste".into(),
            received_at: Utc::now(),
            content_kind: ContentKind::Document,
        },
        operations: vec![Operation {
            kind: OperationKind::Purchase,
            state: OperationState::Confirmed,
            date,
            category_id: Some(foreign_category),
            description: "Compra fictícia".into(),
            currency: "BRL".into(),
            total_cents: 100_000,
            cost_of_goods_cents: None,
            items: vec![Item {
                product_id: None,
                description: "Vinte perfumes".into(),
                quantity_micros: 20_000_000,
                unit_price_cents: 5000,
                discount_cents: 0,
                total_cents: 100_000,
            }],
            payments: vec![Payment {
                expected_cents: 100_000,
                due_on: date.succ_opt(),
                settlement: None,
                reference: None,
            }],
        }],
        documents: vec![Document {
            kind: DocumentKind::Boleto,
            origin_key: "boleto-1".into(),
            fiscal_key: None,
            operation_index: Some(0),
        }],
    };
    assert!(store.record_finance(&input).is_err());
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM messages", [], |row| row
            .get::<_, i64>(0))?,
        0
    );
    input.operations[0].category_id = None;
    input.operations[0].items[0].total_cents = 99_999;
    assert!(store.record_finance(&input).is_err());
    input.operations[0].items[0].total_cents = 100_000;
    let first = store.record_finance(&input)?;
    let replay = store.record_finance(&input)?;
    assert!(!first.duplicate && replay.duplicate);
    assert_eq!(first.operation_ids, replay.operation_ids);
    assert_eq!(
        db.query_row("SELECT COUNT(*) FROM operations", [], |row| row
            .get::<_, i64>(0))?,
        1
    );
    let payment = db.query_row("SELECT state, settled_cents FROM payments", [], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, Option<i64>>(1)?))
    })?;
    assert_eq!(payment, ("expected".into(), None));
    assert_eq!(
        db.query_row(
            "SELECT COUNT(*) FROM cash_movements WHERE business_id=?1",
            [business],
            |row| row.get::<_, i64>(0)
        )?,
        0
    );
    assert_eq!(
        db.query_row(
            "SELECT outstanding_cents FROM open_payments WHERE business_id=?1",
            [business],
            |row| row.get::<_, i64>(0)
        )?,
        100_000
    );
    assert_eq!(
        db.query_row("SELECT operation_id FROM documents", [], |row| row
            .get::<_, i64>(0))?,
        first.operation_ids[0]
    );
    assert_eq!(
        db.query_row("SELECT event FROM operation_history", [], |row| row
            .get::<_, String>(0))?,
        "created"
    );
    Ok(())
}
