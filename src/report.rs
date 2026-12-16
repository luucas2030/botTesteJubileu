use crate::store::{DetailKind, DetailRow, TABLE_PAGE_SIZE, Totals};
use anyhow::Result;
use chrono::{Datelike, Days, Months, NaiveDate};
use image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
use plotters::coord::Shift;
use plotters::prelude::*;
use plotters::style::text_anchor::{HPos, Pos, VPos};

const NAVY: RGBColor = RGBColor(11, 25, 46);
const PANEL: RGBColor = RGBColor(19, 40, 68);
const ORANGE: RGBColor = RGBColor(255, 155, 69);
const INK: RGBColor = RGBColor(245, 248, 255);
const MUTED: RGBColor = RGBColor(184, 204, 228);
const GRID: RGBColor = RGBColor(62, 87, 119);
const MONTHS: [&str; 12] = [
    "Jan", "Fev", "Mar", "Abr", "Mai", "Jun", "Jul", "Ago", "Set", "Out", "Nov", "Dez",
];
const PIE_COLORS: [RGBColor; 7] = [
    ORANGE,
    RGBColor(108, 171, 240),
    RGBColor(255, 204, 146),
    RGBColor(67, 115, 174),
    RGBColor(213, 106, 49),
    RGBColor(170, 214, 250),
    RGBColor(136, 152, 184),
];

#[derive(Clone, Copy)]
pub enum Period {
    Day,
    Week,
    Month,
    MonthByWeek,
    Year,
}

