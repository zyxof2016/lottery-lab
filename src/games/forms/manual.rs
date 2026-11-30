use super::{expand, options, template};
use crate::domain::{Form, Game, NumberZone, StructureKind, Ticket, TicketStructure};
use anyhow::ensure;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

const MAX_TICKETS: u128 = 10_000;

#[derive(Deserialize)]
pub struct EntryNumbers {
    pub fixed: Vec<u8>,
    pub pool: Vec<u8>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntrySchema {
    pub label: &'static str,
    pub kind: StructureKind,
    pub unit_cost: u64,
    pub fields: Vec<EntryField>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EntryField {
    label: &'static str,
    min: u8,
    max: u8,
    pub(super) fixed_min: usize,
    pub(super) fixed_max: usize,
    repeat_fixed: bool,
    pub(super) total_min: usize,
    pub(super) total_max: usize,
    #[serde(skip)]
    pub(super) width: usize,
}

pub fn schema(game: Game, play: &str, form: Form) -> anyhow::Result<EntrySchema> {
    use StructureKind::*;

    ensure!(
        game.plays().iter().any(|(id, _)| id == play),
        "请选择有效玩法。"
    );
    let label = options(game, play)
        .into_iter()
        .find_map(|(id, name)| (id == form).then_some(name))
        .ok_or_else(|| anyhow::anyhow!("所选玩法不支持这个票型。"))?;
    let (kind, specs) = template(game, play, form);
    let fields = specs
        .into_iter()
        .enumerate()
        .map(|(i, spec)| {
            let width = spec.take + spec.fixed;
            let range = usize::from(spec.max - spec.min) + 1;
            let fixed_min = usize::from(spec.fixed > 0);
            let repeat_fixed =
                fixed_min > 0 && game == Game::Fc3d && matches!(kind, OrderedDantuo | Group3);
            let fixed_max = if fixed_min == 0 {
                0
            } else if repeat_fixed {
                2
            } else {
                width - 1
            };
            let (total_min, total_max) = match kind {
                Group3 | Group6 if form == Form::Single => (3, 3),
                Group3 => (
                    if game == Game::Fc3d && form == Form::Multiple {
                        3
                    } else {
                        2 + usize::from(game == Game::Pl3 && fixed_min > 0)
                    },
                    range + usize::from(repeat_fixed),
                ),
                Group6 => (
                    if game == Game::Fc3d && fixed_min > 0 {
                        3
                    } else {
                        4
                    },
                    range,
                ),
                OrderedDantuo => (2, range + 1),
                Positions => {
                    let allowed = form != Form::Single
                        && (game != Game::Qxc
                            || (i < 6 && form != Form::MultipleBack)
                            || (i == 6 && form != Form::MultipleFront));
                    let required =
                        i == 6 && matches!(form, Form::MultipleBack | Form::MultipleBoth);
                    (1 + usize::from(required), if allowed { range } else { 1 })
                }
                Sets if form != Form::Single && spec.total > width => {
                    let max = if game == Game::Qlc && form == Form::Multiple {
                        16
                    } else {
                        range
                    };
                    (width + 1, max)
                }
                Sets => (width, width),
            };
            EntryField {
                label: spec.label,
                min: spec.min,
                max: spec.max,
                fixed_min,
                fixed_max,
                repeat_fixed,
                total_min,
                total_max,
                width,
            }
        })
        .collect();
    Ok(EntrySchema {
        label,
        kind,
        unit_cost: if game == Game::Dlt && play == "add" {
            300
        } else {
            200
        },
        fields,
    })
}

impl EntrySchema {
    pub fn tickets(
        &self,
        game: Game,
        form: Form,
        numbers: Vec<EntryNumbers>,
    ) -> anyhow::Result<Vec<Ticket>> {
        use StructureKind::*;

        ensure!(
            self.fields.len() == numbers.len(),
            "请填写所有号码区或位置。"
        );
        let grouped_single = form == Form::Single && matches!(self.kind, Group3 | Group6);
        let mut zones = Vec::with_capacity(self.fields.len());
        for (field, mut input) in self.fields.iter().zip(numbers) {
            let label = field.label;
            let fixed = input.fixed.len();
            let total = fixed + input.pool.len();
            ensure!(
                (field.fixed_min..=field.fixed_max).contains(&fixed),
                "{label}胆码应填 {} 至 {} 个。",
                field.fixed_min,
                field.fixed_max,
            );
            ensure!(
                (field.total_min..=field.total_max).contains(&total),
                "{label}{}。",
                if field.total_min == field.total_max {
                    format!("应填 {} 个号码", field.total_min)
                } else {
                    format!("应填 {} 至 {} 个号码", field.total_min, field.total_max)
                }
            );
            let values: BTreeSet<_> = input.fixed.iter().chain(&input.pool).copied().collect();
            ensure!(
                values.iter().all(|n| (field.min..=field.max).contains(n)),
                "{label}号码须在 {} 至 {} 之间。",
                field.min,
                field.max
            );
            if grouped_single {
                let distinct = if self.kind == Group3 { 2 } else { 3 };
                ensure!(
                    values.len() == distinct,
                    "{}",
                    if self.kind == Group3 {
                        "组三单式应填三个数字，其中一个数字出现两次，例如 1 1 2。"
                    } else {
                        "组六单式应填三个不同的数字，例如 1 2 3。"
                    }
                );
                input.pool.sort_unstable();
                return Ok(vec![Ticket::new(input.pool, vec![])]);
            }
            let repeated_bankers = if field.repeat_fixed {
                fixed - input.fixed.iter().collect::<BTreeSet<_>>().len()
            } else {
                0
            };
            ensure!(
                values.len() + repeated_bankers == total,
                "{label}号码不能重复，胆码与拖码不能相同。"
            );
            ensure!(!input.pool.is_empty(), "{label}至少要填一个拖码。");
            input.fixed.sort_unstable();
            input.pool.sort_unstable();
            zones.push(NumberZone {
                label: label.into(),
                fixed: input.fixed,
                pool: input.pool,
                take: field.width.saturating_sub(fixed),
            });
        }

        if self.kind == Positions && form != Form::Single {
            let positions = if game == Game::Qxc && form != Form::MultipleBack {
                &zones[..6]
            } else {
                &zones
            };
            ensure!(
                positions.iter().any(|zone| zone.pool.len() > 1),
                "{}至少要有一个位置填写两个不同的号码。",
                if positions.len() == 6 {
                    "前六位"
                } else {
                    "定位复式"
                }
            );
        }
        let count = match self.kind {
            Positions => zones.iter().map(|zone| zone.pool.len() as u128).product(),
            Group3 if zones[0].fixed.len() == 2 && zones[0].fixed[0] == zones[0].fixed[1] => {
                zones[0].pool.len() as u128
            }
            Sets | Group3 | Group6 => {
                zones
                    .iter()
                    .map(|zone| combinations(zone.pool.len(), zone.take))
                    .product::<u128>()
                    * if self.kind == Group3 { 2 } else { 1 }
            }
            OrderedDantuo => 1_000, // 0–9 in three positions, before keeping only rows with all bankers.
        };
        ensure!(
            count <= MAX_TICKETS,
            "单次最多核算 {MAX_TICKETS} 注，请缩小号码范围。"
        );

        Ok(expand(
            game,
            &TicketStructure {
                label: self.label.into(),
                kind: self.kind,
                zones,
            },
        ))
    }
}

pub(super) fn combinations(n: usize, k: usize) -> u128 {
    (0..k).fold(1, |count, i| count * (n - i) as u128 / (i + 1) as u128)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(fixed: &[u8], pool: &[u8]) -> EntryNumbers {
        EntryNumbers {
            fixed: fixed.into(),
            pool: pool.into(),
        }
    }

    #[test]
    fn expands_user_bankers_and_validates_unique_numbers() -> anyhow::Result<()> {
        let game = Game::Ssq;
        let form = Form::DantuoBoth;
        let schema = schema(game, "standard", form)?;
        let tickets = schema.tickets(
            game,
            form,
            vec![entry(&[4, 1, 3, 2, 5], &[6, 7, 8]), entry(&[], &[2, 1, 3])],
        )?;
        assert_eq!(tickets.len(), 9);
        assert!(
            tickets
                .iter()
                .all(|row| row.main.starts_with(&[1, 2, 3, 4, 5]))
        );
        assert!(
            schema
                .tickets(
                    game,
                    form,
                    vec![entry(&[1, 2, 3, 4, 5], &[5, 6, 7]), entry(&[], &[1, 2]),]
                )
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn guangdong_3d_counts_repeated_bankers_in_the_correct_number_of_positions()
    -> anyhow::Result<()> {
        let game = Game::Fc3d;
        let form = Form::Dantuo;
        let direct = schema(game, "direct", form)?;
        let tickets = direct.tickets(game, form, vec![entry(&[1, 1], &[3, 4])])?;
        assert_eq!(tickets.len(), 7);
        assert!(tickets.iter().any(|row| row.main == [1, 1, 1]));
        assert!(
            tickets
                .iter()
                .all(|row| row.main.iter().filter(|&&n| n == 1).count() >= 2)
        );

        let group = schema(game, "group3", form)?;
        let tickets = group.tickets(game, form, vec![entry(&[1, 1], &[0, 3])])?;
        assert_eq!(
            tickets
                .iter()
                .map(|row| row.main.as_slice())
                .collect::<Vec<_>>(),
            [&[0, 1, 1], &[1, 1, 3]]
        );
        let single = schema(game, "group3", Form::Single)?;
        assert_eq!(
            single.tickets(game, Form::Single, vec![entry(&[], &[1, 0, 1])])?[0].main,
            [0, 1, 1]
        );
        assert!(
            single
                .tickets(game, Form::Single, vec![entry(&[], &[0, 1, 2])])
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn validates_7xc_position_groups_and_rejects_large_cartesian_expansion() -> anyhow::Result<()> {
        let game = Game::Qxc;
        let form = Form::MultipleBoth;
        let schema = schema(game, "standard", form)?;
        let mut numbers: Vec<_> = (0..6).map(|_| entry(&[], &[0])).collect();
        numbers.push(entry(&[], &[1, 14]));
        assert!(schema.tickets(game, form, numbers).is_err());

        let mut numbers: Vec<_> = (0..6).map(|_| entry(&[], &[0])).collect();
        numbers[5] = entry(&[], &[0, 7]);
        numbers.push(entry(&[], &[1, 14]));
        let tickets = schema.tickets(game, form, numbers)?;
        assert_eq!(tickets.len(), 4);
        assert_eq!(tickets[3].main, [0, 0, 0, 0, 0, 7]);
        assert_eq!(tickets[3].extra, [14]);

        let digits: Vec<_> = (0..=9).collect();
        let numbers = (0..7).map(|_| entry(&[], &digits)).collect();
        let error = schema.tickets(game, form, numbers).unwrap_err();
        assert!(error.to_string().contains("10000"));
        Ok(())
    }
}
