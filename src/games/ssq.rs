use super::{Request, add_spread_diagnosis, baseline, overlap};
use crate::domain::{Candidate, Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};

pub fn generate(request: &Request<'_>) -> Plan {
    let reds: Vec<_> = (1..=33).collect();
    let blues: Vec<_> = (1..=16).collect();
    if request.role == Role::Baseline {
        return baseline(request, |rng| {
            Ticket::new(rng.sample(&reds, 6), rng.sample(&blues, 1))
        });
    }

    let mut rng = request.rng("pool");
    let recent: Vec<_> = request.history.iter().rev().take(30).collect();
    let mut rank: Vec<_> = reds
        .iter()
        .map(|&number| {
            let count = recent
                .iter()
                .filter(|draw| draw.main.contains(&number))
                .count();
            (number, count, rng.next())
        })
        .collect();
    rank.sort_by_key(|&(_, count, tie)| (std::cmp::Reverse(count), tie));

    let challenger = request.role == Role::Challenger;
    let cutoff =
        (6 + request.count * if challenger { 3 } else { 2 }).min(if challenger { 24 } else { 18 });
    let pool: Vec<_> = rank
        .iter()
        .take(cutoff)
        .map(|&(number, _, _)| number)
        .collect();
    let blue_order = rng.sample(&blues, request.count);
    let mut uses = [0_usize; 34];
    let mut tickets = Vec::new();
    let mut explanations = Vec::new();

    for blue in blue_order {
        let reds = (0..256)
            .map(|_| rng.sample(&pool, 6))
            .min_by_key(|numbers| {
                numbers
                    .iter()
                    .map(|&n| uses[n as usize].pow(2))
                    .sum::<usize>()
            })
            .unwrap();
        let first_time = reds.iter().filter(|&&n| uses[n as usize] == 0).count();
        for &number in &reds {
            uses[number as usize] += 1;
        }
        tickets.push(Ticket::new(reds, vec![blue]));
        explanations.push(format!(
            "本注覆盖 {first_time} 个此前未排入票组的红球，蓝球 {blue:02} 在本组首次使用。"
        ));
    }

    let covered = uses.iter().filter(|&&count| count > 0).count();
    let rows = rank
        .into_iter()
        .enumerate()
        .map(|(i, (number, occurrences, _))| Candidate {
            number,
            rank: i + 1,
            occurrences,
        })
        .collect();
    let window = recent.len();
    request.plan(
        if challenger { "宽池分散" } else { "红蓝均衡" },
        if challenger { "wide-v1" } else { "balanced-v1" },
        tickets,
        vec![
            format!("按近 {window} 期红球出现次数排序，取前 {cutoff} 个进入候选池；同次数用期次种子确定顺序。"),
            format!("组票优先使用出现较少的候选红球，实际覆盖 {covered} 个；蓝球在各注间分散。"),
        ],
        explanations,
        Trace { main_ranks: rows, main_cutoff: Some(cutoff), ..Trace::default() },
    )
}

pub fn settle(ticket: &Ticket, draw: &Draw) -> Outcome {
    let red = overlap(&ticket.main, &draw.main);
    let blue = overlap(&ticket.extra, &draw.extra);
    let grade = match (red, blue) {
        (6, 1) => Some("一等奖"),
        (6, 0) => Some("二等奖"),
        (5, 1) => Some("三等奖"),
        (5, 0) | (4, 1) => Some("四等奖"),
        (4, 0) | (3, 1) => Some("五等奖"),
        (0..=2, 1) => Some("六等奖"),
        (3, 0) if draw.prizes.contains_key("福运奖") => Some("福运奖"),
        _ => None,
    };
    Outcome::new(
        red,
        blue,
        grade,
        grade.and_then(|value| amount(&draw.prizes, value)),
    )
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut diagnoses: Vec<_> = draw
        .main
        .iter()
        .copied()
        .filter(|number| {
            !plan
                .tickets
                .iter()
                .any(|ticket| ticket.main.contains(number))
        })
        .map(|number| {
            let rank = plan
                .trace
                .main_ranks
                .iter()
                .find(|row| row.number == number);
            let (stage, detail) = match (rank, plan.trace.main_cutoff) {
                (Some(row), Some(cutoff)) if row.rank > cutoff => (
                    "排名未入选",
                    format!(
                        "红球 {number:02} 当时排第 {}，本方案取前 {cutoff}。",
                        row.rank
                    ),
                ),
                (Some(row), _) => (
                    "入池未组票",
                    format!(
                        "红球 {number:02} 排第 {}，已进入候选池，最终出现 0 次。",
                        row.rank
                    ),
                ),
                (None, _) => (
                    "抽样未覆盖",
                    format!("均匀随机对照没有抽到红球 {number:02}。"),
                ),
            };
            Diagnosis::new(Some(number), stage, detail)
        })
        .collect();
    for &blue in &draw.extra {
        if !plan
            .tickets
            .iter()
            .any(|ticket| ticket.extra.contains(&blue))
        {
            diagnoses.push(Diagnosis::new(
                Some(blue),
                "蓝球未覆盖",
                format!("蓝球 {blue:02} 未进入封存的蓝球分配结果。"),
            ));
        }
    }
    add_spread_diagnosis(&mut diagnoses, plan, draw);
    diagnoses
}
