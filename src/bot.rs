use crate::{
    access::Access,
    report::{self, Chart, Period, brl},
    store::{DetailKind, Expense, Store, TABLE_PAGE_SIZE},
    telegram_inbox::Capture,
};
use anyhow::Result;
use chrono::{Datelike, Days, NaiveDate, Utc};
use chrono_tz::America::Sao_Paulo;
use teloxide::{
    prelude::*,
    types::{ChatAction, InlineKeyboardButton, InlineKeyboardMarkup, InputFile},
};

const INSTRUCTIONS: &str = "Envie valor, categoria e descrição.\nExemplo: 42,90, Mercado, Compra da semana\nPara escolher a data: 20/12/2026 | 42,90 | Mercado | Compra\nSem data, vale a data da mensagem. Para vários gastos, envie um por linha ou separe-os com ponto.";

pub async fn message(bot: Bot, msg: Message, access: Access, store: Store) -> Result<()> {
    handle_message(bot, msg, access, store, None).await
}

pub async fn handle_message(
    bot: Bot,
    msg: Message,
    access: Access,
    store: Store,
    capture: Option<Capture>,
) -> Result<()> {
    let Some(user) = &msg.from else {
        return Ok(());
    };
    if !msg.chat.is_private() {
        return Ok(());
    }
    if !Capture::check(&capture, access.allows(&store, user.id).await)? {
        let text = msg.text().unwrap_or_default();
        if Capture::check(&capture, access.claim(&store, user.id, text).await)? {
            if let Some(capture) = capture {
                capture.message(&store, &msg, false).await?;
            }
            return send_menu(
                &bot,
                msg.chat.id,
                "Convite aceito. Seus gastos de teste ficam separados. O que você quer fazer?",
            )
            .await;
        }
        if text.split_whitespace().next() == Some("/start") {
            bot.send_message(
                msg.chat.id,
                "Este bot é privado. Peça um convite válido ao responsável.",
            )
            .await?;
        }
        return Ok(());
    }
    if let Some(capture) = capture {
        capture.message(&store, &msg, false).await?;
    }

    let Some(text) = msg.text().map(str::trim) else {
        return send_menu(
            &bot,
            msg.chat.id,
            "A leitura de fotos e áudios ainda não está disponível. O que você quer fazer?",
        )
        .await;
    };

    if let Some(date) = requested_day(text) {
        if date > today() {
            bot.send_message(
                msg.chat.id,
                "Esta data ainda é futura. Consulte a lista de gastos previstos.",
            )
            .reply_markup(InlineKeyboardMarkup::new([[button(
                "📅 Gastos futuros",
                "f:0",
            )]]))
            .await?;
            return Ok(());
        }
        return send_detail(
            &bot,
            msg.chat.id,
            &store,
            Period::Day,
            date,
            DetailKind::Individual,
            0,
        )
        .await;
    }

    let input = text.strip_prefix("/gasto ").unwrap_or(text);
    let expenses = match parse_expenses(input) {
        Ok(expenses) => expenses,
        Err(position) if input.lines().any(looks_like_expense) => {
            return send_menu(&bot, msg.chat.id, &format!(
                "Não consegui ler o gasto {position}. Nenhum gasto desta mensagem foi registrado.\n\n{INSTRUCTIONS}"
            )).await;
        }
        Err(_) => {
            return match menu_for(text) {
                Menu::Main => {
                    send_menu(&bot, msg.chat.id, "Projeto GASTOS. O que você quer fazer?").await
                }
                Menu::Register => send_menu(&bot, msg.chat.id, INSTRUCTIONS).await,
                Menu::Report => send_periods(&bot, msg.chat.id).await,
                Menu::Future => {
                    send_detail(
                        &bot,
                        msg.chat.id,
                        &store,
                        Period::Day,
                        today(),
                        DetailKind::Future,
                        0,
                    )
                    .await
                }
                Menu::Unknown => {
                    send_menu(
                        &bot,
                        msg.chat.id,
                        "Não entendi a mensagem. O que você quer fazer?",
                    )
                    .await
                }
            };
        }
    };
    let date = msg.date.with_timezone(&Sao_Paulo).date_naive();
    let mut summary = expense_summary(date, today(), &expenses);
    if let Some(id) = store.draft(msg.chat.id.0, msg.id.0, date, expenses).await? {
        let last = summary.pop().expect("resumo do lote não vazio");
        for page in summary {
            bot.send_message(msg.chat.id, page).await?;
        }
        bot.send_message(msg.chat.id, last)
            .reply_markup(InlineKeyboardMarkup::new([[
                button("Confirmar", format!("confirm:{id}")),
                button("Corrigir", format!("correct:{id}")),
                button("Cancelar", format!("cancel:{id}")),
            ]]))
            .await?;
    }
    Ok(())
}

