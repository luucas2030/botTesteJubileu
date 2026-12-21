//! Contrato interno versionado para os adaptadores da fase de captação.
use crate::store::Store;
use anyhow::{Result, ensure};
use chrono::{DateTime, NaiveDate, Utc};
use chrono_tz::Tz;
use rusqlite::{OptionalExtension, TransactionBehavior, params};

pub const CONTRACT_VERSION: u16 = 1;

#[derive(Clone, Copy)]
pub enum Channel {
    Telegram,
    WhatsApp,
    Manual,
}

impl Channel {
    fn key(self) -> &'static str {
        match self {
            Self::Telegram => "telegram",
            Self::WhatsApp => "whatsapp",
            Self::Manual => "manual",
        }
    }
}

pub enum ContentKind {
    Text,
    Audio,
    Image,
    Document,
}

impl ContentKind {
    fn key(&self) -> &'static str {
        match self {
            Self::Text => "text",
            Self::Audio => "audio",
            Self::Image => "image",
            Self::Document => "document",
        }
    }
}

pub struct Origin {
    pub business_id: i64,
    pub channel: Channel,
    pub account_key: String,
    pub conversation_key: String,
    pub event_key: String,
    pub sender_key: String,
    pub received_at: DateTime<Utc>,
    pub content_kind: ContentKind,
}

#[derive(PartialEq, Eq)]
pub enum OperationKind {
    Purchase,
    Sale,
    Expense,
}

impl OperationKind {
    fn key(&self) -> &'static str {
        match self {
            Self::Purchase => "purchase",
            Self::Sale => "sale",
            Self::Expense => "expense",
        }
    }
}

pub enum OperationState {
    Pending,
    Confirmed,
}

impl OperationState {
    fn key(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Confirmed => "confirmed",
        }
    }
}

pub struct Item {
    pub product_id: Option<i64>,
    pub description: String,
    pub quantity_micros: i64,
    pub unit_price_cents: i64,
    pub discount_cents: i64,
    pub total_cents: i64,
}

pub struct Settlement {
    pub amount_cents: i64,
    pub date: NaiveDate,
}

pub struct Payment {
    pub expected_cents: i64,
    pub due_on: Option<NaiveDate>,
    pub settlement: Option<Settlement>,
    pub reference: Option<String>,
}

pub enum DocumentKind {
    Invoice,
    Receipt,
    Boleto,
    Pix,
    Other,
}

impl DocumentKind {
    fn key(&self) -> &'static str {
        match self {
            Self::Invoice => "invoice",
            Self::Receipt => "receipt",
            Self::Boleto => "boleto",
            Self::Pix => "pix",
            Self::Other => "other",
        }
    }
}

pub struct Document {
    pub kind: DocumentKind,
    pub origin_key: String,
    pub fiscal_key: Option<String>,
    /// Índice de uma operação neste lote, quando o vínculo é conhecido.
    pub operation_index: Option<usize>,
}

pub struct Operation {
    pub kind: OperationKind,
    pub state: OperationState,
    pub date: NaiveDate,
    pub category_id: Option<i64>,
    pub description: String,
    pub currency: String,
    pub total_cents: i64,
    pub cost_of_goods_cents: Option<i64>,
    pub items: Vec<Item>,
    pub payments: Vec<Payment>,
}

pub struct FinanceInput {
    pub version: u16,
    pub origin: Origin,
    pub operations: Vec<Operation>,
    pub documents: Vec<Document>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct FinanceResult {
    pub version: u16,
    pub message_id: i64,
    pub operation_ids: Vec<i64>,
    pub duplicate: bool,
}

impl Store {
    pub fn create_business(&self, name: &str, currency: &str, timezone: Tz) -> Result<i64> {
        Ok(self
            .connection()?
            .prepare("INSERT INTO businesses(name, currency, timezone) VALUES (?1, ?2, ?3)")?
            .insert(params![name.trim(), currency, timezone.name()])?)
    }

    pub fn link_channel_account(
        &self,
        business: i64,
        channel: Channel,
        account_key: &str,
    ) -> Result<()> {
        self.connection()?.execute(
            "INSERT INTO channel_accounts(business_id, channel, account_key) VALUES (?1, ?2, ?3)
             ON CONFLICT DO NOTHING",
            params![business, channel.key(), account_key],
        )?;
        Ok(())
    }

