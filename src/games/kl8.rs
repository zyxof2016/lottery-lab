use super::{Request, add_spread_diagnosis, baseline, combinations, overlap, uncovered};
use crate::domain::{Candidate, Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashSet};

mod pick3;

const SHORT_WINDOW: usize = 20;
const LONG_WINDOW: usize = 60;
pub const PICK7_LARGE_PRESET_TICKETS: usize = 792;

pub(super) struct PoolRanking {
    pub name: &'static str,
    pub version: &'static str,
    pub sample_size: usize,
    pub order: Vec<String>,
    pub numbers: Vec<(u8, String)>,
    pub capped: Vec<u8>,
}

#[derive(Clone, Copy, Default)]
struct NumberStats {
    recent: usize,
    long: usize,
    missing: usize,
    tie: u64,
}

struct HistoryStats {
    numbers: [NumberStats; 81],
    latest: [bool; 81],
    sample_size: usize,
}

impl HistoryStats {
    fn new(request: &Request<'_>) -> Self {
        let sample_size = request.history.len().min(LONG_WINDOW);
        let mut rng = request.rng("structured-ranking");
        let mut numbers = std::array::from_fn(|_| NumberStats {
            missing: sample_size,
            tie: rng.next(),
            ..NumberStats::default()
        });
        let mut latest = [false; 81];
        for (age, draw) in request.history.iter().rev().take(LONG_WINDOW).enumerate() {
            for &number in &draw.main {
                let entry = &mut numbers[usize::from(number)];
                entry.recent += usize::from(age < SHORT_WINDOW);
                entry.long += 1;
                entry.missing = entry.missing.min(age);
                latest[usize::from(number)] |= age == 0;
            }
        }
        Self {
            numbers,
            latest,
            sample_size,
        }
    }

    fn ranked(&self, score: impl Fn(NumberStats) -> (usize, usize)) -> Vec<u8> {
        let mut values: Vec<u8> = (1..=80).collect();
        values.sort_by_key(|&number| {
            let stats = self.numbers[usize::from(number)];
            (Reverse(score(stats)), stats.tie)
        });
        values
    }
}

pub(super) fn banker_reference(request: &Request<'_>) -> Plan {
    let stats = HistoryStats::new(request);
    let rows = stats
        .ranked(|row| (row.recent, row.long))
        .into_iter()
        .enumerate()
        .map(|(index, number)| Candidate {
            number,
            rank: index + 1,
            occurrences: stats.numbers[usize::from(number)].recent,
        })
        .collect();
    request.plan(
        "近期开奖频次",
        "pool-rotation-v1",
        vec![],
        vec![],
        vec![],
        Trace {
            main_ranks: rows,
            sample_size: Some(stats.sample_size.min(SHORT_WINDOW)),
            ..Trace::default()
        },
    )
}

