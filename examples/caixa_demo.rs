use anyhow::Result;
use chrono::{NaiveDate, Utc};
use chrono_tz::America::Sao_Paulo;
use gastos_bot::{finance::*, store::Store};
use std::{env, fs, path::PathBuf};

fn main() -> Result<()> {
    let path = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("data/caixa-tr3s-m1-02.sqlite3"));
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    let store = Store::open(path.clone())?;
    let business = store.create_business("Loja de demonstração", "BRL", Sao_Paulo)?;
    store.link_channel_account(business, Channel::Manual, "demonstracao")?;
    let date = NaiveDate::from_ymd_opt(2026, 12, 15).unwrap();
    let expense = |kind, description: &str, total_cents, items, payments| Operation {
        kind,
        description: description.into(),
        total_cents,
        items,
        payments,
        state: OperationState::Confirmed,
        date,
        category_id: None,
        currency: "BRL".into(),
        cost_of_goods_cents: None,
    };
    let purchase = expense(
        OperationKind::Purchase,
        "Compra de 20 perfumes",
        100_000,
        vec![Item {
            product_id: None,
            description: "Perfume Azul".into(),
            quantity_micros: 20_000_000,
            unit_price_cents: 5000,
            discount_cents: 0,
            total_cents: 100_000,
        }],
        vec![Payment {
            expected_cents: 100_000,
            due_on: date.succ_opt(),
            settlement: None,
            reference: None,
        }],
    );
    let sale = expense(
        OperationKind::Sale,
        "Venda de três perfumes",
        24_000,
        vec![Item {
            product_id: None,
            description: "Perfume Azul".into(),
            quantity_micros: 3_000_000,
            unit_price_cents: 8000,
            discount_cents: 0,
            total_cents: 24_000,
        }],
        vec![Payment {
            expected_cents: 24_000,
            due_on: None,
            settlement: Some(Settlement {
                amount_cents: 12_000,
                date,
            }),
            reference: None,
        }],
    );
    let fuel = expense(
        OperationKind::Expense,
        "Combustível",
        15_000,
        vec![],
        vec![Payment {
            expected_cents: 15_000,
            due_on: None,
            settlement: Some(Settlement {
                amount_cents: 15_000,
                date,
            }),
            reference: None,
        }],
    );
    let result = store.record_finance(&FinanceInput {
        version: CONTRACT_VERSION,
        origin: Origin {
            business_id: business,
            channel: Channel::Manual,
            account_key: "demonstracao".into(),
            conversation_key: "local".into(),
            event_key: "lote-sintetico".into(),
            sender_key: "teste".into(),
            received_at: Utc::now(),
            content_kind: ContentKind::Text,
        },
        operations: vec![purchase, sale, fuel],
        documents: vec![
            Document {
                kind: DocumentKind::Invoice,
                origin_key: "nota-sintetica".into(),
                fiscal_key: None,
                operation_index: Some(0),
            },
            Document {
                kind: DocumentKind::Boleto,
                origin_key: "boleto-sintetico".into(),
                fiscal_key: None,
                operation_index: Some(0),
            },
        ],
    })?;
    println!(
        "{}: {} operações fictícias (SQLite {})",
        path.display(),
        result.operation_ids.len(),
        rusqlite::version()
    );
    Ok(())
}