pub async fn callback(bot: Bot, query: CallbackQuery, access: Access, store: Store) -> Result<()> {
    handle_callback(bot, query, access, store, None).await
}

pub async fn handle_callback(
    bot: Bot,
    query: CallbackQuery,
    access: Access,
    store: Store,
    capture: Option<Capture>,
) -> Result<()> {
    let Some(msg) = query.regular_message() else {
        return Ok(());
    };
    if !msg.chat.is_private()
        || !Capture::check(&capture, access.allows(&store, query.from.id).await)?
    {
        return Ok(());
    }
    if let Some(capture) = capture {
        capture.callback(&store, &query, msg).await?;
    }
    bot.answer_callback_query(query.id.clone()).await?;
    let chat = msg.chat.id;
    match query.data.as_deref() {
        Some("new") => {
            bot.send_message(chat, INSTRUCTIONS).await?;
        }
        Some("menu") => send_menu(&bot, chat, "O que você quer fazer?").await?,
        Some("periods") => send_periods(&bot, chat).await?,
        Some(data) => match data.split(':').collect::<Vec<_>>().as_slice() {
            [action @ ("confirm" | "cancel" | "correct"), id] => {
                let Ok(id) = id.parse() else {
                    return Ok(());
                };
                let status = store.resolve(chat.0, id, *action == "confirm").await?;
                let text = match (status.as_deref(), *action) {
                    (Some("confirmed"), _) => "Registro confirmado no cofre local.",
                    (Some("cancelled"), "correct") => INSTRUCTIONS,
                    (Some("cancelled"), _) => "Rascunho cancelado.",
                    _ => "Rascunho não encontrado.",
                };
                // Send a new message so repeated callbacks still get an answer.
                bot.send_message(chat, text).await?;
            }
            ["r", period, chart, date] => {
                let parsed = (
                    Period::parse(period),
                    Chart::parse(chart),
                    date.parse::<NaiveDate>(),
                );
                if let (Some(period), Some(chart), Ok(date)) = parsed {
                    if (1900..9999).contains(&date.year()) {
                        send_report(&bot, chat, &store, period, chart, date).await?;
                    }
                }
            }
            ["t", period, view @ ("i" | "g"), date, page] => {
                let parsed = (
                    Period::parse(period),
                    date.parse::<NaiveDate>(),
                    page.parse::<u32>(),
                );
                if let (Some(period), Ok(date), Ok(page)) = parsed {
                    if (1900..9999).contains(&date.year()) {
                        let kind = if *view == "g" {
                            DetailKind::Grouped
                        } else {
                            DetailKind::Individual
                        };
                        send_detail(&bot, chat, &store, period, date, kind, page).await?;
                    }
                }
            }
            ["f", page] => {
                if let Ok(page) = page.parse() {
                    send_detail(
                        &bot,
                        chat,
                        &store,
                        Period::Day,
                        today(),
                        DetailKind::Future,
                        page,
                    )
                    .await?;
                }
            }
            _ => {}
        },
        None => {}
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
enum Menu {
    Main,
    Register,
    Report,
    Future,
    Unknown,
}

fn menu_for(text: &str) -> Menu {
    let text = text.to_lowercase();
    match text.split_whitespace().next() {
        Some("/start" | "/menu") => return Menu::Main,
        Some("/gasto") => return Menu::Register,
        Some("/futuros") => return Menu::Future,
        _ => {}
    }

    let mut register = false;
    let mut report = false;
    let mut future = false;
    for word in text.split(|character: char| !character.is_alphanumeric()) {
        match word {
            "registro" | "registros" | "registrar" => register = true,
            "futuros" | "agendados" => future = true,
            "relatorio" | "relatorios" | "relatório" | "relatórios" | "grafico" | "graficos"
            | "gráfico" | "gráficos" => report = true,
            _ => {}
        }
    }
    if future && !register {
        return Menu::Future;
    }
    match (register, report) {
        (true, true) => Menu::Main,
        (true, false) => Menu::Register,
        (false, true) => Menu::Report,
        (false, false) => Menu::Unknown,
    }
}

fn expense_summary(
    default_date: NaiveDate,
    cutoff: NaiveDate,
    expenses: &[Expense],
) -> Vec<String> {
    let count = expenses.len();
    let total = expenses.iter().map(|expense| expense.amount).sum();
    let label = if count == 1 { "gasto" } else { "gastos" };
    let mut page = format!("{count} {label} · Total: {}\n", brl(total),);
    let future: i64 = expenses
        .iter()
        .filter(|expense| expense.date.unwrap_or(default_date) > cutoff)
        .map(|expense| expense.amount)
        .sum();
    if future > 0 {
        page.push_str(&format!(
            "Até hoje: {} · Futuros: {}\n",
            brl(total - future),
            brl(future)
        ));
    }
    let mut pages = Vec::new();
    for (index, expense) in expenses.iter().enumerate() {
        let date = expense.date.unwrap_or(default_date);
        let marker = if date > cutoff { "📅 Futuro · " } else { "" };
        let line = format!(
            "\n{}. {marker}{} · {} · {} · {}",
            index + 1,
            date.format("%d/%m/%Y"),
            brl(expense.amount),
            expense.category,
            expense.description
        );
        if page.encode_utf16().count() + line.encode_utf16().count() > 3800 {
            pages.push(std::mem::take(&mut page));
        }
        page.push_str(&line);
    }
    page.push_str("\n\nConfirmar o registro?");
    pages.push(page);
    pages
}

fn parse_expenses(text: &str) -> Result<Vec<Expense>, usize> {
    let mut expenses = Vec::new();
    for line in text.lines().map(str::trim).filter(|line| !line.is_empty()) {
        let mut start = 0;
        for (dot, _) in line.match_indices('.') {
            let after = &line[dot + 1..];
            let left = &line[start..dot];
            // Preserve decimal points, including numbers already inside the description.
            let decimal_point = left.ends_with(|c: char| c.is_ascii_digit())
                && after.starts_with(|c: char| c.is_ascii_digit());
            if !decimal_point && looks_like_expense(after) {
                if let Some(expense) = parse_expense(left) {
                    expenses.push(expense);
                    start = dot + 1;
                }
            }
        }
        expenses.push(parse_expense(&line[start..]).ok_or(expenses.len() + 1)?);
    }
    if expenses.is_empty() {
        Err(1)
    } else {
        Ok(expenses)
    }
}

fn looks_like_expense(text: &str) -> bool {
    let (units, tail) = leading_digits(without_currency(text));
    !units.is_empty() && tail.trim_start().starts_with(is_separator)
}

fn without_currency(text: &str) -> &str {
    let text = text.trim();
    text.strip_prefix("R$").unwrap_or(text).trim_start()
}

fn parse_expense(text: &str) -> Option<Expense> {
    let text = text.trim();
    let mut date = None;
    let mut rest = text;
    if let Some(prefix) = text.get(..10) {
        if let Some(format) = date_format(prefix) {
            date = Some(parse_date(prefix, format)?);
            let tail = &text[10..];
            if !tail.starts_with(|c: char| c.is_whitespace() || is_separator(c)) {
                return None;
            }
            let tail = tail.trim_start();
            rest = tail.strip_prefix(is_separator).unwrap_or(tail).trim_start();
        }
    }
    if let Some((head, field)) = rest.rsplit_once(['|', ',', ';', ':']) {
        let field = field.trim();
        if let Some(format) = date_format(field) {
            if date.is_some() {
                return None;
            }
            date = Some(parse_date(field, format)?);
            rest = head.trim_end();
        }
    }
    let (units, tail) = leading_digits(without_currency(rest));
    let units: i64 = units.parse().ok()?;

    // No espaço entre os dígitos, vírgula e ponto podem fazer parte do valor.
    let mut fraction = 0;
    let mut fields = tail.trim_start();
    if let Some(after_point) = tail.strip_prefix([',', '.']) {
        let (digits, after_digits) = leading_digits(after_point);
        if !digits.is_empty() && after_digits.trim_start().starts_with(is_separator) {
            fraction = match digits.len() {
                1 => digits.parse::<i64>().ok()? * 10,
                2 => digits.parse().ok()?,
                _ => return None,
            };
            fields = after_digits.trim_start();
        }
    }

    let first = fields
        .chars()
        .next()
        .filter(|character| is_separator(*character))?;
    let fields = &fields[first.len_utf8()..];
    let (category, description) = if first == '|' {
        fields
            .split_once('|')
            .or_else(|| fields.split_once(is_separator))?
    } else {
        fields.split_once(is_separator)?
    };
    let category = category.trim();
    let description = description.trim();
    if category.chars().count() > 26 || description.is_empty() || description.chars().count() > 250
    {
        return None;
    }
    let amount = units.checked_mul(100)?.checked_add(fraction)?;
    if !(1..=999_999_999).contains(&amount) {
        return None;
    }
    Some(Expense {
        amount,
        category: if category.is_empty() {
            "Sem categoria"
        } else {
            category
        }
        .to_owned(),
        description: description.to_owned(),
        date,
    })
}

fn date_format(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    if bytes.len() != 10
        || !bytes
            .iter()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'/' | b'-'))
    {
        return None;
    }
    match (bytes[2], bytes[5], bytes[4], bytes[7]) {
        (b'/', b'/', _, _) => Some("%d/%m/%Y"),
        (_, _, b'-', b'-') => Some("%Y-%m-%d"),
        _ => None,
    }
}

