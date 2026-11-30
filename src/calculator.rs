use crate::{
    domain::{Draw, Form, Game, Money, Outcome, Ticket},
    games::{
        forms::manual::{EntryNumbers, EntrySchema},
        kl8, settle_ticket,
    },
    store::RecordedDraw,
};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Calculation {
    draw: RecordedDraw,
    count: usize,
    multiplier: u8,
    cost: Money,
    wins: usize,
    total_prize: Option<Money>,
    known_prize: Money,
    pending: usize,
    grades: Vec<GradeTotal>,
    rows: Vec<CheckedTicket>,
}

#[derive(Serialize, Default)]
struct GradeTotal {
    label: String,
    count: usize,
    known: Money,
    pending: usize,
}

#[derive(Serialize)]
struct CheckedTicket {
    ticket: Ticket,
    outcome: Outcome,
}

pub fn calculate(
    play: &str,
    form: Form,
    schema: &EntrySchema,
    entry: Vec<EntryNumbers>,
    multiplier: u8,
    draw: RecordedDraw,
) -> anyhow::Result<Calculation> {
    anyhow::ensure!((1..=99).contains(&multiplier), "倍数须为 1 至 99 的整数。");
    let game = draw.draw.game;
    let tickets = schema.tickets(game, form, entry)?;
    let mut wins = 0;
    let mut pending = 0;
    let mut known_prize = 0;
    let mut grades = BTreeMap::new();
    let rows = tickets
        .into_iter()
        .map(|ticket| {
            let outcome = settle_ticket(game, play, &ticket, &draw.draw);
            if let Some(grade) = &outcome.grade {
                wins += 1;
                let total = grades.entry(grade.clone()).or_insert_with(|| GradeTotal {
                    label: grade.clone(),
                    ..GradeTotal::default()
                });
                total.count += 1;
                if let Some(value) = outcome.prize {
                    let value = value * Money::from(multiplier);
                    total.known += value;
                    known_prize += value;
                } else {
                    total.pending += 1;
                    pending += 1;
                }
            }
            CheckedTicket { ticket, outcome }
        })
        .collect::<Vec<_>>();
    let count = rows.len();
    let mut ordered = Vec::with_capacity(grades.len());
    for rule in guide(game, play, Some(&draw.draw)).tiers {
        if let Some(total) = grades.remove(&rule.label) {
            ordered.push(total);
        }
    }
    ordered.extend(grades.into_values());
    Ok(Calculation {
        draw,
        count,
        multiplier,
        cost: count as Money * schema.unit_cost * Money::from(multiplier),
        wins,
        total_prize: (pending == 0).then_some(known_prize),
        known_prize,
        pending,
        grades: ordered,
        rows,
    })
}

#[derive(Serialize)]
pub struct Guide {
    summary: String,
    note: Option<&'static str>,
    source: &'static str,
    tiers: Vec<Tier>,
}

#[derive(Serialize)]
struct Tier {
    label: String,
    condition: String,
}

fn numbered(conditions: &[&str]) -> Vec<Tier> {
    let names = ["一", "二", "三", "四", "五", "六", "七", "八", "九"];
    conditions
        .iter()
        .zip(names)
        .map(|(&condition, name)| Tier {
            label: format!("{name}等奖"),
            condition: condition.into(),
        })
        .collect()
}

