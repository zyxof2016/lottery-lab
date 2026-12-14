use super::{Request, baseline, digit_hits};
use crate::domain::{Diagnosis, DigitScore, Draw, Outcome, Plan, Role, Ticket, Trace};

pub(super) const RECENT_DRAWS: usize = 8;
pub(super) const RECENT_WEIGHT: usize = 3;
pub(super) const FOLLOW_WINDOW: usize = 90;
pub(super) const FOLLOW_VERSION: &str = "follow-v1";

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

pub(super) struct Scores {
    /// Digit scores by position for direct play. Group plays pool every position in row 0.
    pub(super) digits: [[usize; 10]; 3],
    sample: usize,
}

/// The main strategy counts recent appearances. The experimental one follows the latest draw.
pub(super) fn scores(request: &Request<'_>, emphasize_recent: bool) -> Scores {
    if request.role == Role::Challenger {
        return follow(request);
    }
    let direct = request.play == "direct";
    let mut scores = Scores {
        digits: [[0; 10]; 3],
        sample: 0,
    };
    for (index, draw) in request.history.iter().rev().take(36).enumerate() {
        let weight = if emphasize_recent && index < RECENT_DRAWS {
            RECENT_WEIGHT
        } else {
            1
        };
        for (position, &digit) in draw.main.iter().enumerate() {
            scores.digits[if direct { position } else { 0 }][digit as usize] += weight;
        }
        scores.sample += 1;
    }
    scores
}

/// How the experimental strategy turns the latest draw into digit scores.
pub(super) fn follow_rule(direct: bool) -> String {
    if direct {
        format!(
            "在近 {FOLLOW_WINDOW} 期里找出与上期开奖同位数字相同的期次，相同 1、2、3 位的权重为 1、8、27。把它们下一期各位置开出的数字按权重累加，得到每个位置各数字的跟随分。组合得分是三个位置的跟随分之和。"
        )
    } else {
        format!(
            "在近 {FOLLOW_WINDOW} 期里找出与上期开奖有相同数字的期次，相同 1、2、3 个的权重为 1、8、27。把它们下一期开出的数字按权重累加，得到各数字的跟随分。组合得分是所含数字的跟随分之和，重号计两次。"
        )
    }
}

/// Digits two draws share: at the same position for direct play, in any order for group plays.
fn similarity(direct: bool, a: &[u8], b: &[u8]) -> usize {
    if direct {
        return digit_hits(a, b);
    }
    let count = |digits: &[u8], digit| digits.iter().filter(|&&n| n == digit).count();
    (0..=9)
        .map(|digit| count(a, digit).min(count(b, digit)))
        .sum()
}

