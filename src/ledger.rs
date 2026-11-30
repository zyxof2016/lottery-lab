use crate::{
    domain::{Form, Game, Money, StructureKind, Ticket},
    games::{
        forms::{
            MAX_RECOMMENDED_TICKETS,
            manual::{self, EntryNumbers, EntrySchema},
        },
        settle_ticket,
    },
    store::RecordedDraw,
};
use anyhow::ensure;
use serde::{Deserialize, Serialize};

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
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settlement {
    pub revision: u32,
    pub wins: usize,
    pub known_prize: Money,
    pub prize: Option<Money>,
}

impl Purchase {
    pub fn check(self, draw: Option<RecordedDraw>) -> anyhow::Result<PurchaseCheck> {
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
                ensure!(
                    (1..=MAX_RECOMMENDED_TICKETS).contains(&tickets.len()),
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
        let settlement = draw.map(|row| {
            let mut wins = 0;
            let mut known_prize = 0;
            let mut complete = true;
            for ticket in &tickets {
                let outcome = settle_ticket(game, play, ticket, &row.draw);
                wins += usize::from(outcome.grade.is_some());
                if let Some(prize) = outcome.prize {
                    known_prize += prize * Money::from(multiplier);
                } else {
                    complete = false;
                }
            }
            Settlement {
                revision: row.revision,
                wins: wins * usize::from(multiplier),
                known_prize,
                prize: complete.then_some(known_prize),
            }
        });
        Ok(PurchaseCheck {
            count: tickets.len(),
            cost,
            settlement,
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
        .check(None)?;
        assert_eq!(pending.cost, 400);
        assert!(pending.settlement.is_none());

        let checked = build(Numbers::Recommendation {
            tickets: vec![
                Ticket::new(vec![0, 1, 2, 3, 4], vec![]),
                Ticket::new(vec![0, 0, 0, 0, 0], vec![]),
            ],
        })
        .check(Some(official))?;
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

        assert!(
            build(Numbers::Recommendation {
                tickets: vec![Ticket::new(vec![10; 5], vec![])],
            })
            .check(None)
            .is_err()
        );
        Ok(())
    }
}