pub fn guide(game: Game, play: &str, draw: Option<&Draw>) -> Guide {
    let mut note = None;
    let (summary, source, tiers) = match game {
        Game::Ssq => {
            let mut tiers = numbered(&[
                "6 红 + 蓝球",
                "6 红",
                "5 红 + 蓝球",
                "5 红，或 4 红 + 蓝球",
                "4 红，或 3 红 + 蓝球",
                "蓝球，且命中 0 至 2 个红球",
            ]);
            if draw.is_some_and(|draw| draw.prizes.contains_key("福运奖")) {
                tiers.push(Tier { label: "福运奖".into(), condition: "3 红，蓝球未中".into() });
            }
            (
                "每注选 6 个红球（01–33）和 1 个蓝球（01–16）。两区分别比对，红球顺序不限。".into(),
                "https://www.gdfc.org.cn/upload/d2/7c829b0424639b05e98b8814a4426c.pdf",
                tiers,
            )
        }
        Game::Dlt => {
            let old = draw.is_some_and(|draw| game.version(&draw.issue) == "dlt-original");
            note = Some(if play == "add" {
                "追加每注多 1 元。一、二等奖合计基本和追加奖金，其他奖级按基本奖金计算。"
            } else {
                "下表的两个数字分别表示前区和后区命中数。第 26014 期起由九个奖级改为七个奖级。"
            });
            let (conditions, source): (&[_], _) = if old {
                (&["5 + 2", "5 + 1", "5 + 0", "4 + 2", "4 + 1", "3 + 2", "4 + 0", "3 + 1 或 2 + 2", "3 + 0、2 + 1、1 + 2 或 0 + 2"],
                    "https://m.lottery.gov.cn/mltsz/jsq/index.html")
            } else {
                (&["5 + 2", "5 + 1", "5 + 0 或 4 + 2", "4 + 1", "4 + 0 或 3 + 2", "3 + 1 或 2 + 2", "3 + 0、2 + 1、1 + 2 或 0 + 2"],
                    "https://m.lottery.gov.cn/ksjz/m/yxgz_dlt/")
            };
            (
                format!("每注选前区 5 个（01–35）、后区 2 个（01–12）。各区顺序不限。{}", if old { "本期采用九奖级。" } else { "采用七奖级。" }),
                source,
                numbered(conditions),
            )
        }
        Game::Fc3d | Game::Pl3 => {
            let (label, summary, condition) = match play {
                "group3" => (
                    if game == Game::Fc3d { "组三" } else { "组选3" },
                    "三个数字里有一个重号，例如 112。开奖数字及重号一致即可，顺序不限。",
                    "数字及重号均相同",
                ),
                "group6" => (
                    if game == Game::Fc3d { "组六" } else { "组选6" },
                    "三个数字各不相同，例如 123。开奖数字齐全即可，顺序不限。",
                    "三个不同数字均相同",
                ),
                _ => ("直选", "由百位、十位和个位各选一个 0–9 的数字，可以有重号。", "三个位置全部相同"),
            };
            let source = if game == Game::Fc3d {
                "https://mzj.gz.gov.cn/gzfcw/gczn/fcsd/content/post_10037081.html"
            } else if play == "direct" {
                "https://www.gstc.org.cn/newsDetail/160700/75847"
            } else {
                "https://www.gstc.org.cn/newsDetail/080300/79671"
            };
            (summary.into(), source, vec![Tier { label: label.into(), condition: condition.into() }])
        }
        Game::Kl8 => {
            let pick = play[4..].parse::<usize>().unwrap();
            let tiers = (0..=pick).rev().filter(|&hits| kl8::wins(pick, hits)).map(|hits| Tier {
                label: format!("选{pick}中{hits}"),
                condition: if hits == 0 { "所选号码全部未开出".into() } else { format!("恰好命中 {hits} 个") },
            }).collect();
            (
                format!("每注从 01–80 选 {pick} 个号码，与当期摇出的 20 个号码比对。选七至选十全部未中也有对应奖级。"),
                "https://www.gdfc.org.cn/resource/2025/2025121901.pdf",
                tiers,
            )
        }
        Game::Pl5 => (
            "每注按万位到个位依次选 5 个数字，每位可选 0–9。".into(),
            "https://m.lottery.gov.cn/ksjz/plw/guize/",
            numbered(&["五个位置全部相同"]),
        ),
        Game::Qxc => (
            "前六位各选 0–9，末位选 0–14。每一位只与开奖号码的对应位置比对。".into(),
            "https://www.gstc.org.cn/newsDetail/030600/030604",
            numbered(&["七位全中", "前六位全中", "前六位命中 5 位 + 末位", "任意 5 位", "任意 4 位", "任意 3 位，或仅凭命中末位"]),
        ),
        Game::Qlc => (
            "每注从 01–30 选 7 个号码。开奖含 7 个基本号码和 1 个特别号码，特别号码直接在所选 7 个号码中核对。".into(),
            "https://www.gxcaipiao.com.cn/rule/qlc.html",
            numbered(&["7 个基本号码", "6 个基本号码 + 特别号码", "6 个基本号码", "5 个基本号码 + 特别号码", "5 个基本号码", "4 个基本号码 + 特别号码", "4 个基本号码"]),
        ),
    };
    Guide {
        summary,
        note,
        source,
        tiers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::forms::manual;
    use chrono::{NaiveDate, Utc};

    #[test]
    fn calculates_dlt_addition_and_preserves_unannounced_prizes() -> anyhow::Result<()> {
        let game = Game::Dlt;
        let form = Form::MultipleFront;
        let schema = manual::schema(game, "add", form)?;
        let entry = || {
            vec![
                EntryNumbers {
                    fixed: vec![],
                    pool: vec![1, 2, 3, 4, 5, 6],
                },
                EntryNumbers {
                    fixed: vec![],
                    pool: vec![1, 2],
                },
            ]
        };
        let mut row = RecordedDraw {
            draw: Draw {
                game,
                issue: "26014".into(),
                date: NaiveDate::from_ymd_opt(2026, 2, 2).unwrap(),
                main: vec![1, 2, 3, 4, 5],
                extra: vec![1, 2],
                special: None,
                prizes: BTreeMap::from([
                    ("一等奖".into(), 500_000_000),
                    ("三等奖".into(), 500_000),
                ]),
                source: String::new(),
                pool: None,
            },
            revision: 1,
            observed_at: Utc::now(),
        };

        let result = calculate("add", form, &schema, entry(), 1, row.clone())?;
        assert_eq!((result.count, result.wins, result.cost), (6, 6, 1800));
        assert_eq!(
            (result.pending, result.known_prize, result.total_prize),
            (1, 2_500_000, None)
        );
        assert_eq!(result.grades[0].label, "一等奖");
        row.draw.prizes.insert("一等奖(追加)".into(), 400_000_000);
        let result = calculate("add", form, &schema, entry(), 2, row.clone())?;
        assert_eq!((result.count, result.multiplier, result.cost), (6, 2, 3600));
        assert_eq!(result.total_prize, Some(1_805_000_000));
        assert_eq!(result.grades[0].known, 1_800_000_000);
        assert!(calculate("add", form, &schema, entry(), 0, row.clone()).is_err());
        assert_eq!(guide(game, "add", Some(&row.draw)).tiers.len(), 7);

        row.draw.issue = "26013".into();
        row.draw.prizes.insert("四等奖".into(), 30_000);
        assert_eq!(guide(game, "add", Some(&row.draw)).tiers.len(), 9);
        let result = calculate("add", form, &schema, entry(), 1, row)?;
        assert_eq!(result.total_prize, Some(900_150_000));
        assert_eq!(result.grades[1].label, "四等奖");
        Ok(())
    }
}
