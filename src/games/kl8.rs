use super::{Request, add_spread_diagnosis, baseline, combinations, overlap, uncovered};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};
use std::{cmp::Reverse, collections::HashSet};

pub const PICK7_LARGE_PRESET_TICKETS: usize = 792;
pub(super) const COVERAGE_VERSION: &str = "coverage-complete-v2";
pub(super) const PAIRS_VERSION: &str = "pairs-sample-ties-v1";

pub fn generate(request: &Request<'_>) -> Plan {
    let count: usize = request.play[4..].parse().unwrap();
    let values: Vec<_> = (1..=80).collect();
    if request.role == Role::Baseline {
        return baseline(request, |rng| {
            Ticket::new(rng.sample(&values, count), vec![])
        });
    }

    let mut rng = request.rng("exposure");
    let mut seen = HashSet::new();
    let candidates: Vec<_> = (0..400)
        .map(|_| rng.sample(&values, count))
        .filter(|numbers| seen.insert(numbers.clone()))
        .collect();
    let challenger = request.role == Role::Challenger;
    let mut uses = [0_usize; 81];
    let mut used_pairs = HashSet::new();
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut reasons = Vec::new();

    for _ in 0..request.count {
        let score = |numbers: &[u8]| {
            let new = numbers.iter().filter(|&&n| uses[n as usize] == 0).count();
            let repeats = tickets
                .iter()
                .map(|ticket| overlap(&ticket.main, numbers))
                .max()
                .unwrap_or(0);
            let pair_repeats = combinations(numbers, 2)
                .iter()
                .filter(|pair| used_pairs.contains(*pair))
                .count();
            let rank = if challenger {
                (45 - pair_repeats, count - repeats, new)
            } else {
                (new, count - repeats, 45 - pair_repeats)
            };
            (rank, new, repeats, pair_repeats)
        };
        let (chosen, (_, new, _, _)) = candidates
            .iter()
            .filter(|row| !tickets.iter().any(|ticket| &ticket.main == *row))
            .map(|numbers| (numbers, score(numbers)))
            // Keep the first sampled candidate when scores tie.
            .min_by_key(|(_, (rank, ..))| Reverse(*rank))
            .unwrap();
        let mut numbers = chosen.clone();
        let mut adjustment = String::new();
        if !challenger && new < count {
            // A finite sample need not contain a disjoint next line. Keep
            // every fresh pick and swap only the unavoidable sample repeats.
            let unused: Vec<_> = values
                .iter()
                .copied()
                .filter(|n| uses[*n as usize] == 0 && !numbers.contains(n))
                .collect();
            let change = unused.len().min(count - new);
            if change > 0 {
                let repeated: Vec<_> = numbers
                    .iter()
                    .copied()
                    .filter(|n| uses[*n as usize] > 0)
                    .collect();
                let remove = rng.sample(&repeated, change);
                numbers.retain(|n| !remove.contains(n));
                numbers.extend(rng.sample(&unused, change));
                numbers.sort_unstable();
                adjustment = format!("用尚未覆盖的号码替换了候选中的 {change} 个重复号。");
            }
        }
        let (_, new, repeats, pair_repeats) = score(&numbers);
        for &n in &numbers {
            uses[n as usize] += 1;
        }
        used_pairs.extend(combinations(&numbers, 2));
        tickets.push(Ticket::new(numbers, vec![]));
        reasons.push(format!(
            "{adjustment}本注新增覆盖 {new} 个号码，与任一已选注最多重叠 {repeats} 个，其中有 {pair_repeats} 对号码已在此前票组一起出现。"
        ));
    }

    request.plan(
        if challenger {
            "号码对去重"
        } else {
            "单式优先覆盖未用号码"
        },
        if challenger {
            PAIRS_VERSION
        } else {
            COVERAGE_VERSION
        },
        tickets,
        vec![
            format!(
                "按选 {count} 的规则共产生 {} 个合法候选。",
                candidates.len()
            ),
            if challenger {
                "优先减少跨注重复的号码对，再降低单注重叠。".into()
            } else {
                "先用完尚未覆盖的号码，再按最大重叠和重复号码对筛选。".into()
            },
        ],
        reasons,
        Trace {
            candidate_count: Some(candidates.len()),
            sampled: candidates
                .into_iter()
                .map(|numbers| Ticket::new(numbers, vec![]))
                .collect(),
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, draw: &Draw) -> Outcome {
    let count = ticket.main.len();
    let hits = overlap(&ticket.main, &draw.main);
    let key = format!("x{count}z{hits}");
    let grade = format!("选{count}中{hits}");
    Outcome::new(
        hits,
        0,
        wins(count, hits).then_some(&grade),
        amount(&draw.prizes, &key),
    )
}

pub fn minimum_positive_hits(pick: usize) -> usize {
    [usize::MAX, 1, 2, 2, 2, 3, 3, 4, 4, 4, 5][pick]
}

pub fn wins(pick: usize, hits: usize) -> bool {
    hits >= minimum_positive_hits(pick) || (hits == 0 && pick >= 7)
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut diagnoses = uncovered(plan, draw, "票组未覆盖", |number| {
        format!(
            "开奖号码 {number:02} 在 {} 注中出现 0 次。{}",
            plan.tickets.len(),
            super::evidence::sample_note(plan, number, false)
        )
    });
    add_spread_diagnosis(&mut diagnoses, plan, draw);
    diagnoses
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn primary_uses_every_available_slot_before_repeating_and_reports_actual_overlap()
    -> anyhow::Result<()> {
        let mut repaired = false;
        for picks in 1..=10 {
            let play = format!("pick{picks}");
            let request = Request {
                game: crate::domain::Game::Kl8,
                issue: "2026344",
                play: &play,
                count: 12,
                role: Role::Primary,
                sample: 0,
                history: &[],
            };
            let plan = super::super::generate(&request)?;
            let mut union = HashSet::new();
            for (i, line) in plan.tickets.iter().enumerate() {
                let fresh = line.main.iter().filter(|&&n| union.insert(n)).count();
                assert_eq!(union.len(), ((i + 1) * picks).min(80));
                let repeated = plan.tickets[..i]
                    .iter()
                    .map(|other| overlap(&other.main, &line.main))
                    .max()
                    .unwrap_or(0);
                assert!(plan.ticket_reasons[i].contains(&format!(
                    "新增覆盖 {fresh} 个号码，与任一已选注最多重叠 {repeated} 个"
                )));
                repaired |= plan.ticket_reasons[i].contains("替换");
            }
            for count in [4, 8] {
                let small = super::super::generate(&Request { count, ..request })?;
                assert!(plan.tickets.starts_with(&small.tickets));
            }
        }
        assert!(repaired);
        Ok(())
    }

    #[test]
    fn both_strategies_take_the_first_sample_when_all_candidates_tie() -> anyhow::Result<()> {
        let values: Vec<_> = (1..=80).collect();
        for picks in 1..=10 {
            let play = format!("pick{picks}");
            for role in [Role::Primary, Role::Challenger] {
                let request = Request {
                    game: crate::domain::Game::Kl8,
                    issue: "2026329",
                    play: &play,
                    count: 8,
                    role,
                    sample: 0,
                    history: &[],
                };
                let plan = super::super::generate(&request)?;
                assert_eq!(
                    plan.tickets[0].main,
                    request.rng("exposure").sample(&values, picks),
                    "{play} {role:?}"
                );
                assert!(
                    plan.trace
                        .selection_order
                        .iter()
                        .any(|rule| rule.contains("最先抽到"))
                );
            }
        }
        Ok(())
    }
}
