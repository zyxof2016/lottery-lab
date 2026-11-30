use super::{Request, add_spread_diagnosis, baseline, overlap, uncovered};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};

pub fn generate(request: &Request<'_>) -> Plan {
    let numbers: Vec<_> = (1..=30).collect();
    if request.role == Role::Baseline {
        return baseline(request, |rng| Ticket::new(rng.sample(&numbers, 7), vec![]));
    }

    let mut rng = request.rng("three-bands");
    let challenger = request.role == Role::Challenger;
    let segments = [&numbers[..10], &numbers[10..20], &numbers[20..]];
    let mut occurrences = [0_usize; 31];
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut explanations = Vec::new();
    for index in 0..request.count {
        let mut counts = [2_usize; 3];
        counts[index % 3] = if challenger { 4 } else { 3 };
        if challenger {
            counts[(index + 2) % 3] = 1;
        }
        let candidate = (0..240)
            .map(|_| {
                segments
                    .iter()
                    .zip(counts)
                    .flat_map(|(segment, count)| rng.sample(segment, count))
                    .collect::<Vec<_>>()
            })
            .filter(|values| !tickets.iter().any(|t| t.main == *values))
            .min_by_key(|numbers| {
                let repeated = numbers
                    .iter()
                    .map(|&n| occurrences[n as usize])
                    .sum::<usize>();
                let max_overlap = tickets
                    .iter()
                    .map(|ticket| overlap(&ticket.main, numbers))
                    .max()
                    .unwrap_or(0);
                (repeated, max_overlap)
            })
            .unwrap();

        let new = candidate
            .iter()
            .filter(|&&n| occurrences[n as usize] == 0)
            .count();
        for &number in &candidate {
            occurrences[number as usize] += 1;
        }
        tickets.push(Ticket::new(candidate, vec![]));
        explanations.push(format!(
            "三个号码段分别取 {}、{}、{} 个，本注新覆盖 {new} 个号码。",
            counts[0], counts[1], counts[2]
        ));
    }
    let coverage = occurrences.iter().filter(|&&count| count > 0).count();
    request.plan(
        if challenger {
            "三区轮换对照"
        } else {
            "三区均衡覆盖"
        },
        if challenger {
            "bands-421-v1"
        } else {
            "bands-322-v1"
        },
        tickets,
        vec![
            format!(
                "将 01–30 分为三个十号段，每注采用 {} 的配额并轮换重点号码段。",
                if challenger { "4＋2＋1" } else { "3＋2＋2" }
            ),
            format!("优先选择在本组中使用较少的号码，实际覆盖 {coverage} 个号码。"),
        ],
        explanations,
        Trace::default(),
    )
}

pub fn settle(ticket: &Ticket, draw: &Draw) -> Outcome {
    let base = overlap(&ticket.main, &draw.main);
    let special = usize::from(draw.special.is_some_and(|n| ticket.main.contains(&n)));
    let grade = match (base, special) {
        (7, _) => Some("一等奖"),
        (6, 1) => Some("二等奖"),
        (6, 0) => Some("三等奖"),
        (5, 1) => Some("四等奖"),
        (5, 0) => Some("五等奖"),
        (4, 1) => Some("六等奖"),
        (4, 0) => Some("七等奖"),
        _ => None,
    };
    Outcome::new(
        base,
        special,
        grade,
        grade.and_then(|name| amount(&draw.prizes, name)),
    )
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut results = uncovered(plan, draw, "基本号码未覆盖", |number| {
        format!("基本号码 {number:02} 在封存票组中出现 0 次。")
    });
    if let Some(special) = draw.special
        && !plan
            .tickets
            .iter()
            .any(|ticket| ticket.main.contains(&special))
    {
        results.push(Diagnosis::new(
            Some(special),
            "特别号码未覆盖",
            format!("特别号码 {special:02} 没有进入封存票组的任何一注。"),
        ));
    }
    add_spread_diagnosis(&mut results, plan, draw);
    results
}
