use super::{Request, add_spread_diagnosis, baseline, combinations, overlap, uncovered};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};
use std::collections::{BTreeSet, HashSet};

pub fn generate(request: &Request<'_>) -> Plan {
    let count: usize = request.play[4..].parse().unwrap();
    let values: Vec<_> = (1..=80).collect();
    if request.role == Role::Baseline {
        return baseline(request, |rng| {
            Ticket::new(rng.sample(&values, count), vec![])
        });
    }

    let mut rng = request.rng("exposure");
    let candidates: BTreeSet<_> = (0..400).map(|_| rng.sample(&values, count)).collect();
    let challenger = request.role == Role::Challenger;
    let mut uses = [0_usize; 81];
    let mut used_pairs = HashSet::new();
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut reasons = Vec::new();

    for _ in 0..request.count {
        let (numbers, _, new, repeats) = candidates
            .iter()
            .filter(|row| !tickets.iter().any(|ticket| &ticket.main == *row))
            .map(|numbers| {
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
                let score = if challenger {
                    (45 - pair_repeats, count - repeats, new)
                } else {
                    (new, count - repeats, 45 - pair_repeats)
                };
                (numbers, score, new, repeats)
            })
            .max_by_key(|(_, score, _, _)| *score)
            .unwrap();
        for &n in numbers {
            uses[n as usize] += 1;
        }
        used_pairs.extend(combinations(numbers, 2));
        tickets.push(Ticket::new(numbers.clone(), vec![]));
        reasons.push(format!(
            "新增覆盖 {new} 个号码，与任一已选注最多重叠 {repeats} 个。"
        ));
    }

    request.plan(
        if challenger {
            "号码对去重"
        } else {
            "号码覆盖分散"
        },
        if challenger {
            "pairs-v1"
        } else {
            "coverage-v1"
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
                "优先增加票组中不同号码的数量，再降低单注重叠。".into()
            },
        ],
        reasons,
        Trace {
            candidate_count: Some(candidates.len()),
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

pub fn wins(pick: usize, hits: usize) -> bool {
    let minimum = [usize::MAX, 1, 2, 2, 2, 3, 3, 4, 4, 4, 5][pick];
    hits >= minimum || (hits == 0 && pick >= 7)
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut diagnoses = uncovered(plan, draw, "票组未覆盖", |number| {
        format!(
            "号码 {number:02} 在本期封存的 {} 注中出现 0 次。",
            plan.tickets.len()
        )
    });
    add_spread_diagnosis(&mut diagnoses, plan, draw);
    diagnoses
}