pub(super) fn structured_ranking(
    request: &Request<'_>,
    total: usize,
    bankers: usize,
) -> PoolRanking {
    let challenger = request.role == Role::Challenger;
    let latest_limit = (total.div_ceil(4) + 2)
        .max(total.saturating_sub(60))
        .min(total)
        .min(20);
    if challenger
        && request.play == "pick3"
        && bankers == 0
        && total == 7
        && request.history.len() >= pick3::HISTORY
    {
        return pick3::ranking(request, total, latest_limit);
    }
    let stats = HistoryStats::new(request);
    let recent = stats.ranked(|row| (row.recent, row.long));
    let long = stats.ranked(|row| (row.long, row.recent));
    let omission = stats.ranked(|row| (row.missing, row.long));
    let mut selected = Vec::with_capacity(80);
    let mut taken = [false; 81];
    let mut latest_taken = 0;
    let mut pick = |ranking: &[u8], source: &str| {
        let (rank, &number) = ranking
            .iter()
            .enumerate()
            .find(|&(_, &number)| {
                let i = usize::from(number);
                !taken[i] && (!stats.latest[i] || latest_taken < latest_limit)
            })
            .expect("legal pool size leaves an eligible lottery number");
        let i = usize::from(number);
        taken[i] = true;
        latest_taken += usize::from(stats.latest[i]);
        let row = stats.numbers[i];
        selected.push((
            number,
            format!(
                "{source}第 {} 名。近 {} 期出现 {} 次，近 {} 期出现 {} 次，当前遗漏 {} 期。",
                rank + 1,
                stats.sample_size.min(SHORT_WINDOW),
                row.recent,
                stats.sample_size,
                row.long,
                row.missing
            ),
        ));
    };
    let (bank_rank, bank_label) = if challenger {
        (&long, "长期频次")
    } else {
        (&recent, "近期频次")
    };
    for _ in 0..bankers {
        pick(bank_rank, bank_label);
    }
    let sources = [
        (&recent, "近期频次"),
        (&long, "长期频次"),
        (&omission, "遗漏"),
    ];
    let offset = request.rng("structured-rotation").index(sources.len());
    for step in 0..total - bankers {
        let (rank, label) = if challenger {
            (bank_rank, bank_label)
        } else {
            sources[(step + offset) % sources.len()]
        };
        pick(rank, label);
    }
    // Keep the remainder available for archive diagnostics, after the selected pool.
    let capped = if latest_taken == latest_limit {
        (1..=80)
            .filter(|&number| stats.latest[usize::from(number)] && !taken[usize::from(number)])
            .collect()
    } else {
        vec![]
    };
    selected.extend(
        recent
            .iter()
            .copied()
            .filter(|&number| !taken[usize::from(number)])
            .map(|number| (number, String::new())),
    );
    let first = if challenger {
        "按近期历史中的长期频次依次选入号码。".into()
    } else {
        format!(
            "按近期频次、长期频次和遗漏轮流取未入池号码，本期从{}开始。",
            sources[offset].1
        )
    };
    let mut order = vec![format!(
        "统计近 {SHORT_WINDOW} 期、近 {LONG_WINDOW} 期出现次数和当前遗漏。频次同分比较另一窗口，遗漏同分比较长期频次，仍同分由期次种子排序。"
    )];
    if bankers > 0 {
        order.push(format!("先按{bank_label}选 {bankers} 个胆码，再补齐拖码。"));
    }
    order.extend([
        first,
        format!("全池最多保留 {latest_limit} 个上期开奖号码。达到上限后跳过其余上期号码。"),
    ]);
    PoolRanking {
        name: if challenger {
            "长期频次号码池"
        } else {
            "多排序轮选号码池"
        },
        version: if challenger {
            "pool-frequency-v1"
        } else {
            "pool-rotation-v1"
        },
        sample_size: stats.sample_size,
        order,
        numbers: selected,
        capped,
    }
}