fn parse_date(text: &str, format: &str) -> Option<NaiveDate> {
    let date = NaiveDate::parse_from_str(text, format).ok()?;
    (1900..9999).contains(&date.year()).then_some(date)
}

fn requested_day(text: &str) -> Option<NaiveDate> {
    let (command, date) = text.split_once(char::is_whitespace)?;
    let command = command.trim_start_matches('/').to_lowercase();
    if !matches!(
        command.as_str(),
        "relatório" | "relatorio" | "diário" | "diario"
    ) {
        return None;
    }
    let date = date.trim();
    parse_date(date, date_format(date)?)
}

fn leading_digits(text: &str) -> (&str, &str) {
    let end = text.bytes().take_while(u8::is_ascii_digit).count();
    text.split_at(end)
}

fn is_separator(character: char) -> bool {
    character.is_ascii_punctuation() || matches!(character, '–' | '—' | '·' | '•')
}

#[cfg(test)]
mod tests {
    use super::{Menu, menu_for, parse_expense, parse_expenses, requested_day};
    use chrono::NaiveDate;

    #[test]
    fn accepts_past_and_future_dates_in_the_same_message() {
        let entries = parse_expenses(
            "03/12/2026 | 23,90 | Compras | Perfume\n\
             15,50, Alimentação, Almoço, 2027-01-20\n\
             42,90, Mercado, Compra de hoje",
        )
        .unwrap();
        assert_eq!(entries[0].date, NaiveDate::from_ymd_opt(2026, 12, 3));
        assert_eq!(entries[1].date, NaiveDate::from_ymd_opt(2027, 1, 20));
        assert_eq!(entries[1].description, "Almoço");
        assert_eq!(entries[2].date, None);
        assert!(parse_expense("31/02/2026 | 23,90 | Compras | Perfume").is_none());
        assert!(parse_expense("23,90, Compras, Perfume, 2027-02-31").is_none());
        assert_eq!(menu_for("mostre os gastos futuros"), Menu::Future);
        let summary = super::expense_summary(
            NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(),
            NaiveDate::from_ymd_opt(2026, 12, 15).unwrap(),
            &entries,
        )
        .join("\n");
        assert!(summary.contains("📅 Futuro · 20/01/2027"));
        assert!(summary.contains("Até hoje: R$ 66,80 · Futuros: R$ 15,50"));
    }

