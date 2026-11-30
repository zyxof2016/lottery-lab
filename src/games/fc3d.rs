use super::{Request, baseline};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace};

fn shape(digits: &[u8]) -> usize {
    digits
        .iter()
        .fold(0_u16, |mask, &digit| mask | (1 << digit))
        .count_ones() as usize
}

fn code(digits: &[u8]) -> String {
    digits.iter().map(|&d| char::from(b'0' + d)).collect()
}

fn legal_tickets(play: &str) -> Vec<Vec<u8>> {
    (0..1000)
        .filter_map(|i| {
            let digits = vec![(i / 100) as u8, (i / 10 % 10) as u8, (i % 10) as u8];
            let ordered = digits.windows(2).all(|pair| pair[0] <= pair[1]);
            match play {
                "direct" => Some(digits),
                "group3" if ordered && shape(&digits) == 2 => Some(digits),
                "group6" if ordered && shape(&digits) == 3 => Some(digits),
                _ => None,
            }
        })
        .collect()
}

pub fn generate(request: &Request<'_>) -> Plan {
    let legal = legal_tickets(request.play);
    let outcomes_per_ticket = match request.play {
        "group3" => 3,
        "group6" => 6,
        _ => 1,
    };
    let theoretical = format!(
        "票组可覆盖 1000 种有序开奖结果中的 {} 种。",
        request.count * outcomes_per_ticket
    );
    if request.role == Role::Baseline {
        let mut plan = baseline(request, |rng| {
            Ticket::new(legal[rng.index(legal.len())].clone(), vec![])
        });
        plan.reasons.push(theoretical);
        return plan;
    }

    let mut rng = request.rng("position-ranking");
    let challenger = request.role == Role::Challenger;
    let direct = request.play == "direct";
    let recent: Vec<_> = request.history.iter().rev().take(36).collect();
    let mut frequency = [[0_usize; 10]; 3];
    let mut sum_frequency = [0_usize; 28];
    for draw in &recent {
        for (position, &digit) in draw.main.iter().enumerate() {
            frequency[if direct { position } else { 0 }][digit as usize] += 1;
        }
        sum_frequency[draw.main.iter().map(|&digit| digit as usize).sum::<usize>()] += 1;
    }

    let mut ranking: Vec<_> = legal
        .into_iter()
        .map(|digits| {
            let digit_score: usize = digits
                .iter()
                .enumerate()
                .map(|(i, &digit)| frequency[if direct { i } else { 0 }][digit as usize])
                .sum();
            let sum = digits.iter().map(|&digit| digit as usize).sum::<usize>();
            let score = if challenger {
                digit_score + sum_frequency[sum] * 2
            } else {
                digit_score
            };
            (digits, score, rng.next())
        })
        .collect();
    ranking.sort_by_key(|(_, score, tie)| (std::cmp::Reverse(*score), *tie));

    let explanation = ranking
        .iter()
        .take(request.count)
        .enumerate()
        .map(|(i, (digits, score, _))| {
            format!(
                "号码组合 {} 在该玩法排第 {}，排序分 {score}。",
                code(digits),
                i + 1
            )
        })
        .collect();
    let tickets = ranking
        .iter()
        .take(request.count)
        .map(|(digits, _, _)| Ticket::new(digits.clone(), vec![]))
        .collect();
    let space = ranking.len();
    request.plan(
        if challenger {
            "和值对照"
        } else {
            "数字频次排序"
        },
        if challenger { "sum-v1" } else { "digits-v1" },
        tickets,
        vec![
            format!("独立枚举本玩法全部 {space} 种合法组合。"),
            format!(
                "以近 {} 期的{}数字出现次数{}为排序依据。",
                recent.len(),
                if direct { "对应位置" } else { "全位置" },
                if challenger { "及和值频次" } else { "" }
            ),
            theoretical,
        ],
        explanation,
        Trace {
            ranked_codes: ranking.iter().map(|(digits, _, _)| code(digits)).collect(),
            candidate_count: Some(space),
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, play: &str, draw: &Draw) -> Outcome {
    let mut actual = draw.main.clone();
    if play != "direct" {
        actual.sort_unstable();
    }
    let main = if play == "direct" {
        ticket
            .main
            .iter()
            .zip(&actual)
            .filter(|(a, b)| a == b)
            .count()
    } else {
        (0..=9_u8)
            .map(|digit| {
                ticket
                    .main
                    .iter()
                    .filter(|&&n| n == digit)
                    .count()
                    .min(actual.iter().filter(|&&n| n == digit).count())
            })
            .sum()
    };
    let grade = match play {
        "group3" => ("组三", 34_600),
        "group6" => ("组六", 17_300),
        _ => ("直选", 104_000),
    };
    Outcome::new(main, 0, (main == 3).then_some(grade.0), Some(grade.1))
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut digits = draw.main.clone();
    if plan.play != "direct" {
        digits.sort_unstable();
    }
    if plan.tickets.iter().any(|ticket| ticket.main == digits) {
        return vec![];
    }
    let target = code(&digits);
    if (plan.play == "group3" && shape(&digits) != 2)
        || (plan.play == "group6" && shape(&digits) != 3)
    {
        return vec![Diagnosis::new(
            None,
            "玩法形态不适用",
            format!("开奖号码 {target} 的数字形态不属于这个组选玩法。"),
        )];
    }
    if let Some(index) = plan
        .trace
        .ranked_codes
        .iter()
        .position(|candidate| candidate == &target)
    {
        return vec![Diagnosis::new(
            None,
            "排名未入选",
            format!(
                "开奖号码对应组合 {target} 当时排第 {}，本方案只选前 {} 注。",
                index + 1,
                plan.tickets.len()
            ),
        )];
    }
    vec![Diagnosis::new(
        None,
        "抽样未覆盖",
        format!("均匀随机对照没有抽到组合 {target}。"),
    )]
}