pub fn generate(request: &Request<'_>) -> Plan {
    let count: usize = request.play[4..].parse().unwrap();
    let values: Vec<_> = (1..=80).collect();
    if request.role == Role::Baseline {
        return baseline(request, |rng| {
            Ticket::new(rng.sample(&values, count), vec![])
        });
    }

    let candidates: BTreeSet<_> = if count == 1 {
        values.into_iter().map(|number| vec![number]).collect()
    } else {
        let mut rng = request.rng("exposure");
        (0..400).map(|_| rng.sample(&values, count)).collect()
    };
    let mut tie_breaks = request.rng("exposure-ties");
    let candidates: Vec<_> = candidates
        .into_iter()
        .map(|numbers| (numbers, tie_breaks.next()))
        .collect();
    let challenger = request.role == Role::Challenger;
    let mut uses = [0_usize; 81];
    let mut used_pairs = HashSet::new();
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut reasons = Vec::new();

    for _ in 0..request.count {
        let (numbers, _, new, repeats, pair_repeats) = candidates
            .iter()
            .filter(|(numbers, _)| !tickets.iter().any(|ticket| &ticket.main == numbers))
            .map(|(numbers, tie)| {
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
                (numbers, (score, *tie), new, repeats, pair_repeats)
            })
            .max_by_key(|(_, score, _, _, _)| *score)
            .unwrap();
        for &n in numbers {
            uses[n as usize] += 1;
        }
        used_pairs.extend(combinations(numbers, 2));
        tickets.push(Ticket::new(numbers.clone(), vec![]));
        reasons.push(format!(
            "本注新增覆盖 {new} 个号码，与任一已选注最多重叠 {repeats} 个，其中有 {pair_repeats} 对号码已在此前票组一起出现。"
        ));
    }

    let mut plan = request.plan(
        if challenger {
            "号码对去重"
        } else {
            "号码覆盖分散"
        },
        if challenger {
            "pairs-v2"
        } else {
            "coverage-v2"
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
            sampled: candidates
                .into_iter()
                .map(|(numbers, _)| Ticket::new(numbers, vec![]))
                .collect(),
            ..Trace::default()
        },
    );
    if count == 1 {
        plan.trace.selection_order[0] = "选一枚举 01–80 的全部候选，每注只取一个号码。".into();
    }
    plan.trace.selection_order[2] =
        "号码对指同一注中任选两个号码。评分相同时按期次种子的顺序取号。".into();
    plan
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
    use crate::{
        domain::{Form, Game},
        games::forms::{generate_form, sizing::budgets},
    };

    #[test]
    fn structured_pools_use_prior_draws_and_limit_latest_overlap() -> anyhow::Result<()> {
        let history = |offset: u8| Draw {
            game: Game::Kl8,
            issue: "2026320".into(),
            date: "2026-11-30".parse().unwrap(),
            main: (1 + offset..=20 + offset).collect(),
            extra: vec![],
            special: None,
            prizes: Default::default(),
            pool: None,
            source: "fixture".into(),
        };
        let first = history(0);
        let second = history(20);
        let base = Request {
            game: Game::Kl8,
            issue: "2026321",
            play: "pick10",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: std::slice::from_ref(&first),
        };
        let first_plan = generate_form(&base, Form::Multiple)?;
        let second_plan = generate_form(
            &Request {
                history: std::slice::from_ref(&second),
                ..base
            },
            Form::Multiple,
        )?;
        assert_ne!(first_plan.tickets, second_plan.tickets);
        assert_eq!(
            first_plan.tickets,
            generate_form(&base, Form::Multiple)?.tickets
        );
        assert_eq!((first_plan.tickets.len(), first_plan.cost), (11, 2200));
        assert_eq!(
            overlap(&first_plan.structure.unwrap().zones[0].pool, &first.main),
            5
        );
        assert!(!first_plan.trace.pool_evidence[0].capped.is_empty());
        assert!(
            generate_form(
                &Request {
                    issue: "2026320",
                    ..base
                },
                Form::Multiple
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn pick3_experiment_uses_recent_prior_draws_only_for_seven_number_pools() -> anyhow::Result<()>
    {
        let history: Vec<_> = (1..=61)
            .map(|index| Draw {
                game: Game::Kl8,
                issue: format!("2026{index:03}"),
                date: "2026-03-01".parse().unwrap(),
                main: (0..20).map(|offset| (index + offset) % 80 + 1).collect(),
                extra: vec![],
                special: None,
                prizes: Default::default(),
                pool: None,
                source: "fixture".into(),
            })
            .collect();
        let request = Request {
            game: Game::Kl8,
            issue: "2026062",
            play: "pick3",
            count: 8,
            role: Role::Challenger,
            sample: 0,
            history: &history,
        };
        let tiers = budgets::list(request.game, request.play, Form::Multiple)?;
        let generate = |cost, request: &Request| {
            tiers
                .iter()
                .find(|tier| tier.option.cost == cost)
                .unwrap()
                .resolve(request)?
                .generate(request)
        };
        let plan = generate(7000, &request)?;
        assert!(plan.version.starts_with("kl8-triple-coverage-v1"));
        assert_eq!(plan.trace.sample_size, Some(60));
        assert_eq!(plan.tickets.len(), 35);
        let pool = &plan.structure.as_ref().unwrap().zones[0].pool;
        assert_eq!(pool.len(), 7);
        assert!(overlap(pool, &history.last().unwrap().main) <= 4);
        assert_eq!(
            plan.tickets,
            generate(
                7000,
                &Request {
                    history: &history[1..],
                    ..request
                }
            )?
            .tickets
        );
        assert!(
            generate(
                7000,
                &Request {
                    history: &history[2..],
                    ..request
                }
            )?
            .version
            .contains("pool-frequency-v1")
        );
        assert!(
            generate(4000, &request)?
                .version
                .contains("pool-frequency-v1")
        );
        assert!(
            generate(
                7000,
                &Request {
                    role: Role::Primary,
                    ..request
                }
            )?
            .version
            .contains("pool-rotation-v1")
        );
        assert!(
            generate(
                7000,
                &Request {
                    issue: "2026061",
                    ..request
                }
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn pick7_frozen_budgets_follow_regular_dantuo_tiers() -> anyhow::Result<()> {
        let tiers = budgets::list(Game::Kl8, "pick7", Form::Dantuo)?;
        assert_eq!(
            tiers
                .iter()
                .map(|tier| tier.option.cost)
                .collect::<Vec<_>>(),
            vec![400, 1000, 3200]
        );
        Ok(())
    }

    #[test]
    fn single_pick_one_breaks_equal_scores_by_issue() {
        for role in [Role::Primary, Role::Challenger] {
            let request = Request {
                game: Game::Kl8,
                issue: "2026323",
                play: "pick1",
                count: 8,
                role,
                sample: 0,
                history: &[],
            };
            let current = generate(&request);
            let next = generate(&Request {
                issue: "2026324",
                ..request
            });
            assert_eq!(current.trace.candidate_count, Some(80));
            assert_eq!(current.cost, 1600);
            assert_eq!(current.tickets, generate(&request).tickets);
            assert_ne!(
                current.tickets.into_iter().collect::<BTreeSet<_>>(),
                next.tickets.into_iter().collect::<BTreeSet<_>>(),
            );
        }
    }
}