    #[test]
    fn reads_the_dated_expense_and_direct_report_request() {
        let date = NaiveDate::from_ymd_opt(2026, 12, 10).unwrap();
        let expense = parse_expense("10/12/2026 · R$ 85,00 · estoque · produtos diversos").unwrap();
        assert_eq!(expense.date, Some(date));
        assert_eq!(expense.amount, 8500);
        assert_eq!(requested_day("Relatório 10/12/2026"), Some(date));
        assert_eq!(requested_day("/diario 2026-12-10"), Some(date));
        assert_eq!(requested_day("relatório 31/02/2026"), None);
    }

    #[test]
    fn accepts_batches_without_splitting_decimal_points_or_abbreviations() {
        let batch = parse_expenses(
            "23,90, compras, perfume\n15,50, alimentação, almoço. 120.00, transporte, combustível\
             \n32.00.alimentação.Café no Sr. João.27,80,limpeza,embalagem de 1.5 L",
        )
        .unwrap();
        assert_eq!(
            batch
                .iter()
                .map(|expense| expense.amount)
                .collect::<Vec<_>>(),
            [2390, 1550, 12000, 3200, 2780]
        );
        assert_eq!(batch[3].description, "Café no Sr. João");
        assert_eq!(batch[4].description, "embalagem de 1.5 L");
        assert_eq!(
            parse_expenses("23,90, compras, perfume\nfaltou o valor").err(),
            Some(2)
        );
        let thirty_lines = vec!["23,90, compras, perfume"; 30].join("\n");
        assert_eq!(parse_expenses(&thirty_lines).unwrap().len(), 30);
    }

