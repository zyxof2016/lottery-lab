use super::{Field, Selected, ZoneSpec, manual};
use crate::{
    domain::{NumberZone, PoolEvidence, PoolPick, Role},
    games::{Request, ssq},
};

/// Picks the bankers and pools whose expanded tickets have the highest summed strategy score.
///
/// A ticket scores the sum of its numbers, so the total is each number's score times the tickets
/// it sits in. Bankers sit in every ticket and pool numbers share the open places, which makes
/// the top-ranked numbers the best bankers and the next ones the best pool.
pub(super) fn select(request: &Request<'_>, specs: &[ZoneSpec], scores: &ssq::Scores) -> Selected {
    let challenger = request.role == Role::Challenger;
    let tickets = specs
        .iter()
        .map(|spec| manual::combinations(spec.total - spec.fixed, spec.take))
        .product::<u128>() as usize;
    let mut total = 0;
    let mut zones = Vec::new();
    let mut evidence = Vec::new();
    for spec in specs {
        let values = match spec.field {
            Field::Main => &scores.red[..],
            _ => &scores.blue[..],
        };
        let ranked = ssq::number_order(request, spec.label, values);
        let pooled = tickets * spec.take / (spec.total - spec.fixed);
        let picks = ranked[..spec.total]
            .iter()
            .enumerate()
            .map(|(index, &number)| {
                let banker = index < spec.fixed;
                let score = values[usize::from(number)];
                let uses = if banker { tickets } else { pooled };
                total += uses * score;
                let basis = if let (Field::Main, Some(votes)) = (spec.field, &scores.votes) {
                    format!("获 {} 票，综合 {score} 分", votes[number as usize])
                } else if !challenger {
                    format!("加权出现 {score} 次")
                } else if score == scores.sample {
                    format!("样本内未开出，遗漏按 {score} 期计")
                } else {
                    format!("已遗漏 {score} 期")
                };
                PoolPick {
                    number,
                    banker,
                    source: format!("{}第 {} 名，{basis}，所在 {uses} 注", spec.label, index + 1),
                }
            })
            .collect();
        let mut fixed = ranked[..spec.fixed].to_vec();
        let mut pool = ranked[spec.fixed..spec.total].to_vec();
        fixed.sort_unstable();
        pool.sort_unstable();
        zones.push(NumberZone {
            label: spec.label.into(),
            fixed,
            pool,
            take: spec.take,
        });
        evidence.push(PoolEvidence {
            label: spec.label.into(),
            picks,
            reference: ranked,
            capped: vec![],
        });
    }
    Selected {
        zones,
        evidence,
        total,
    }
}

pub(super) const SHAPE_RULE: &str = "展开注数相同且有多种红球胆拖规格时，比较主策略在各规格下能达到的最高总分，取最高的规格。同分优先少胆。";

