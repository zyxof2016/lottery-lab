mod consensus;

use super::{Request, add_spread_diagnosis, baseline, overlap};
use crate::domain::{Candidate, Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};
pub use consensus::HISTORY;

pub(super) const VERSION: &str = "red-consensus-v1";
pub(super) const SHORT_VERSION: &str = "red-recent-v3";
const RED_POOL: usize = 24;
pub(super) const WINDOW: usize = 30;
pub(super) const RECENT_DRAWS: usize = 8;
pub(super) const RECENT_WEIGHT: usize = 3;

/// Shared by all primary forms. Index 0 is unused.
pub(super) struct Scores {
    pub(super) red: [usize; 34],
    pub(super) blue: [usize; 17],
    pub(super) sample: usize,
    pub(super) votes: Option<[usize; 34]>,
    pub(super) note: Option<String>,
}

pub(super) fn uses_consensus(request: &Request<'_>) -> bool {
    request.role == Role::Primary && request.history.len() >= consensus::MIN_HISTORY
}

fn sample_size(request: &Request<'_>) -> usize {
    let limit = if request.role == Role::Challenger {
        consensus::LOOKBACK
    } else if uses_consensus(request) {
        HISTORY
    } else {
        WINDOW
    };
    request.history.len().min(limit)
}

pub(super) fn number_order(request: &Request<'_>, label: &str, values: &[usize]) -> Vec<u8> {
    let mut rng = request.rng(label);
    let mut ranked: Vec<_> = (1..values.len() as u8)
        .map(|n| (std::cmp::Reverse(values[n as usize]), rng.next(), n))
        .collect();
    ranked.sort_unstable();
    ranked.into_iter().map(|(_, _, number)| number).collect()
}

pub(super) fn red_rules(consensus: bool) -> Vec<String> {
    if !consensus {
        return vec![format!(
            "历史不足 {} 期，红球暂按近 30 期频次排序，最近 8 期每次计 3 分，其余每次计 1 分。",
            consensus::MIN_HISTORY
        )];
    }
    vec![
        "按近 30 期出现次数圈定前 24 红，同次数用期次种子决定。先排这 24 个，再排其余 9 个，两组分别按投票和名次分排序。".into(),
        "每期只看此前 90 期，用近期加权、30 期频次、90 期频次、10 期频次、遗漏、上期共现、上期转移分别排序。".into(),
        "回看最近最多 156 期，按前 30 红全包开奖红球的期数排序，同次数按上述顺序。本期相同的 30 红池只留一份，最多取 5 池。".into(),
        "进入一个池得一票，先比票数，再比各榜名次分之和（第 1 名 32 分，逐名减 1）。同分按期次种子排序。".into(),
    ]
}