    #[test]
    fn suggests_menus_from_whole_words_with_or_without_accents() {
        assert_eq!(menu_for("Quero ver o meu RELATÓRIO!"), Menu::Report);
        assert_eq!(menu_for("Me mostra os graficos"), Menu::Report);
        assert_eq!(menu_for("Novo Registro, por favor"), Menu::Register);
        assert_eq!(menu_for("registro ou gráfico?"), Menu::Main);
        assert_eq!(menu_for("/start exemplo"), Menu::Main);
        assert_eq!(menu_for("infográfico"), Menu::Unknown);
        assert_eq!(menu_for("bom dia"), Menu::Unknown);
        assert_eq!(
            parse_expense("42,90, Mercado, Papel para gráfico")
                .unwrap()
                .description,
            "Papel para gráfico"
        );
    }

    #[test]
    fn distinguishes_decimal_marks_from_field_separators() {
        for text in [
            "42,90, Mercado, Compra, da semana",
            "42.90. Mercado. Compra, da semana",
            "42,90: Mercado: Compra, da semana",
            "42.9; Mercado; Compra, da semana",
            "42,90/Mercado/Compra, da semana",
            "R$ 42,90 | Mercado | Compra, da semana",
            "42,90 — Mercado · Compra, da semana",
            "42,90, Mercado; Compra, da semana",
        ] {
            let expense = parse_expense(text).unwrap_or_else(|| panic!("{text}"));
            assert_eq!(expense.amount, 4290, "{text}");
            assert_eq!(expense.category, "Mercado", "{text}");
            assert_eq!(expense.description, "Compra, da semana", "{text}");
        }
        assert_eq!(parse_expense("42, Mercado, Compra").unwrap().amount, 4200);
        assert_eq!(
            parse_expense("42,90 | Saúde/Bem-estar | Compra")
                .unwrap()
                .category,
            "Saúde/Bem-estar"
        );
        assert!(parse_expense("1.234,56 | Mercado | Compra").is_none());
        assert!(parse_expense("42,90, Mercado").is_none());
        assert!(parse_expense("42,90; Mercado; ").is_none());
    }
}

