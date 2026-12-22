use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags};
use sqlx_core::{query::query, query_scalar::query_scalar};
use std::path::Path;

// Foreign-key order; only the listed tables can be copied.
const TABLES: [(&str, bool); 13] = [
    ("expenses", true),
    ("test_access", false),
    ("businesses", true),
    ("channel_accounts", false),
    ("messages", true),
    ("categories", true),
    ("products", true),
    ("product_aliases", false),
    ("operations", true),
    ("operation_items", false),
    ("payments", true),
    ("documents", true),
    ("operation_history", false),
];

pub async fn run(path: &Path, url: &str, apply: bool) -> Result<()> {
    let mut source = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .context("Não foi possível abrir o backup SQLite")?;
    let source = source.transaction()?;
    let version: i64 = source.pragma_query_value(None, "user_version", |row| row.get(0))?;
    ensure!((0..=2).contains(&version), "Versão SQLite não suportada");
    let integrity: String = source.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    ensure!(
        integrity == "ok",
        "O backup SQLite falhou na verificação de integridade"
    );
    ensure!(
        !source.prepare("PRAGMA foreign_key_check")?.exists([])?,
        "O backup SQLite tem vínculos inválidos"
    );

    let pool = crate::postgres::connect(url).await?;
    let mut target = pool.begin().await?;
    query("SET LOCAL lock_timeout = '5s'")
        .execute(&mut *target)
        .await?;
    let tables = TABLES.map(|(table, _)| format!("somma.{table}")).join(", ");
    query(&format!("LOCK TABLE {tables} IN SHARE ROW EXCLUSIVE MODE"))
        .execute(&mut *target)
        .await
        .context("Não foi possível reservar as tabelas de destino")?;
    let populated = TABLES.map(|(table, _)| format!("EXISTS (SELECT 1 FROM somma.{table})"));
    let already_populated: bool = query_scalar(&format!("SELECT {}", populated.join(" OR ")))
        .fetch_one(&mut *target)
        .await?;
    let mut counts = Vec::new();

    for (table, identity) in TABLES {
        let columns: Vec<String> = query_scalar(
            "SELECT column_name::text FROM information_schema.columns
             WHERE table_schema = 'somma' AND table_name = $1 ORDER BY ordinal_position",
        )
        .bind(table)
        .fetch_all(&mut *target)
        .await?;
        let (rows, count) = export_table(&source, version, table, &columns)?;
        let name = format!("somma.{table}");
        let incoming =
            format!("SELECT * FROM jsonb_populate_recordset(NULL::{name}, $1::text::jsonb)");
        if !already_populated && count > 0 {
            query(&format!("INSERT INTO {name} {incoming}"))
                .bind(&rows)
                .execute(&mut *target)
                .await
                .map_err(|_| anyhow::anyhow!("PostgreSQL recusou dados da tabela {table}"))?;
        }
        let matches: bool = query_scalar(&format!(
            "SELECT (SELECT count(*) FROM {name}) = $2
             AND NOT EXISTS ({incoming} EXCEPT ALL SELECT * FROM {name})"
        ))
        .bind(&rows)
        .bind(count)
        .fetch_one(&mut *target)
        .await
        .map_err(|_| anyhow::anyhow!("Falha ao comparar os dados da tabela {table}"))?;
        ensure!(matches, "O destino diverge do backup na tabela {table}");

        if identity && !already_populated && count > 0 {
            let max_id: i64 = query_scalar(&format!("SELECT max(id) FROM {name}"))
                .fetch_one(&mut *target)
                .await?;
            let next = max_id
                .max(0)
                .checked_add(1)
                .context("Limite de IDs atingido")?;
            query(&format!(
                "ALTER TABLE {name} ALTER COLUMN id RESTART WITH {next}"
            ))
            .execute(&mut *target)
            .await?;
        }
        counts.push((table, count));
    }

    if apply {
        target.commit().await?;
        println!("Importação verificada e confirmada.");
    } else {
        target.rollback().await?;
        println!("Simulação verificada. Nenhum dado foi gravado no destino.");
    }
    for (table, count) in counts {
        println!("{table}: {count}");
    }
    Ok(())
}

fn export_table(
    source: &Connection,
    version: i64,
    table: &str,
    columns: &[String],
) -> Result<(String, i64)> {
    let sqlite_columns = source
        .prepare("SELECT name FROM pragma_table_info(?1) ORDER BY cid")?
        .query_map([table], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    if sqlite_columns.is_empty() {
        ensure!(
            (version < 2 && !matches!(table, "expenses" | "test_access"))
                || (version == 0 && table == "test_access"),
            "Tabela {table} ausente no backup"
        );
        return Ok(("[]".into(), 0));
    }
    ensure!(!columns.is_empty(), "Tabela {table} ausente no destino");
    ensure!(
        sqlite_columns.iter().all(|column| columns.contains(column)),
        "O destino não contém todas as colunas de {table}"
    );
    let mut fields = Vec::new();
    for column in columns {
        ensure!(
            column
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte == b'_'),
            "Nome de coluna inesperado em {table}"
        );
        if sqlite_columns.contains(column) {
            fields.push(format!("'{column}', \"{column}\""));
        } else {
            ensure!(
                version == 0 && table == "expenses" && column == "line_number",
                "Coluna {table}.{column} ausente no backup"
            );
            fields.push("'line_number', 0".into());
        }
    }
    let fields = fields.join(", ");
    source
        .query_row(
            &format!("SELECT json_group_array(json_object({fields})), count(*) FROM {table}"),
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .with_context(|| format!("Não foi possível ler a tabela {table} do backup"))
}
