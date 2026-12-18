use crate::{
    domain::{Form, Game, Money, StructureKind, Ticket},
    games::{
        forms::manual::{self, EntryNumbers, EntrySchema},
        kl8::PICK7_LARGE_PRESET_TICKETS,
        settle_ticket,
    },
    store::RecordedDraw,
};
use anyhow::ensure;
use serde::{Deserialize, Serialize};

const WINNING_PAGE_SIZE: usize = 12;
// Older saved tickets can exceed the current recommendation cost cap.
const MAX_SAVED_TICKETS: usize = 512;

#[derive(Deserialize)]
pub struct Purchase {
    pub game: Game,
    pub issue: String,
    pub play: String,
    pub form: Form,
    pub multiplier: u8,
    pub numbers: Numbers,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Numbers {
    Manual { groups: Vec<EntryNumbers> },
    Recommendation { tickets: Vec<Ticket> },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseCheck {
    count: usize,
    cost: Money,
    pub settlement: Option<Settlement>,
    #[serde(skip_serializing_if = "Option::is_none")]
    winning_page: Option<WinningPage>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settlement {
    pub revision: u32,
    pub wins: usize,
    pub known_prize: Money,
    pub prize: Option<Money>,
    draw: DrawNumbers,
}

#[derive(Serialize)]
struct DrawNumbers {
    main: Vec<u8>,
    extra: Vec<u8>,
    special: Option<u8>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WinningPage {
    offset: usize,
    page_size: usize,
    total: usize,
    rows: Vec<WinningRow>,
}

#[derive(Serialize)]
struct WinningRow {
    index: usize,
    ticket: Ticket,
    grade: String,
    prize: Option<Money>,
}

impl Purchase {
    pub fn check(
        self,
        draw: Option<RecordedDraw>,
        winning_offset: Option<usize>,
    ) -> anyhow::Result<PurchaseCheck> {
        let (game, play, multiplier) = (self.game, self.play.as_str(), self.multiplier);
        let issue_length = if game.sports_id().is_some() { 5 } else { 7 };
        ensure!(
            self.issue.len() == issue_length
                && self.issue.bytes().all(|digit| digit.is_ascii_digit())
                && !self.issue.ends_with("000"),
            "请填写有效的 {issue_length} 位期号。"
        );
        ensure!((1..=99).contains(&multiplier), "倍数须为 1 至 99 的整数。");
        let schema = manual::schema(game, play, self.form)?;

        let tickets = match self.numbers {
            Numbers::Manual { groups } => schema.tickets(game, self.form, groups)?,
            Numbers::Recommendation { tickets } => {
                let large_preset = game == Game::Kl8
                    && play == "pick7"
                    && self.form == Form::Dantuo
                    && tickets.len() == PICK7_LARGE_PRESET_TICKETS;
                ensure!(
                    large_preset || (1..=MAX_SAVED_TICKETS).contains(&tickets.len()),
                    "请选择实际购买的号码。"
                );
                let single = manual::schema(game, play, Form::Single)?;
                tickets
                    .into_iter()
                    .map(|ticket| validate_ticket(game, &single, ticket))
                    .collect::<Result<_, _>>()?
            }
        };

        let cost = tickets.len() as Money * schema.unit_cost * Money::from(multiplier);
        let mut winning_page = None;
        let settlement = draw.map(|row| {
            let mut wins = 0;
            let mut known_prize = 0;
            let mut complete = true;
            let mut winning_rows = Vec::new();
            for (index, ticket) in tickets.iter().enumerate() {
                let outcome = settle_ticket(game, play, ticket, &row.draw);
                if let Some(grade) = outcome.grade {
                    let prize = outcome.prize.map(|amount| amount * Money::from(multiplier));
                    if winning_offset.is_some_and(|offset| wins >= offset)
                        && winning_rows.len() < WINNING_PAGE_SIZE
                    {
                        winning_rows.push(WinningRow {
                            index: index + 1,
                            ticket: ticket.clone(),
                            grade,
                            prize,
                        });
                    }
                    wins += 1;
                    if let Some(prize) = prize {
                        known_prize += prize;
                    } else {
                        complete = false;
                    }
                }
            }
            winning_page = winning_offset.map(|offset| WinningPage {
                offset,
                page_size: WINNING_PAGE_SIZE,
                total: wins,
                rows: winning_rows,
            });
            Settlement {
                revision: row.revision,
                wins: wins * usize::from(multiplier),
                known_prize,
                prize: complete.then_some(known_prize),
                draw: DrawNumbers {
                    main: row.draw.main,
                    extra: row.draw.extra,
                    special: row.draw.special,
                },
            }
        });
        Ok(PurchaseCheck {
            count: tickets.len(),
            cost,
            settlement,
            winning_page,
        })
    }
}

fn validate_ticket(game: Game, schema: &EntrySchema, ticket: Ticket) -> anyhow::Result<Ticket> {
    let pools: Vec<_> = match schema.kind {
        StructureKind::Positions => {
            let (main, _, extra, _) = game.shape();
            ensure!(
                ticket.main.len() == main && ticket.extra.len() == extra,
                "号码位置数量无效。"
            );
            ticket
                .main
                .into_iter()
                .chain(ticket.extra)
                .map(|n| vec![n])
                .collect()
        }
        _ if schema.fields.len() == 2 => vec![ticket.main, ticket.extra],
        _ => {
            ensure!(ticket.extra.is_empty(), "这个玩法没有副区号码。");
            vec![ticket.main]
        }
    };
    let groups = pools
        .into_iter()
        .map(|pool| EntryNumbers {
            fixed: vec![],
            pool,
        })
        .collect();
    schema
        .tickets(game, Form::Single, groups)?
        .pop()
        .ok_or_else(|| anyhow::anyhow!("号码组合无效。"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Draw;
    use chrono::{NaiveDate, Utc};

    #[test]
    fn settles_selected_recommendations_and_keeps_actual_purchase_cost_separate()
    -> anyhow::Result<()> {
        let build = |numbers| Purchase {
            game: Game::Pl5,
            issue: "26123".into(),
            play: "standard".into(),
            form: Form::Single,
            multiplier: 2,
            numbers,
        };
        let official = RecordedDraw {
            draw: Draw {
                game: Game::Pl5,
                issue: "26123".into(),
                date: NaiveDate::from_ymd_opt(2026, 5, 13).unwrap(),
                main: vec![0, 1, 2, 3, 4],
                extra: vec![],
                special: None,
                prizes: Default::default(),
                source: String::new(),
                pool: None,
            },
            revision: 2,
            observed_at: Utc::now(),
        };
        let pending = build(Numbers::Recommendation {
            tickets: vec![Ticket::new(vec![0, 1, 2, 3, 4], vec![])],
        })
        .check(None, None)?;
        assert_eq!(pending.cost, 400);
        assert!(pending.settlement.is_none());

        let checked = build(Numbers::Recommendation {
            tickets: vec![
                Ticket::new(vec![0, 1, 2, 3, 4], vec![]),
                Ticket::new(vec![0, 0, 0, 0, 0], vec![]),
            ],
        })
        .check(Some(official), Some(0))?;
        let won = checked.settlement.unwrap();
        assert_eq!(
            (
                checked.count,
                checked.cost,
                won.revision,
                won.wins,
                won.prize
            ),
            (2, 800, 2, 2, Some(20_000_000))
        );
        assert_eq!(won.draw.main, [0, 1, 2, 3, 4]);
        let page = checked.winning_page.unwrap();
        assert_eq!((page.total, page.rows.len()), (1, 1));
        assert_eq!(
            (
                page.rows[0].index,
                page.rows[0].grade.as_str(),
                page.rows[0].prize
            ),
            (1, "一等奖", Some(20_000_000))
        );

        assert!(
            build(Numbers::Recommendation {
                tickets: vec![Ticket::new(vec![10; 5], vec![])],
            })
            .check(None, None)
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn winning_pages_preserve_combination_numbers_and_limit_payload() -> anyhow::Result<()> {
        let game = Game::Ssq;
        let official = RecordedDraw {
            draw: Draw {
                game,
                issue: "2026137".into(),
                date: "2026-11-29".parse()?,
                main: vec![1, 2, 3, 4, 5, 6],
                extra: vec![7],
                special: None,
                prizes: [("一等奖".into(), 500_000_000)].into_iter().collect(),
                source: String::new(),
                pool: None,
            },
            revision: 1,
            observed_at: Utc::now(),
        };
        let purchase = || Purchase {
            game,
            issue: "2026137".into(),
            play: "standard".into(),
            form: Form::MultipleFront,
            multiplier: 1,
            numbers: Numbers::Manual {
                groups: vec![
                    EntryNumbers {
                        fixed: vec![],
                        pool: (1..=9).collect(),
                    },
                    EntryNumbers {
                        fixed: vec![],
                        pool: vec![7],
                    },
                ],
            },
        };

        let summary = purchase().check(Some(official.clone()), None)?;
        assert!(summary.winning_page.is_none());
        assert_eq!(summary.settlement.unwrap().wins, 84);
        let detail = purchase().check(Some(official), Some(12))?;
        let page = detail.winning_page.unwrap();
        assert_eq!((page.total, page.offset, page.rows.len()), (84, 12, 12));
        assert_eq!(page.rows[0].index, 13);
        assert_eq!(page.rows[11].index, 24);
        assert!(page.rows.iter().all(|winner| winner.ticket.extra == [7]));
        Ok(())
    }
}