fn button(label: &str, data: impl Into<String>) -> InlineKeyboardButton {
    InlineKeyboardButton::callback(label, data)
}

async fn send_menu(bot: &Bot, chat: ChatId, text: &str) -> Result<()> {
    bot.send_message(chat, text)
        .reply_markup(InlineKeyboardMarkup::new([
            vec![
                button("Registrar gasto", "new"),
                button("Gerar relatório", "periods"),
            ],
            vec![button("📅 Gastos futuros", "f:0")],
        ]))
        .await?;
    Ok(())
}

fn today() -> NaiveDate {
    Utc::now().with_timezone(&Sao_Paulo).date_naive()
}

fn report_key(period: Period, chart: Chart, date: NaiveDate) -> String {
    format!("r:{}:{}:{date}", period.code(), chart.code())
}

fn detail_key(period: Period, date: NaiveDate, grouped: bool, page: u32) -> String {
    let view = if grouped { "g" } else { "i" };
    format!("t:{}:{view}:{date}:{page}", period.code())
}

async fn send_periods(bot: &Bot, chat: ChatId) -> Result<()> {
    let date = today();
    let option = |label, period| button(label, report_key(period, Chart::Bars, date));
    bot.send_message(
        chat,
        "Qual período você quer consultar?\nPara uma data específica, envie: relatório 10/12/2026",
    )
    .reply_markup(InlineKeyboardMarkup::new([
        vec![
            option("Diário", Period::Day),
            option("Semanal", Period::Week),
        ],
        vec![
            option("Mensal", Period::Month),
            option("Anual", Period::Year),
        ],
        vec![
            button("📅 Gastos futuros", "f:0"),
            button("Menu principal", "menu"),
        ],
    ]))
    .await?;
    Ok(())
}