impl Period {
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "d" => Some(Self::Day),
            "w" => Some(Self::Week),
            "m" => Some(Self::Month),
            "mw" => Some(Self::MonthByWeek),
            "y" => Some(Self::Year),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Day => "d",
            Self::Week => "w",
            Self::Month => "m",
            Self::MonthByWeek => "mw",
            Self::Year => "y",
        }
    }

    pub fn start(self, date: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => date,
            Self::Week => date - Days::new(date.weekday().num_days_from_monday().into()),
            Self::Month | Self::MonthByWeek => date.with_day(1).unwrap(),
            Self::Year => date.with_day(1).unwrap().with_month(1).unwrap(),
        }
    }

    pub fn next(self, start: NaiveDate) -> NaiveDate {
        match self {
            Self::Day => start + Days::new(1),
            Self::Week => start + Days::new(7),
            Self::Month | Self::MonthByWeek => start + Months::new(1),
            Self::Year => start + Months::new(12),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Chart {
    Bars,
    Pie,
    Continuous,
    Accumulated,
}

impl Chart {
    pub fn parse(code: &str) -> Option<Self> {
        match code {
            "b" => Some(Self::Bars),
            "p" => Some(Self::Pie),
            "c" => Some(Self::Continuous),
            "a" => Some(Self::Accumulated),
            _ => None,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Bars => "b",
            Self::Pie => "p",
            Self::Continuous => "c",
            Self::Accumulated => "a",
        }
    }
}

pub fn brl(cents: i64) -> String {
    format!("R$ {},{:02}", cents / 100, cents % 100)
}

pub fn make(
    period: Period,
    chart: Chart,
    start: NaiveDate,
    end: NaiveDate,
    totals: Totals,
) -> Result<(String, Vec<u8>)> {
    let total: i64 = totals.days.iter().map(|day| day.1).sum();
    let count: i64 = totals.days.iter().map(|day| day.2).sum();
    let purchases = if count == 1 { "compra" } else { "compras" };
    let range = format!("{} a {}", start.format("%d/%m/%Y"), end.format("%d/%m/%Y"));
    let amount_and_count = format!("Total: {} · {count} {purchases}", brl(total));
    let mut summary = format!("{range}\n{amount_and_count}");
    if count == 0 {
        summary.push_str("\nSem gastos no período.");
    }

    let mut intervals = Vec::new();
    let mut week_ranges = Vec::new();
    let mut from = start;
    while count > 0 && from <= end {
        let until = match period {
            Period::Day | Period::Week | Period::Month => from + Days::new(1),
            Period::MonthByWeek => {
                from + Days::new(7 - u64::from(from.weekday().num_days_from_monday()))
            }
            Period::Year => from + Months::new(1),
        }
        .min(end + Days::new(1));
        let amount = totals
            .days
            .iter()
            .filter(|day| from <= day.0 && day.0 < until)
            .map(|day| day.1)
            .sum();
        let purchases: i64 = totals
            .days
            .iter()
            .filter(|day| from <= day.0 && day.0 < until)
            .map(|day| day.2)
            .sum();
        let label = match period {
            Period::Year => from.format("%m/%Y").to_string(),
            Period::MonthByWeek => format!(
                "Semana {} {}",
                intervals.len() + 1,
                MONTHS[start.month0() as usize]
            ),
            _ => from.format("%d/%m").to_string(),
        };
        if matches!(period, Period::MonthByWeek) {
            let dates = format!(
                "{} a {}",
                from.format("%d/%m"),
                (until - Days::new(1)).format("%d/%m")
            );
            summary.push_str(&format!(
                "\n{label} ({dates}): {} · {purchases}",
                brl(amount)
            ));
            week_ranges.push(dates);
        } else {
            summary.push_str(&format!("\n{label}: {} · {purchases}", brl(amount)));
        }
        let axis_label = match period {
            Period::Month => from.format("%d").to_string(),
            _ => label,
        };
        intervals.push((axis_label, amount));
        from = until;
    }

    let png = card("Relatório de gastos", range, amount_and_count, |panel| {
        if count == 0 {
            panel.draw(&Text::new(
                "Sem gastos no período.",
                (32, 48),
                ("sans-serif", 28).into_font().color(&INK),
            ))?;
        } else {
            match chart {
                Chart::Bars | Chart::Continuous | Chart::Accumulated => {
                    let accumulated = matches!(chart, Chart::Accumulated);
                    if accumulated {
                        let mut running = 0;
                        for (_, amount) in &mut intervals {
                            running += *amount;
                            *amount = running;
                        }
                    }
                    let peak = intervals.iter().map(|x| x.1).max().unwrap_or(1);
                    let caption = if accumulated {
                        "Gasto acumulado"
                    } else {
                        match period {
                            Period::Day | Period::Week | Period::Month => "Gastos por dia",
                            Period::MonthByWeek => "Gastos por semana",
                            Period::Year => "Gastos por mês",
                        }
                    };
                    let monthly_daily = matches!(period, Period::Month);
                    let monthly_weekly = matches!(period, Period::MonthByWeek);
                    let mut axes = ChartBuilder::on(panel)
                        .caption(caption, ("sans-serif", 27).into_font().color(&INK))
                        .margin(22)
                        .x_label_area_size(if monthly_weekly { 56 } else { 50 })
                        .y_label_area_size(110)
                        .build_cartesian_2d(
                            (0..intervals.len()).into_segmented(),
                            0..(peak + peak / 10 + 1),
                        )?;
                    let mut mesh = axes.configure_mesh();
                    if monthly_daily {
                        mesh.x_desc("Dia do mês");
                    }
                    mesh.disable_x_mesh()
                        .axis_style(MUTED)
                        .bold_line_style(GRID)
                        .max_light_lines(1)
                        .label_style(
                            ("sans-serif", if monthly_daily { 14 } else { 17 })
                                .into_font()
                                .color(&INK),
                        )
                        .x_labels(intervals.len() + 1)
                        .x_label_formatter(&|segment| {
                            if monthly_weekly {
                                return String::new();
                            }
                            match segment {
                                SegmentValue::CenterOf(i) | SegmentValue::Exact(i) => intervals
                                    .get(*i)
                                    .map(|pair| pair.0.clone())
                                    .unwrap_or_default(),
                                SegmentValue::Last => String::new(),
                            }
                        })
                        .y_label_formatter(&|cents| brl(*cents))
                        .draw()?;
                    if monthly_weekly {
                        let plot = axes.plotting_area();
                        let (left, top) = panel.get_base_pixel();
                        let anchor = Pos::new(HPos::Center, VPos::Top);
                        let label_style = ("sans-serif", 17).into_font().color(&INK).pos(anchor);
                        let date_style = ("sans-serif", 14)
                            .into_font()
                            .color(&MUTED.mix(0.72))
                            .pos(anchor);
                        for (index, (label, _)) in intervals.iter().enumerate() {
                            let (x, y) = plot.map_coordinate(&(SegmentValue::CenterOf(index), 0));
                            panel.draw(&Text::new(
                                label.as_str(),
                                (x - left, y - top + 10),
                                label_style.clone(),
                            ))?;
                            panel.draw(&Text::new(
                                week_ranges[index].as_str(),
                                (x - left, y - top + 31),
                                date_style.clone(),
                            ))?;
                        }
                    }
                    if accumulated {
                        let points = intervals
                            .iter()
                            .enumerate()
                            .map(|(index, (_, amount))| (SegmentValue::CenterOf(index), *amount));
                        axes.draw_series(std::iter::once(PathElement::new(
                            points.clone().collect::<Vec<_>>(),
                            ORANGE.stroke_width(4),
                        )))?;
                        axes.draw_series(
                            points.map(|point| Circle::new(point, 6, ORANGE.filled())),
                        )?;
                    } else {
                        let margin = if matches!(chart, Chart::Continuous) {
                            0
                        } else if monthly_daily {
                            3
                        } else {
                            8
                        };
                        axes.draw_series(
                            Histogram::vertical(&axes)
                                .margin(margin)
                                .style(ORANGE.filled())
                                .data(
                                    intervals
                                        .iter()
                                        .enumerate()
                                        .map(|(index, row)| (index, row.1)),
                                ),
                        )?;
                    }
                }
                Chart::Pie => {
                    panel.draw(&Text::new(
                        "Gastos por categoria",
                        (32, 20),
                        ("sans-serif", 27).into_font().color(&INK),
                    ))?;
                    let mut categories = totals.categories;
                    let category_count = categories.len();
                    if categories.len() > 7 {
                        let rest = categories.split_off(6).iter().map(|entry| entry.1).sum();
                        categories.push(("Demais categorias".into(), rest));
                    }
                    let sizes: Vec<_> = categories.iter().map(|entry| entry.1 as f64).collect();
                    let labels = vec![""; categories.len()];
                    let mut pie = Pie::new(
                        &(250, 244),
                        &158.0,
                        &sizes,
                        &PIE_COLORS[..sizes.len()],
                        &labels,
                    );
                    pie.donut_hole(83.0);
                    panel.draw(&pie)?;
                    panel.draw(&Text::new(
                        format!("{category_count} categorias"),
                        (175, 227),
                        ("sans-serif", 18).into_font().color(&INK),
                    ))?;
                    for (index, (category, amount)) in categories.iter().enumerate() {
                        let y = 85 + 45 * index as i32;
                        panel.draw(&Rectangle::new(
                            [(455, y), (472, y + 17)],
                            PIE_COLORS[index].filled(),
                        ))?;
                        panel.draw(&Text::new(
                            format!(
                                "{category}: {} ({:.1}%)",
                                brl(*amount),
                                100.0 * *amount as f64 / total as f64
                            ),
                            (489, y),
                            ("sans-serif", 18).into_font().color(&INK),
                        ))?;
                    }
                }
            }
        }
        Ok(())
    })?;
    Ok((summary, png))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monthly_report_keeps_each_expense_on_its_own_date() -> Result<()> {
        let date = |day| NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
        let totals = || Totals {
            days: vec![(date(10), 8500, 1), (date(11), 5000, 2)],
            categories: vec![("Estoque".into(), 13500)],
        };
        let (daily, _) = make(Period::Month, Chart::Bars, date(1), date(31), totals())?;
        assert_eq!(daily.lines().count(), 33);
        assert!(daily.contains("\n10/12: R$ 85,00 · 1\n11/12: R$ 50,00 · 2"));
        assert!(daily.contains("\n31/12: R$ 0,00 · 0"));
        let (weekly, _) = make(
            Period::MonthByWeek,
            Chart::Bars,
            date(1),
            date(31),
            totals(),
        )?;
        assert!(weekly.contains("\nSemana 1 Dez (01/12 a 06/12): R$ 0,00 · 0"));
        assert!(weekly.contains("\nSemana 2 Dez (07/12 a 13/12): R$ 135,00 · 3"));
        assert!(weekly.contains("\nSemana 5 Dez (28/12 a 31/12): R$ 0,00 · 0"));
        assert!(!weekly.contains("\n10/12:"));
        Ok(())
    }
}

pub fn detail_table(
    start: NaiveDate,
    end: NaiveDate,
    rows: &[DetailRow],
    kind: DetailKind,
    page: u32,
) -> Result<(String, Vec<u8>)> {
    let future = kind == DetailKind::Future;
    let by_date = kind != DetailKind::Grouped;
    let range = if future {
        format!("A partir de {}", start.format("%d/%m/%Y"))
    } else if start == end {
        start.format("%d/%m/%Y").to_string()
    } else {
        format!("{} a {}", start.format("%d/%m/%Y"), end.format("%d/%m/%Y"))
    };
    let pages = rows
        .first()
        .map_or(1, |row| (row.row_count as usize).div_ceil(TABLE_PAGE_SIZE));
    let page_number = u64::from(page) + 1;
    let title = match kind {
        DetailKind::Grouped => "Total por item",
        DetailKind::Individual => "Lançamentos por data",
        DetailKind::Future => "Gastos futuros",
    };
    let total = brl(rows.first().map_or(0, |row| row.period_total));
    let total_label = if future {
        "Total previsto"
    } else {
        "Total geral"
    };
    let mut summary =
        format!("{title}\n{range} · {total_label}: {total}\nPágina {page_number} de {pages}");
    let empty = if future {
        "Nenhum gasto futuro nesta página."
    } else {
        "Nenhum gasto nesta página."
    };
    let png = card(title, range, format!("{total_label}: {total}"), |panel| {
        if rows.is_empty() {
            panel.draw(&Text::new(
                empty,
                (30, 40),
                ("sans-serif", 24).into_font().color(&INK),
            ))?;
            return Ok(());
        }
        panel.draw(&Rectangle::new([(20, 17), (940, 60)], NAVY.filled()))?;
        for (name, x) in [
            (
                if by_date {
                    "Data / total do dia"
                } else {
                    "Grupo / subtotal"
                },
                34,
            ),
            (if by_date { "Item / categoria" } else { "Item" }, 278),
            (if by_date { "" } else { "Qtde." }, 746),
            (if future { "Previsto" } else { "Valor" }, 820),
        ] {
            panel.draw(&Text::new(
                name,
                (x, 29),
                ("sans-serif", 19).into_font().color(&ORANGE),
            ))?;
        }
        for (index, row) in rows.iter().enumerate() {
            let y = 64 + index as i32 * 47;
            if index % 2 == 0 {
                panel.draw(&Rectangle::new(
                    [(20, y), (940, y + 46)],
                    NAVY.mix(0.5).filled(),
                ))?;
            }
            let description = if row.description.chars().count() > 33 {
                format!("{}…", row.description.chars().take(32).collect::<String>())
            } else {
                row.description.clone()
            };
            let (heading, subheading, color, count) = if by_date {
                let date: NaiveDate = row.date.parse()?;
                (
                    date.format("%d/%m/%Y").to_string(),
                    brl(row.day_total),
                    ORANGE,
                    String::new(),
                )
            } else {
                (
                    row.category.clone(),
                    brl(row.category_total),
                    INK,
                    row.count.to_string(),
                )
            };
            let mut columns = vec![
                (heading, 34, 5, color),
                (subheading, 34, 25, MUTED),
                (description, 278, if by_date { 5 } else { 15 }, INK),
                (count, 746, 15, MUTED),
                (brl(row.amount), 820, 15, ORANGE),
            ];
            if by_date {
                columns.push((row.category.clone(), 278, 25, MUTED));
                if index > 0 && rows[index - 1].date != row.date {
                    panel.draw(&PathElement::new(
                        vec![(20, y), (940, y)],
                        GRID.stroke_width(2),
                    ))?;
                }
            }
            for (value, x, offset, color) in columns {
                panel.draw(&Text::new(
                    value,
                    (x, y + offset),
                    ("sans-serif", 17).into_font().color(&color),
                ))?;
            }
        }
        panel.draw(&Text::new(
            format!("Página {page_number} de {pages}"),
            (34, 409),
            ("sans-serif", 16).into_font().color(&MUTED),
        ))?;
        Ok(())
    })?;
    if rows.is_empty() {
        summary.push('\n');
        summary.push_str(empty);
    }
    Ok((summary, png))
}

fn card(
    title: &str,
    range: String,
    amount: String,
    draw: impl FnOnce(&DrawingArea<BitMapBackend<'_>, Shift>) -> Result<()>,
) -> Result<Vec<u8>> {
    let mut pixels = vec![0; 960 * 560 * 3];
    {
        let root = BitMapBackend::with_buffer(&mut pixels, (960, 560)).into_drawing_area();
        root.fill(&NAVY)?;
        let (header, panel) = root.split_vertically(110);
        header.draw(&Rectangle::new([(0, 0), (960, 5)], ORANGE.filled()))?;
        header.draw(&Rectangle::new([(465, 23), (931, 94)], PANEL.filled()))?;
        header.draw(&Text::new(
            title,
            (32, 22),
            ("sans-serif", 30).into_font().color(&ORANGE),
        ))?;
        header.draw(&Text::new(
            range,
            (33, 68),
            ("sans-serif", 20).into_font().color(&MUTED),
        ))?;
        header.draw(&Text::new(
            amount,
            (490, 48),
            ("sans-serif", 24).into_font().color(&INK),
        ))?;
        panel.fill(&PANEL)?;
        draw(&panel)?;
        root.present()?;
    }
    let mut png = Vec::new();
    PngEncoder::new(&mut png).write_image(&pixels, 960, 560, ExtendedColorType::Rgb8)?;
    Ok(png)
}