pub(super) fn selection_order(
    request: &Request<'_>,
    automatic: bool,
    ticket_reason: &str,
) -> Vec<String> {
    let mut order = if request.role == Role::Challenger {
        vec!["按最近最多 90 期的红球和蓝球遗漏期数计分。样本内没开出的号码按样本期数计。".into()]
    } else {
        let mut rules = ssq::red_rules(ssq::uses_consensus(request));
        rules.push(format!(
            "蓝球按近 {} 期的出现次数计分，最近 {} 期每次按 {} 次计。",
            ssq::WINDOW,
            ssq::RECENT_DRAWS,
            ssq::RECENT_WEIGHT
        ));
        rules
    };
    if automatic {
        order.push(SHAPE_RULE.into());
    }
    order.extend([
        "各区按得分从高到低排序。得分相同时，按期次种子确定先后。".into(),
        "胆码取排名最前的号码，拖码或复式号码接着往后取。单注得分是所含号码得分之和，这样取号展开后的合计分最高。".into(),
        ticket_reason.into(),
    ]);
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Draw, Form, Game, StructureKind, TicketStructure},
        games::forms::{expand, sizing},
    };
    use std::collections::BTreeSet;

    fn history() -> Vec<Draw> {
        let mut rng = crate::games::Random::new("ssq-pool-fixture");
        let reds: Vec<_> = (1..=33).collect();
        (1..=40)
            .map(|index| Draw {
                game: Game::Ssq,
                issue: Game::Ssq.issue_for(2026, index),
                date: "2026-01-01".parse().unwrap(),
                main: rng.sample(&reds, 6),
                extra: vec![rng.index(16) as u8 + 1],
                special: None,
                prizes: Default::default(),
                source: "fixture".into(),
                pool: None,
            })
            .collect()
    }

    fn request<'a>(issue: &'a str, role: Role, history: &'a [Draw]) -> Request<'a> {
        Request {
            game: Game::Ssq,
            issue,
            play: "standard",
            count: 8,
            role,
            sample: 0,
            history,
        }
    }

    fn expanded_total(scores: &ssq::Scores, zones: &[NumberZone]) -> usize {
        let structure = TicketStructure {
            label: String::new(),
            kind: StructureKind::Sets,
            zones: zones.to_vec(),
        };
        expand(Game::Ssq, &structure)
            .iter()
            .map(|ticket| {
                let red = ticket.main.iter().map(|&n| scores.red[usize::from(n)]);
                let blue = ticket.extra.iter().map(|&n| scores.blue[usize::from(n)]);
                red.chain(blue).sum::<usize>()
            })
            .sum()
    }

    #[test]
    fn selection_scores_exactly_the_expanded_tickets_and_no_swap_scores_higher()
    -> anyhow::Result<()> {
        let history = history();
        for (form, sizes) in [
            (Form::MultipleFront, "0:9,0:1"),
            (Form::MultipleBack, "0:6,0:5"),
            (Form::MultipleBoth, "0:8,0:3"),
            (Form::Dantuo, "1:7,0:1"),
            (Form::Dantuo, "5:9,0:1"),
            (Form::DantuoBoth, "3:5,0:4"),
        ] {
            let shape = sizing::prepare(Game::Ssq, "standard", form, sizes)?;
            for role in [Role::Primary, Role::Challenger] {
                let request = request("2026041", role, &history);
                let scores = ssq::scores(&request);
                let selected = select(&request, &shape.specs, &scores);
                assert_eq!(
                    selected.total,
                    expanded_total(&scores, &selected.zones),
                    "{form:?} {sizes}"
                );

                // Replacing a number, or trading a banker with a pool number, never scores higher.
                for (index, spec) in shape.specs.iter().enumerate() {
                    let zone = &selected.zones[index];
                    let unused = (spec.min..=spec.max)
                        .filter(|n| !zone.fixed.contains(n) && !zone.pool.contains(n));
                    let mut swaps: Vec<_> = unused
                        .flat_map(|new| {
                            let targets = zone.fixed.iter().chain(&zone.pool);
                            targets.map(move |&old| (old, new))
                        })
                        .collect();
                    for &banker in &zone.fixed {
                        swaps.extend(zone.pool.iter().map(|&other| (banker, other)));
                    }
                    for (old, new) in swaps {
                        let mut zones = selected.zones.clone();
                        let zone = &mut zones[index];
                        for number in zone.fixed.iter_mut().chain(&mut zone.pool) {
                            if *number == old {
                                *number = new;
                            } else if *number == new {
                                *number = old;
                            }
                        }
                        assert!(
                            expanded_total(&scores, &zones) <= selected.total,
                            "{form:?} {sizes}"
                        );
                    }
                }
                for (spec, evidence) in shape.specs.iter().zip(&selected.evidence) {
                    assert_eq!(evidence.reference.len(), usize::from(spec.max));
                    assert_eq!(evidence.picks.len(), spec.total);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn main_strategy_takes_recent_numbers_and_the_experiment_takes_overdue_ones()
    -> anyhow::Result<()> {
        // Reds 2 to 6 and blue 1 come up every draw, reds 1 and 7 every other draw. Reds 8 to 13
        // and blue 2 came up once, in the oldest draw.
        let mut history = history();
        for (index, draw) in history.iter_mut().enumerate() {
            let first = if index == 0 { 8 } else { 1 + index as u8 % 2 };
            draw.main = (first..first + 6).collect();
            draw.extra = vec![if index == 0 { 2 } else { 1 }];
        }
        let shape = sizing::prepare(Game::Ssq, "standard", Form::Dantuo, "3:4,0:1")?;
        let zones = |role| {
            let request = request("2026041", role, &history);
            select(&request, &shape.specs, &ssq::scores(&request)).zones
        };

        let primary = zones(Role::Primary);
        assert!(primary[0].fixed.iter().all(|n| (2..=6).contains(n)));
        assert!(primary[0].pool.iter().all(|&n| n <= 7));
        assert_eq!(primary[1].pool, [1]);

        // Numbers absent from the sample rank above the ones seen 39 draws ago.
        let challenger = zones(Role::Challenger);
        let reds = challenger[0].fixed.iter().chain(&challenger[0].pool);
        assert!(reds.into_iter().all(|&n| n > 13));
        assert!(challenger[1].pool[0] > 2);
        Ok(())
    }

    #[test]
    fn equal_scores_do_not_favor_small_numbers() -> anyhow::Result<()> {
        let shape = sizing::prepare(Game::Ssq, "standard", Form::MultipleFront, "0:7,0:1")?;
        let mut blues = BTreeSet::new();
        let mut reds = BTreeSet::new();
        for issue in 1..=40 {
            let issue = Game::Ssq.issue_for(2026, issue);
            let request = request(&issue, Role::Primary, &[]);
            let selected = select(&request, &shape.specs, &ssq::scores(&request));
            reds.extend(selected.zones[0].pool.iter().copied());
            blues.insert(selected.zones[1].pool[0]);
        }
        assert_eq!(reds.len(), 33);
        assert!(blues.len() >= 10, "{blues:?}");
        Ok(())
    }
}