async fn send_report(
    bot: &Bot,
    chat: ChatId,
    store: &Store,
    period: Period,
    chart: Chart,
    date: NaiveDate,
) -> Result<()> {
    let start = period.start(date);
    let next = period.next(start);
    let end = next - Days::new(1);
    bot.send_chat_action(chat, ChatAction::UploadPhoto).await?;
    let totals = store.totals(chat.0, start, end.min(today())).await?;
    let (summary, png) =
        tokio::task::spawn_blocking(move || report::make(period, chart, start, end, totals))
            .await??;
    let views = vec![
        button("Barras", report_key(period, Chart::Bars, start)),
        button("Pizza", report_key(period, Chart::Pie, start)),
        button(
            "Barras contínuas",
            report_key(period, Chart::Continuous, start),
        ),
    ];
    let mut navigation = vec![button(
        "Anterior",
        report_key(period, chart, start - Days::new(1)),
    )];
    if next <= today() {
        navigation.push(button("Próximo", report_key(period, chart, next)));
    }
    navigation.push(button("Períodos", "periods"));
    let details = vec![
        button("Acumulado", report_key(period, Chart::Accumulated, start)),
        button(
            "Tabela por data e item",
            detail_key(period, start, false, 0),
        ),
    ];
    let mut period_options = vec![button("📅 Gastos futuros", "f:0")];
    match period {
        Period::Month => period_options.push(button(
            "Por semana",
            report_key(Period::MonthByWeek, chart, start),
        )),
        Period::MonthByWeek => {
            period_options.push(button("Por dia", report_key(Period::Month, chart, start)))
        }
        _ => {}
    }
    let keyboard = InlineKeyboardMarkup::new([views, details, period_options, navigation]);
    let long_report = summary.encode_utf16().count() > 1024;
    let caption = if long_report {
        summary.lines().take(2).collect::<Vec<_>>().join("\n")
    } else {
        summary.clone()
    };
    bot.send_photo(chat, InputFile::memory(png).file_name("gastos.png"))
        .caption(caption)
        .reply_markup(keyboard)
        .await?;
    if long_report {
        bot.send_message(chat, summary).await?;
    }
    Ok(())
}

async fn send_detail(
    bot: &Bot,
    chat: ChatId,
    store: &Store,
    period: Period,
    date: NaiveDate,
    kind: DetailKind,
    page: u32,
) -> Result<()> {
    let (start, end) = if kind == DetailKind::Future {
        (
            today() + Days::new(1),
            NaiveDate::from_ymd_opt(9998, 12, 31).unwrap(),
        )
    } else {
        let start = period.start(date);
        (start, (period.next(start) - Days::new(1)).min(today()))
    };
    bot.send_chat_action(chat, ChatAction::UploadPhoto).await?;
    let rows = store.details(chat.0, start, end, kind, page).await?;
    let key = |page| {
        if kind == DetailKind::Future {
            format!("f:{page}")
        } else {
            detail_key(period, start, kind == DetailKind::Grouped, page)
        }
    };
    let mut navigation = Vec::new();
    if page > 0 {
        navigation.push(button("Anterior", key(page - 1)));
    }
    if let Some(next) = page.checked_add(1) {
        if rows
            .first()
            .is_some_and(|row| i64::from(next) * (TABLE_PAGE_SIZE as i64) < row.row_count)
        {
            navigation.push(button("Próxima", key(next)));
        }
    }
    let keyboard = if kind == DetailKind::Future {
        navigation.push(button("Voltar aos relatórios", "periods"));
        InlineKeyboardMarkup::new([navigation])
    } else {
        navigation.push(button(
            "Voltar aos gráficos",
            report_key(period, Chart::Bars, start),
        ));
        let views = vec![
            button("Lançamentos por data", detail_key(period, start, false, 0)),
            button("Totais por item", detail_key(period, start, true, 0)),
        ];
        InlineKeyboardMarkup::new([views, navigation])
    };
    let full_labels: Vec<_> = rows
        .iter()
        .enumerate()
        .filter(|(_, row)| row.description.chars().count() > 33)
        .map(|(index, row)| {
            format!(
                "{}. {} · {}: {} · {}",
                page as usize * TABLE_PAGE_SIZE + index + 1,
                if kind == DetailKind::Grouped {
                    "Total por item"
                } else {
                    row.date.as_str()
                },
                row.category,
                row.description,
                brl(row.amount)
            )
        })
        .collect();
    let (summary, png) =
        tokio::task::spawn_blocking(move || report::detail_table(start, end, &rows, kind, page))
            .await??;
    bot.send_photo(chat, InputFile::memory(png).file_name("tabela-gastos.png"))
        .caption(summary)
        .reply_markup(keyboard)
        .await?;
    if !full_labels.is_empty() {
        bot.send_message(chat, full_labels.join("\n")).await?;
    }
    Ok(())
}
