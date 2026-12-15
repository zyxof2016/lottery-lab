use super::{Request, add_spread_diagnosis, baseline, overlap};
use crate::domain::{Candidate, Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};

pub(super) const WINDOW: usize = 30;
pub(super) const RECENT_DRAWS: usize = 8;
pub(super) const RECENT_WEIGHT: usize = 3;

/// Per-number scores that rank the compound and banker forms. Index 0 is unused.
pub(super) struct Scores {
    pub(super) red: [usize; 34],
    pub(super) blue: [usize; 17],
    pub(super) sample: usize,
}

/// The main strategy counts recent appearances. The experimental one counts draws since the last.
pub(super) fn scores(request: &Request<'_>) -> Scores {
    let draws = request.history.iter().rev();
    if request.role == Role::Challenger {
        let sample = request.history.len();
        let mut scores = Scores {
            red: [sample; 34],
            blue: [sample; 17],
            sample,
        };
        for (gap, draw) in draws.enumerate() {
            for &number in &draw.main {
                let score = &mut scores.red[number as usize];
                *score = gap.min(*score);
            }
            for &number in &draw.extra {
                let score = &mut scores.blue[number as usize];
                *score = gap.min(*score);
            }
        }
        return scores;
    }
    let mut scores = Scores {
        red: [0; 34],
        blue: [0; 17],
        sample: request.history.len().min(WINDOW),
    };
    for (index, draw) in draws.take(WINDOW).enumerate() {
        let weight = if index < RECENT_DRAWS {
            RECENT_WEIGHT
        } else {
            1
        };
        for &number in &draw.main {
            scores.red[number as usize] += weight;
        }
        for &number in &draw.extra {
            scores.blue[number as usize] += weight;
        }
    }
    scores
}

/// Names the strategy behind compound and banker forms. Their numbers come from `scores`.
pub(super) fn generate_reference(request: &Request<'_>) -> Plan {
    let challenger = request.role == Role::Challenger;
    request.plan(
        if challenger {
            "遗漏回补"
        } else {
            "近期频次加权"
        },
        if challenger {
            "omission-v2"
        } else {
            "frequency-recent-v2"
        },
        vec![],
        vec![],
        vec![],
        Trace {
            sample_size: Some(scores(request).sample),
            ..Trace::default()
        },
    )
}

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
    // Use the existing eight-line archive as the common prefix at every stake.
    let cutoff = if challenger { 24 } else { 18 };
    let pool: Vec<_> = rank
        .iter()
        .take(cutoff)
        .map(|&(number, _, _)| number)
        .collect();
    let mut blue_order = rng.sample(&blues, super::ARCHIVE_TICKETS);
    if request.count > blue_order.len() {
        let rest: Vec<_> = blues
            .into_iter()
            .filter(|n| !blue_order.contains(n))
            .collect();
        blue_order.extend(
            request
                .rng("more-blues")
                .sample(&rest, request.count - blue_order.len()),
        );
    }
    blue_order.truncate(request.count);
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
        let repeat_cost = reds.iter().map(|&n| uses[n as usize].pow(2)).sum::<usize>();
        let ranks = reds
            .iter()
            .map(|number| {
                let index = rank.iter().position(|row| row.0 == *number).unwrap();
                format!("{number:02}（第 {} 名，{} 次）", index + 1, rank[index].1)
            })
            .collect::<Vec<_>>()
            .join("、");
        for &number in &reds {
            uses[number as usize] += 1;
        }
        tickets.push(Ticket::new(reds, vec![blue]));
        explanations.push(format!(
            "本注新增 {first_time} 个红球，红球此前入选次数的平方和为 {repeat_cost}。红球候选：{ranks}。蓝球 {blue:02} 分配给第 {} 注。", tickets.len()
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
        match (challenger, request.count == super::ARCHIVE_TICKETS) {
            (true, true) => "wide-v1",
            (false, true) => "balanced-v1",
            (true, false) => "wide-prefix-v2",
            (false, false) => "balanced-prefix-v2",
        },
        tickets,
        vec![
            format!("按近 {window} 期红球出现次数排序，取前 {cutoff} 个进入候选池；同次数用期次种子确定顺序。"),
            format!("组票优先使用出现较少的候选红球，实际覆盖 {covered} 个；蓝球在各注间分散。"),
        ],
        explanations,
        Trace { main_ranks: rows, main_cutoff: Some(cutoff), sample_size: Some(window), candidate_count: Some(33), ..Trace::default() },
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
                        "红球 {number:02} 在排序样本出现 {} 次，排第 {}。本方案红球池只取前 {cutoff} 名。",
                        row.occurrences, row.rank
                    ),
                ),
                (Some(row), _) => (
                    "入池未组票",
                    format!(
                        "红球 {number:02} 出现 {} 次，排第 {} 并已入池。组票按入选次数平方和逐注比较，最终票组包含它的有 0 注。",
                        row.occurrences, row.rank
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