    /// Grava um evento interpretado em uma transação local. Em um adaptador assíncrono,
    /// executar em `spawn_blocking`, como as escritas legadas do bot.
    pub fn record_finance(&self, input: &FinanceInput) -> Result<FinanceResult> {
        ensure!(
            input.version == CONTRACT_VERSION,
            "Versão de entrada não suportada"
        );
        let origin = &input.origin;
        let mut conn = self.connection()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let existing: Option<(i64, u16)> = tx
            .query_row(
                "SELECT id, contract_version FROM messages WHERE business_id=?1 AND channel=?2
             AND account_key=?3 AND conversation_key=?4 AND event_key=?5",
                params![
                    origin.business_id,
                    origin.channel.key(),
                    origin.account_key,
                    origin.conversation_key,
                    origin.event_key
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((id, version)) = existing {
            let operation_ids = tx.prepare(
                "SELECT id FROM operations WHERE business_id=?1 AND source_message_id=?2 ORDER BY line_number",
            )?.query_map(params![origin.business_id, id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            return Ok(FinanceResult {
                version,
                message_id: id,
                operation_ids,
                duplicate: true,
            });
        }

        ensure!(
            !input.operations.is_empty(),
            "Nenhuma operação interpretada"
        );
        for operation in &input.operations {
            validate_operation(operation)?;
        }
        ensure!(
            input.documents.iter().all(|doc| doc
                .operation_index
                .is_none_or(|index| index < input.operations.len())),
            "Documento referencia uma operação inexistente"
        );

        let received_at = origin.received_at.to_rfc3339();
        let message_id = tx.prepare(
            "INSERT INTO messages(business_id,channel,account_key,conversation_key,event_key,sender_key,
              received_at,content_kind,contract_version) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
        )?.insert(params![origin.business_id, origin.channel.key(), origin.account_key,
            origin.conversation_key, origin.event_key, origin.sender_key, received_at,
            origin.content_kind.key(), input.version])?;
        let business_id = origin.business_id;
        let mut operation_ids = Vec::with_capacity(input.operations.len());
        {
            let mut add_operation = tx.prepare(
                "INSERT INTO operations(business_id,source_message_id,line_number,kind,state,operation_date,
                 category_id,description,currency,total_cents,cost_of_goods_cents)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11)",
            )?;
            let mut add_item = tx.prepare(
                "INSERT INTO operation_items(business_id,operation_id,line_number,product_id,description,
                 quantity_micros,unit_price_cents,discount_cents,total_cents) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            )?;
            let mut add_payment = tx.prepare(
                "INSERT INTO payments(business_id,operation_id,state,expected_cents,due_on,
                 settled_cents,settled_on,reference) VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            )?;
            let mut add_history = tx.prepare(
                "INSERT INTO operation_history(business_id,operation_id,revision,event,actor_key,occurred_at)
                 VALUES (?1,?2,1,'created',?3,?4)",
            )?;
            for (index, operation) in input.operations.iter().enumerate() {
                let id = add_operation.insert(params![
                    business_id,
                    message_id,
                    i64::try_from(index)?,
                    operation.kind.key(),
                    operation.state.key(),
                    operation.date.to_string(),
                    operation.category_id,
                    operation.description,
                    operation.currency,
                    operation.total_cents,
                    operation.cost_of_goods_cents
                ])?;
                operation_ids.push(id);

                for (line, item) in operation.items.iter().enumerate() {
                    add_item.execute(params![
                        business_id,
                        id,
                        i64::try_from(line)?,
                        item.product_id,
                        item.description,
                        item.quantity_micros,
                        item.unit_price_cents,
                        item.discount_cents,
                        item.total_cents
                    ])?;
                }
                for payment in &operation.payments {
                    let state = if payment.settlement.is_some() {
                        "settled"
                    } else {
                        "expected"
                    };
                    add_payment.execute(params![
                        business_id,
                        id,
                        state,
                        payment.expected_cents,
                        payment.due_on.map(|date| date.to_string()),
                        payment.settlement.as_ref().map(|paid| paid.amount_cents),
                        payment
                            .settlement
                            .as_ref()
                            .map(|paid| paid.date.to_string()),
                        payment.reference
                    ])?;
                }
                add_history.execute(params![business_id, id, origin.sender_key, received_at])?;
            }
            let mut add_document = tx.prepare(
                "INSERT INTO documents(business_id,source_message_id,operation_id,kind,origin_key,fiscal_key)
                 VALUES (?1,?2,?3,?4,?5,?6)",
            )?;
            for doc in &input.documents {
                let operation_id = doc.operation_index.map(|index| operation_ids[index]);
                add_document.execute(params![
                    business_id,
                    message_id,
                    operation_id,
                    doc.kind.key(),
                    doc.origin_key,
                    doc.fiscal_key
                ])?;
            }
        }
        tx.commit()?;
        Ok(FinanceResult {
            version: CONTRACT_VERSION,
            message_id,
            operation_ids,
            duplicate: false,
        })
    }
}

fn validate_operation(operation: &Operation) -> Result<()> {
    ensure!(
        operation.total_cents > 0,
        "Valor total da operação deve ser positivo"
    );
    if let Some(cost) = operation.cost_of_goods_cents {
        ensure!(
            operation.kind == OperationKind::Sale && cost >= 0,
            "CMV só se aplica a vendas"
        );
    }
    let mut total = 0_i128;
    for item in &operation.items {
        ensure!(
            item.quantity_micros > 0 && item.unit_price_cents >= 0 && item.discount_cents >= 0,
            "Quantidade, preço ou desconto inválido"
        );
        let product = i128::from(item.quantity_micros) * i128::from(item.unit_price_cents);
        let net = (product + 500_000) / 1_000_000 - i128::from(item.discount_cents);
        ensure!(
            net >= 0 && net == i128::from(item.total_cents),
            "Total de item divergente"
        );
        total += net;
    }
    ensure!(
        operation.items.is_empty() || total == i128::from(operation.total_cents),
        "Soma dos itens não confere"
    );
    Ok(())
}
