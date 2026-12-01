use super::{Request, baseline, digit_hits, position_diagnoses};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, PositionScore, Role, Ticket, Trace, amount};

pub fn generate(request: &Request<'_>) -> Plan {
    if request.role == Role::Baseline {
        return baseline(request, |rng| {
            Ticket::new((0..5).map(|_| rng.index(10) as u8).collect(), vec![])
        });
    }

    let mut rng = request.rng("ranked-positions");
    let recent: Vec<_> = request.history.iter().rev().take(25).collect();
    let challenger = request.role == Role::Challenger;
    let orders: Vec<Vec<PositionScore>> = (0..5)
        .map(|position| {
            let mut digits: Vec<_> = (0..10)
                .map(|digit| {
                    let gap = recent
                        .iter()
                        .position(|draw| draw.main[position] == digit)
                        .unwrap_or(recent.len());
                    let frequency = recent
                        .iter()
                        .filter(|draw| draw.main[position] == digit)
                        .count();
                    (digit, if challenger { gap } else { frequency }, rng.next())
                })
                .collect();
            digits.sort_by_key(|&(_, score, tie)| (std::cmp::Reverse(score), tie));
            digits
                .into_iter()
                .map(|(digit, score, _)| PositionScore { digit, score })
                .collect()
        })
        .collect();

    let steps = [1, 3, 7, 9, 1];
    let mut seen = [[false; 10]; 5];
    let mut tickets = Vec::new();
    let mut reasons = Vec::new();
    for index in 0..request.count {
        let ranks: Vec<_> = steps
            .iter()
            .enumerate()
            .map(|(position, step)| (index * step + index / 10 * position) % 10)
            .collect();
        let main: Vec<_> = ranks
            .iter()
            .enumerate()
            .map(|(position, &rank)| orders[position][rank].digit)
            .collect();
        let newly_covered = main
            .iter()
            .enumerate()
            .filter(|&(i, n)| !seen[i][*n as usize])
            .count();
        for (i, &digit) in main.iter().enumerate() {
            seen[i][digit as usize] = true;
        }
        let metric = if challenger {
            "遗漏计分"
        } else {
            "出现次数"
        };
        let detail = ["万位", "千位", "百位", "十位", "个位"]
            .iter()
            .enumerate()
            .map(|(position, label)| {
                let rank = ranks[position];
                let row = &orders[position][rank];
                format!(
                    "{label} {}（第 {} 名，{metric} {}）",
                    row.digit,
                    rank + 1,
                    row.score
                )
            })
            .collect::<Vec<_>>()
            .join("、");
        reasons.push(format!(
            "轮换取到 {detail}。其中有 {newly_covered} 位首次覆盖该位的数字。"
        ));
        tickets.push(Ticket::new(main, vec![]));
    }

    let window = recent.len();
    request.plan(
        if challenger {
            "遗漏位序轮换"
        } else {
            "频次位序轮换"
        },
        if challenger {
            "gap-rotate-v1"
        } else {
            "frequency-rotate-v1"
        },
        tickets,
        vec![
            format!(
                "分别按近 {window} 期各位置的{}排序，然后以错开的步长轮换。",
                if challenger { "遗漏" } else { "数字频次" }
            ),
            format!(
                "保留前导零及五位顺序。{} 注覆盖 100,000 种合法结果中的 {} 种。",
                request.count, request.count
            ),
        ],
        reasons,
        Trace {
            sample_size: Some(window),
            position_scores: orders,
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, draw: &Draw) -> Outcome {
    let hits = digit_hits(&ticket.main, &draw.main);
    Outcome::new(
        hits,
        0,
        (hits == 5).then_some("一等奖"),
        amount(&draw.prizes, "一等奖").or(Some(10_000_000)),
    )
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    position_diagnoses(plan, draw)
}
