use super::{Request, baseline};
use crate::domain::{Diagnosis, DigitScore, Draw, Outcome, Plan, Role, Ticket, Trace};

pub(super) const RECENT_DRAWS: usize = 8;
pub(super) const RECENT_WEIGHT: usize = 3;
pub(super) const SUM_WEIGHT: usize = 2;
pub(super) const GROUP_SUM_WEIGHT: usize = 3 * SUM_WEIGHT;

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
    generate_ranked(request, false)
}

pub(super) fn generate_reference(request: &Request<'_>) -> Plan {
    generate_ranked(request, true)
}

pub(super) struct Frequency {
    /// Weighted digit counts by position for direct play. Group plays pool every position in row 0.
    pub(super) digits: [[usize; 10]; 3],
    sums: [usize; 28],
    sample: usize,
}

pub(super) fn frequency(request: &Request<'_>, emphasize_recent: bool) -> Frequency {
    let direct = request.play == "direct";
    let mut frequency = Frequency {
        digits: [[0; 10]; 3],
        sums: [0; 28],
        sample: 0,
    };
    for (index, draw) in request.history.iter().rev().take(36).enumerate() {
        let weight = if emphasize_recent && index < RECENT_DRAWS {
            RECENT_WEIGHT
        } else {
            1
        };
        for (position, &digit) in draw.main.iter().enumerate() {
            frequency.digits[if direct { position } else { 0 }][digit as usize] += weight;
        }
        frequency.sums[draw.main.iter().map(|&digit| digit as usize).sum::<usize>()] += weight;
        frequency.sample += 1;
    }
    frequency
}

fn generate_ranked(request: &Request<'_>, emphasize_recent: bool) -> Plan {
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
    let Frequency {
        digits: frequency,
        sums: sum_frequency,
        sample,
    } = frequency(request, emphasize_recent);

    // Group plays pool three positions into each digit count. The compound reference scales the
    // sum term to match, so it keeps the share it has in direct play.
    let sum_weight = if emphasize_recent && !direct {
        GROUP_SUM_WEIGHT
    } else {
        SUM_WEIGHT
    };
    let mut ranking: Vec<_> = legal
        .into_iter()
        .map(|digits| {
            let digit_score: usize = digits
                .iter()
                .enumerate()
                .map(|(i, &digit)| frequency[if direct { i } else { 0 }][digit as usize])
                .sum();
            let sum = digits.iter().map(|&digit| digit as usize).sum::<usize>();
            let sum_bonus = if challenger {
                sum_frequency[sum] * sum_weight
            } else {
                0
            };
            let parts = DigitScore {
                digit_frequency: digit_score,
                sum_bonus,
            };
            (digits, digit_score + sum_bonus, rng.next(), parts)
        })
        .collect();
    ranking.sort_by_key(|(_, score, tie, _)| (std::cmp::Reverse(*score), *tie));

    let explanation = ranking
        .iter()
        .take(request.count)
        .enumerate()
        .map(|(i, (digits, score, _, parts))| {
            let values = digits
                .iter()
                .enumerate()
                .map(|(index, &digit)| {
                    frequency[if direct { index } else { 0 }][digit as usize].to_string()
                })
                .collect::<Vec<_>>()
                .join("＋");
            let sum: usize = digits.iter().map(|&digit| digit as usize).sum();
            let bonus = if challenger {
                format!(
                    "，和值 {sum} 出现 {} 次，加 {} 分",
                    sum_frequency[sum], parts.sum_bonus
                )
            } else {
                String::new()
            };
            format!(
                "组合 {} 排第 {}。数字频次为 {values}，合计 {}{bonus}，总分 {score}。",
                code(digits),
                i + 1,
                parts.digit_frequency
            )
        })
        .collect();
    let tickets = ranking
        .iter()
        .take(request.count)
        .map(|(digits, _, _, _)| Ticket::new(digits.clone(), vec![]))
        .collect();
    let space = ranking.len();
    request.plan(
        match (emphasize_recent, challenger) {
            (true, true) => "近期频次与和值",
            (true, false) => "近期数字加权",
            (false, true) => "和值对照",
            (false, false) => "数字频次排序",
        },
        match (emphasize_recent, challenger) {
            (true, true) => "sum-recent-v3",
            (true, false) => "digits-recent-v3",
            (false, true) => "sum-v1",
            (false, false) => "digits-v1",
        },
        tickets,
        vec![
            format!("独立枚举本玩法全部 {space} 种合法组合。"),
            format!(
                "以近 {} 期的{}数字出现次数{}为排序依据。",
                sample,
                if direct { "对应位置" } else { "全位置" },
                if challenger { "及和值频次" } else { "" }
            ),
            theoretical,
        ],
        explanation,
        Trace {
            ranked_codes: ranking
                .iter()
                .map(|(digits, _, _, _)| code(digits))
                .collect(),
            digit_scores: ranking
                .iter()
                .map(|(_, _, _, parts)| parts.clone())
                .collect(),
            candidate_count: Some(space),
            sample_size: Some(sample),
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
            format!(
                "开奖号码 {target} 含 {} 种不同数字，本玩法要求 {} 种。",
                shape(&digits),
                if plan.play == "group3" { 2 } else { 3 }
            ),
        )];
    }
    if let Some(index) = plan
        .trace
        .ranked_codes
        .iter()
        .position(|candidate| candidate == &target)
    {
        let scores = plan
            .trace
            .digit_scores
            .get(index)
            .map(|row| {
                let cutoff = plan.trace.digit_scores.get(plan.tickets.len() - 1);
                let score = row.digit_frequency + row.sum_bonus;
                let bonus = if plan.role == Role::Challenger {
                    format!("、和值加分 {}", row.sum_bonus)
                } else {
                    String::new()
                };
                let cutoff_note = cutoff
                    .map(|last| {
                        let minimum = last.digit_frequency + last.sum_bonus;
                        if minimum == score {
                            format!("与最后入选组合同为 {score} 分，期次种子的同分顺序靠后。")
                        } else {
                            format!(
                                "最后入选组合为 {minimum} 分，相差 {} 分。",
                                minimum.saturating_sub(score)
                            )
                        }
                    })
                    .unwrap_or_default();
                format!(
                    "数字频次和 {}{bonus}，总分 {score}。{cutoff_note}",
                    row.digit_frequency
                )
            })
            .unwrap_or_default();
        return vec![Diagnosis::new(
            None,
            "排名未入选",
            format!(
                "开奖号码对应组合 {target} 排第 {}，本方案只选前 {} 注。{scores}",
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