pub(super) fn scores(request: &Request<'_>) -> Scores {
    let draws = request.history.iter().rev();
    if request.role == Role::Challenger {
        let sample = sample_size(request);
        let mut scores = Scores {
            red: [sample; 34],
            blue: [sample; 17],
            sample,
            votes: None,
            note: None,
        };
        for (gap, draw) in draws.take(sample).enumerate() {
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
        sample: sample_size(request),
        votes: None,
        note: None,
    };
    let mut frequency = [0usize; 34];
    for (index, draw) in draws.take(WINDOW).enumerate() {
        let weight = if index < RECENT_DRAWS {
            RECENT_WEIGHT
        } else {
            1
        };
        for &number in &draw.main {
            scores.red[number as usize] += weight;
            frequency[number as usize] += 1;
        }
        for &number in &draw.extra {
            scores.blue[number as usize] += weight;
        }
    }
    if uses_consensus(request) {
        let order = number_order(request, "pool", &frequency);
        let ranking = consensus::rank(request.history, request.issue, &order[..RED_POOL]);
        scores.red = ranking.scores;
        scores.votes = Some(ranking.votes);
        scores.note = Some(ranking.note);
    }
    scores
}

/// Names the strategy behind compound and banker forms. Their numbers come from `scores`.
pub(super) fn generate_reference(request: &Request<'_>) -> Plan {
    let (name, version) = if request.role == Role::Challenger {
        ("遗漏回补", "omission-v2")
    } else if uses_consensus(request) {
        ("多池投票", VERSION)
    } else {
        ("近期频次加权", SHORT_VERSION)
    };
    request.plan(
        name,
        version,
        vec![],
        vec![],
        vec![],
        Trace {
            sample_size: Some(sample_size(request)),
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
    let mut counts = [0usize; 34];
    for draw in request.history.iter().rev().take(WINDOW) {
        for &n in &draw.main {
            counts[n as usize] += 1;
        }
    }
    // Preserve the existing blue allocation, including the 33 red tie draws.
    let mut rank: Vec<_> = reds
        .iter()
        .map(|&n| (n, counts[n as usize], rng.next()))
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
    if request.role == Role::Primary {
        return primary(request, &blue_order, &counts);
    }

    rank.sort_by_key(|&(_, count, tie)| (std::cmp::Reverse(count), tie));
    let pool: Vec<_> = rank.iter().take(RED_POOL).map(|row| row.0).collect();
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
            votes: None,
            score: None,
        })
        .collect();
    let window = request.history.len().min(WINDOW);
    request.plan(
        "宽池分散",
        if request.count == super::ARCHIVE_TICKETS { "wide-v1" } else { "wide-prefix-v2" },
        tickets,
        vec![
            format!("按近 {window} 期红球出现次数排序，取前 {RED_POOL} 个进入候选池；同次数用期次种子确定顺序。"),
            format!("组票优先使用出现较少的候选红球，实际覆盖 {covered} 个；蓝球在各注间分散。"),
        ],
        explanations,
        Trace { main_ranks: rows, main_cutoff: Some(RED_POOL), sample_size: Some(window), candidate_count: Some(33), ..Trace::default() },
    )
}

// Treat the 24 ranks as four rows of six. Rotate each column separately.
// In each round of four lines every rank is used once. Between any two
// rounds, no shift difference occurs more than twice (overlap <= 2).
const SHIFTS: [[usize; 6]; 3] = [[0, 0, 0, 0, 0, 0], [0, 1, 2, 3, 0, 1], [0, 2, 1, 3, 1, 3]];

fn primary(request: &Request<'_>, blues: &[u8], recent: &[usize; 34]) -> Plan {
    let scores = scores(request);
    let order = number_order(request, "红球", &scores.red);
    let mut tickets = Vec::new();
    let mut explanations = Vec::new();
    for (i, &blue) in blues.iter().enumerate() {
        let ranks = std::array::from_fn::<_, 6, _>(|col| ((i + SHIFTS[i / 4][col]) % 4) * 6 + col);
        let mut reds = ranks.map(|rank| order[rank]);
        reds.sort_unstable();
        let details = ranks.map(|rank| format!("{:02}（第 {} 名）", order[rank], rank + 1));
        tickets.push(Ticket::new(reds.to_vec(), vec![blue]));
        explanations.push(format!(
            "第 {} 轮，每个红球第 {} 次入票。{}。蓝球 {blue:02} 本组只用一次。",
            i / 4 + 1,
            i / 4 + 1,
            details.join("、")
        ));
    }
    let rows = order
        .iter()
        .enumerate()
        .map(|(i, &number)| Candidate {
            number,
            rank: i + 1,
            occurrences: recent[number as usize],
            votes: scores.votes.map(|votes| votes[number as usize]),
            score: Some(scores.red[number as usize]),
        })
        .collect();
    let mut reasons = Vec::new();
    if let Some(note) = scores.note {
        reasons.push(note);
    }
    reasons.push(format!("前 {RED_POOL} 名组成红球池，本组 {} 注共用到 {} 个不同红球、{} 个不同蓝球。任意两注最多重合 2 个红球。", tickets.len(), RED_POOL.min(tickets.len()*6), tickets.len()));
    reasons.push("红球全部入池仍可能分散在不同单注中，排序分不代表中奖概率。".into());
    let (name, version) = if uses_consensus(request) {
        ("多池投票均衡覆盖", VERSION)
    } else {
        ("近期加权均衡覆盖", SHORT_VERSION)
    };
    request.plan(
        name,
        version,
        tickets,
        reasons,
        explanations,
        Trace {
            main_ranks: rows,
            main_cutoff: Some(RED_POOL),
            sample_size: Some(scores.sample),
            candidate_count: Some(33),
            ..Trace::default()
        },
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
                (Some(row), Some(cutoff)) if row.score.is_some() => {
                    let score = row.score.unwrap();
                    let votes = row.votes.map_or(String::new(), |v| format!("获 {v} 票，"));
                    let detail = format!("红球 {number:02} {votes}得 {score} 分，排第 {}。",row.rank);
                    if row.rank > cutoff {
                        ("排名未入选",format!("{detail}红球池只取前 {cutoff} 名。"))
                    } else {
                        ("入池未组票",format!("{detail}已入池，当前注数未覆盖该名次。"))
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Form, Game},
        games::{Random, forms, generate},
    };
    use std::collections::BTreeSet;

    fn draws() -> Vec<Draw> {
        let mut rng = Random::new("ssq-vote-test");
        (1..=HISTORY + 5)
            .map(|i| Draw {
                game: Game::Ssq,
                issue: format!("2025{i:03}"),
                date: "2025-01-01".parse().unwrap(),
                main: rng.sample(&(1..=33).collect::<Vec<_>>(), 6),
                extra: vec![rng.index(16) as u8 + 1],
                special: None,
                prizes: Default::default(),
                source: "fixture".into(),
                pool: None,
            })
            .collect()
    }

    fn request(history: &[Draw]) -> Request<'_> {
        Request {
            game: Game::Ssq,
            issue: "2026001",
            play: "standard",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history,
        }
    }

    #[test]
    fn primary_prefixes_balance_every_red_and_keep_distinct_blues() -> anyhow::Result<()> {
        let history = draws();
        for size in [
            0,
            consensus::MIN_HISTORY - 1,
            consensus::MIN_HISTORY,
            HISTORY,
        ] {
            let request = request(&history[..size]);
            let full = generate(&Request {
                count: 12,
                ..request
            })?;
            assert_eq!(full.trace.main_cutoff, Some(RED_POOL));
            assert_eq!(
                full.trace.main_ranks[0].votes.is_some(),
                size >= consensus::MIN_HISTORY
            );
            assert_eq!(
                full.tickets
                    .iter()
                    .map(|t| t.extra[0])
                    .collect::<BTreeSet<_>>()
                    .len(),
                12
            );
            let mut usage = [0; 34];
            for (i, t) in full.tickets.iter().enumerate() {
                assert!(t.main.windows(2).all(|p| p[0] < p[1]));
                assert!(
                    full.tickets[..i]
                        .iter()
                        .all(|old| overlap(&t.main, &old.main) <= 2)
                );
                for &n in &t.main {
                    usage[n as usize] += 1;
                }
                if (i + 1) % 4 == 0 {
                    assert_eq!(
                        generate(&Request {
                            count: i + 1,
                            ..request
                        })?
                        .tickets,
                        full.tickets[..=i]
                    );
                    for r in &full.trace.main_ranks {
                        assert_eq!(
                            usage[r.number as usize],
                            if r.rank <= RED_POOL { (i + 1) / 4 } else { 0 }
                        );
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn all_forms_share_the_vote_order_within_the_frequency_cut() -> anyhow::Result<()> {
        let history = draws();
        let request = request(&history);
        let plan = generate(&request)?;
        let ranks = &plan.trace.main_ranks;
        let mut freq = [0; 34];
        for d in history.iter().rev().take(30) {
            for &n in &d.main {
                freq[n as usize] += 1;
            }
        }
        let by_frequency = number_order(&request, "pool", &freq);
        let order: Vec<_> = ranks.iter().map(|r| r.number).collect();
        assert_eq!(
            order[..24].iter().collect::<BTreeSet<_>>(),
            by_frequency[..24].iter().collect()
        );
        assert!(
            ranks[..24]
                .windows(2)
                .all(|rows| rows[0].votes >= rows[1].votes)
        );
        assert!(ranks.windows(2).all(|rows| rows[0].score >= rows[1].score));
        assert_eq!(ranks.iter().map(|r| r.votes.unwrap()).sum::<usize>(), 150);
        for form in [Form::MultipleBoth, Form::DantuoBoth] {
            let structured = forms::generate_form(&request, form)?;
            let red = &structured.trace.pool_evidence[0];
            assert_eq!(red.reference, order);
            assert!(red.picks.iter().all(|pick| pick.source.contains("票")));
            assert!(structured.reasons.iter().any(|v| v.contains("156 期")));
        }
        assert_eq!(plan.trace.sample_size, Some(HISTORY));
        let limited = generate(&Request {
            history: &history[5..],
            ..request
        })?;
        assert_eq!(serde_json::to_value(plan)?, serde_json::to_value(limited)?);
        let future = Draw {
            issue: request.issue.into(),
            ..history.last().unwrap().clone()
        };
        assert!(
            generate(&Request {
                history: &[future],
                ..request
            })
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn longer_history_does_not_extend_the_challenger_omission_window() -> anyhow::Result<()> {
        let mut history = draws();
        for draw in history.iter_mut().rev().take(90) {
            draw.main = vec![1, 2, 3, 4, 5, 6];
            draw.extra = vec![1];
        }
        let request = Request {
            role: Role::Challenger,
            ..request(&history)
        };
        assert_eq!(scores(&request).red[7], 90);
        assert_eq!(scores(&request).blue[2], 90);
        for form in [Form::Single, Form::DantuoBoth] {
            let before = forms::generate_form(
                &Request {
                    history: &history[history.len() - 90..],
                    ..request
                },
                form,
            )?;
            let after = forms::generate_form(&request, form)?;
            assert_eq!(serde_json::to_value(before)?, serde_json::to_value(after)?);
        }
        Ok(())
    }
}