/// Weights each earlier draw by the cube of its similarity to the latest draw, then counts the
/// digits of the draw that came right after it. A new draw replaces the whole table, so the
/// picks do not carry over from one issue to the next.
fn follow(request: &Request<'_>) -> Scores {
    let direct = request.play == "direct";
    let start = request.history.len().saturating_sub(FOLLOW_WINDOW);
    let window = &request.history[start..];
    let mut scores = Scores {
        digits: [[0; 10]; 3],
        sample: window.len(),
    };
    let Some(latest) = window.last() else {
        return scores;
    };
    for pair in window.windows(2) {
        let weight = similarity(direct, &pair[0].main, &latest.main).pow(3);
        for (position, &digit) in pair[1].main.iter().enumerate() {
            scores.digits[if direct { position } else { 0 }][digit as usize] += weight;
        }
    }
    scores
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
    let Scores {
        digits: frequency,
        sample,
    } = scores(request, emphasize_recent);

    let mut ranking: Vec<_> = legal
        .into_iter()
        .map(|digits| {
            let score: usize = digits
                .iter()
                .enumerate()
                .map(|(i, &digit)| frequency[if direct { i } else { 0 }][digit as usize])
                .sum();
            let parts = DigitScore {
                digit_frequency: score,
                sum_bonus: 0,
            };
            (digits, score, rng.next(), parts)
        })
        .collect();
    ranking.sort_by_key(|(_, score, tie, _)| (std::cmp::Reverse(*score), *tie));

    let explanation = ranking
        .iter()
        .take(request.count)
        .enumerate()
        .map(|(i, (digits, score, _, _))| {
            let values = digits
                .iter()
                .enumerate()
                .map(|(index, &digit)| {
                    frequency[if direct { index } else { 0 }][digit as usize].to_string()
                })
                .collect::<Vec<_>>()
                .join("＋");
            format!(
                "组合 {} 排第 {}。{}为 {values}，总分 {score}。",
                code(digits),
                i + 1,
                if challenger {
                    "各数字的跟随分"
                } else {
                    "数字频次"
                }
            )
        })
        .collect();
    let tickets = ranking
        .iter()
        .take(request.count)
        .map(|(digits, _, _, _)| Ticket::new(digits.clone(), vec![]))
        .collect();
    let space = ranking.len();
    let basis = match request.history.last() {
        Some(latest) if challenger => format!(
            "上期开出 {}。在近 {sample} 期里找{}的期次，统计它们下一期{}开出的数字，相同越多权重越高。",
            code(&latest.main),
            if direct {
                "同位数字与它相同"
            } else {
                "与它有相同数字"
            },
            if direct { "各位置" } else { "" }
        ),
        _ if challenger => "暂无开奖样本，各组合同分，按期次种子排序。".into(),
        _ => format!(
            "以近 {sample} 期的{}数字出现次数为排序依据。",
            if direct { "对应位置" } else { "全位置" }
        ),
    };
    request.plan(
        match (challenger, emphasize_recent) {
            (true, _) => "相似期跟随",
            (false, true) => "近期数字加权",
            (false, false) => "数字频次排序",
        },
        match (challenger, emphasize_recent) {
            (true, _) => FOLLOW_VERSION,
            (false, true) => "digits-recent-v3",
            (false, false) => "digits-v1",
        },
        tickets,
        vec![
            format!("独立枚举本玩法全部 {space} 种合法组合。"),
            basis,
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
                if plan.version.contains(FOLLOW_VERSION) {
                    format!("各数字跟随分合计 {score}。{cutoff_note}")
                } else if plan.role == Role::Challenger {
                    format!(
                        "数字频次和 {}、和值加分 {}，总分 {score}。{cutoff_note}",
                        row.digit_frequency, row.sum_bonus
                    )
                } else {
                    format!(
                        "数字频次和 {}，总分 {score}。{cutoff_note}",
                        row.digit_frequency
                    )
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::Game;

    fn history(draws: impl Iterator<Item = [u8; 3]>) -> Vec<Draw> {
        draws
            .enumerate()
            .map(|(index, main)| Draw {
                game: Game::Fc3d,
                issue: Game::Fc3d.issue_for(2026, index as u32 + 1),
                date: "2026-01-01".parse().unwrap(),
                main: main.to_vec(),
                extra: vec![],
                special: None,
                prizes: Default::default(),
                source: "fixture".into(),
                pool: None,
            })
            .collect()
    }

    fn challenger(play: &str, issue: &str, history: &[Draw]) -> Plan {
        generate(&Request {
            game: Game::Fc3d,
            issue,
            play,
            count: 8,
            role: Role::Challenger,
            sample: 0,
            history,
        })
    }

    #[test]
    fn similarity_counts_positions_for_direct_play_and_digits_for_group_plays() {
        assert_eq!(similarity(true, &[1, 2, 3], &[3, 2, 1]), 1);
        assert_eq!(similarity(false, &[1, 2, 3], &[3, 2, 1]), 3);
        assert_eq!(similarity(false, &[1, 1, 2], &[1, 2, 2]), 2);
        assert_eq!(similarity(false, &[7, 7, 7], &[7, 0, 7]), 2);
    }

    #[test]
    fn experimental_strategy_picks_what_followed_draws_like_the_latest() {
        // 123 is always followed by 654, and 654 by 123.
        let draws =
            history((0..11).map(|index| if index % 2 == 0 { [1, 2, 3] } else { [6, 5, 4] }));
        for (latest, direct, group) in [(11, [6, 5, 4], [4, 5, 6]), (10, [1, 2, 3], [1, 2, 3])] {
            let history = &draws[..latest];
            let plan = challenger("direct", "2026012", history);
            assert_eq!(plan.tickets[0].main, direct);
            assert_eq!(plan.version, "fc3d-follow-v1");
            assert_eq!(plan.trace.selection_order.len(), 3);
            assert_eq!(
                challenger("group6", "2026012", history).tickets[0].main,
                group
            );
        }
    }

    #[test]
    fn experimental_tickets_do_not_carry_over_between_issues() {
        let mut rng = crate::games::Random::new("fc3d-follow-fixture");
        let draws = history((0..140).map(|_| std::array::from_fn(|_| rng.index(10) as u8)));
        for play in ["direct", "group3", "group6"] {
            let plans: Vec<_> = (FOLLOW_WINDOW..draws.len())
                .map(|index| {
                    let issue = Game::Fc3d.issue_for(2026, index as u32 + 1);
                    challenger(play, &issue, &draws[index - FOLLOW_WINDOW..index]).tickets
                })
                .collect();
            let pairs = plans.len() - 1;
            let kept: usize = plans
                .windows(2)
                .map(|pair| {
                    pair[1]
                        .iter()
                        .filter(|ticket| pair[0].contains(ticket))
                        .count()
                })
                .sum();
            assert!(plans.windows(2).all(|pair| pair[0] != pair[1]), "{play}");
            // Fewer than one ticket in four repeats the issue before.
            assert!(kept * 4 < pairs * 8, "{play} kept {kept} of {}", pairs * 8);
        }
    }
}
