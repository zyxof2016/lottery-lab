use super::{Request, add_spread_diagnosis, baseline, combinations, overlap, uncovered};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};
use std::{cmp::Reverse, collections::HashSet};

pub const PICK7_LARGE_PRESET_TICKETS: usize = 792;
pub(super) const COVERAGE_VERSION: &str = "coverage-complete-v2";
pub(super) const PAIRS_VERSION: &str = "pairs-sample-ties-v1";
pub(super) const PROGRESSIVE_VERSION: &str = "progressive-singles-v1";

pub fn generate(request: &Request<'_>) -> Plan {
    let count: usize = request.play[4..].parse().unwrap();
    if request.role == Role::Primary && count >= 3 {
        return progressive(request, count);
    }
    generate_reference(request)
}

struct Group {
    tickets: Vec<Ticket>,
    reasons: Vec<String>,
    used: [bool; 81],
    pairs: HashSet<(u8, u8)>,
}

impl Group {
    fn new() -> Self {
        Self {
            tickets: Vec::new(),
            reasons: Vec::new(),
            used: [false; 81],
            pairs: HashSet::new(),
        }
    }

    fn metrics(&self, numbers: &[u8]) -> (usize, usize, usize) {
        let new = numbers.iter().filter(|&&n| !self.used[n as usize]).count();
        if new == numbers.len() {
            return (new, 0, 0);
        }
        let repeats = self
            .tickets
            .iter()
            .map(|ticket| overlap(&ticket.main, numbers))
            .max()
            .unwrap_or(0);
        let pair_repeats = combinations(numbers, 2)
            .iter()
            .filter(|pair| self.pairs.contains(*pair))
            .count();
        (new, repeats, pair_repeats)
    }

    fn push(&mut self, numbers: Vec<u8>, note: &str) {
        let (new, repeats, pair_repeats) = self.metrics(&numbers);
        for &n in &numbers {
            self.used[n as usize] = true;
        }
        self.pairs.extend(combinations(&numbers, 2));
        self.tickets.push(Ticket::new(numbers, vec![]));
        self.reasons.push(format!(
            "{note}本注新增覆盖 {new} 个号码，与任一已选注最多重叠 {repeats} 个，其中有 {pair_repeats} 对号码已在此前票组一起出现。"
        ));
    }
}

fn sample_group(request: &Request<'_>, count: usize) -> (Group, Trace) {
    let values: Vec<_> = (1..=80).collect();
    let mut rng = request.rng("exposure");
    let mut seen = HashSet::new();
    let candidates: Vec<_> = (0..400)
        .map(|_| rng.sample(&values, count))
        .filter(|numbers| seen.insert(numbers.clone()))
        .collect();
    let challenger = request.role == Role::Challenger;
    let mut group = Group::new();

    for _ in 0..request.count {
        let score = |numbers: &[u8]| {
            let (new, repeats, pair_repeats) = group.metrics(numbers);
            let rank = if challenger {
                (45 - pair_repeats, count - repeats, new)
            } else {
                (new, count - repeats, 45 - pair_repeats)
            };
            (rank, new)
        };
        let (chosen, (_, new)) = candidates
            .iter()
            .filter(|row| !group.tickets.iter().any(|ticket| &ticket.main == *row))
            .map(|numbers| (numbers, score(numbers)))
            // Keep the first sampled candidate when scores tie.
            .min_by_key(|(_, (rank, ..))| Reverse(*rank))
            .unwrap();
        let mut numbers = chosen.clone();
        let mut adjustment = String::new();
        if !challenger && new < count {
            // A finite sample need not contain a disjoint next line. Keep
            // every fresh pick and swap only the unavoidable sample repeats.
            let unused: Vec<_> = values
                .iter()
                .copied()
                .filter(|n| !group.used[*n as usize] && !numbers.contains(n))
                .collect();
            let change = unused.len().min(count - new);
            if change > 0 {
                let repeated: Vec<_> = numbers
                    .iter()
                    .copied()
                    .filter(|n| group.used[*n as usize])
                    .collect();
                let remove = rng.sample(&repeated, change);
                numbers.retain(|n| !remove.contains(n));
                numbers.extend(rng.sample(&unused, change));
                numbers.sort_unstable();
                adjustment = format!("用尚未覆盖的号码替换了候选中的 {change} 个重复号。");
            }
        }
        group.push(numbers, &adjustment);
    }

    let trace = Trace {
        candidate_count: Some(candidates.len()),
        sampled: candidates
            .into_iter()
            .map(|numbers| Ticket::new(numbers, vec![]))
            .collect(),
        ..Trace::default()
    };
    (group, trace)
}

// The experimental compound and banker pools still use the per-play sampler.
pub(super) fn generate_reference(request: &Request<'_>) -> Plan {
    let count: usize = request.play[4..].parse().unwrap();
    if request.role == Role::Baseline {
        let values: Vec<_> = (1..=80).collect();
        return baseline(request, |rng| {
            Ticket::new(rng.sample(&values, count), vec![])
        });
    }
    let (group, trace) = sample_group(request, count);
    let challenger = request.role == Role::Challenger;
    request.plan(
        if challenger {
            "号码对去重"
        } else {
            "单式优先覆盖未用号码"
        },
        if challenger {
            PAIRS_VERSION
        } else {
            COVERAGE_VERSION
        },
        group.tickets,
        vec![
            format!(
                "按选 {count} 的规则共产生 {} 个合法候选。",
                trace.sampled.len()
            ),
            if challenger {
                "优先减少跨注重复的号码对，再降低单注重叠。".into()
            } else {
                "先用完尚未覆盖的号码，再按最大重叠和重复号码对筛选。".into()
            },
        ],
        group.reasons,
        trace,
    )
}

// The first eight rows partition 01–80. At pick 8, rows 9 and 10 must
// restore columns 10 and 9. At pick 7 we also need column 8, but each of
// those three rows can hold only seven of its eight numbers.
fn extra_rows(rows: &[Vec<u8>]) -> Vec<Vec<u8>> {
    debug_assert_eq!(rows.len(), 8);
    let mut extra: Vec<Vec<_>> = (6..10)
        .rev()
        .map(|column| rows.iter().map(|row| row[column]).collect())
        .collect();
    for i in 0..3 {
        // Leave a different group out each time. Put all three missing
        // numbers first in row 12, followed by unused column-7 numbers.
        extra[i].rotate_left(i + 1);
        extra[3][i] = extra[i][7];
    }
    // At pick 8 the third extra row no longer needs to restore column 8.
    extra[2][7] = rows[2][6];
    for (i, row) in extra.iter_mut().enumerate() {
        // Spread the two extra slots over the eight original groups.
        row.extend([rows[2 * i][0], rows[2 * i + 1][0]]);
    }
    extra
}

fn progressive(request: &Request<'_>, width: usize) -> Plan {
    let anchor = Request {
        play: "pick10",
        count: request.count.min(8),
        ..*request
    };
    let (mut group, mut trace) = sample_group(&anchor, 10);
    let mut rng = anchor.rng("single-order");
    let mut rows: Vec<_> = group
        .tickets
        .iter()
        .map(|ticket| {
            let mut row = ticket.main.clone();
            row.sort_by_cached_key(|_| rng.next());
            row
        })
        .collect();
    if request.count > 8 {
        rows.extend(extra_rows(&rows));
    }

    // Shorter plays have their own coverage metrics. The ten-number
    // candidates must not be settled as if sampled for a narrower play.
    if width != 10 {
        group = Group::new();
        trace.sampled.clear();
    }
    for (i, row) in rows.iter().take(request.count).enumerate() {
        let order = row
            .iter()
            .map(|n| format!("{n:02}"))
            .collect::<Vec<_>>()
            .join(" ");
        let note = format!("本注取号顺序为 {order}，选 {width} 取前 {width} 个。");
        if let Some(reason) = group.reasons.get_mut(i) {
            reason.insert_str(0, &note);
        } else {
            let mut numbers = row[..width].to_vec();
            numbers.sort_unstable();
            group.push(numbers, &note);
        }
    }
    request.plan(
        "逐注递进单式",
        PROGRESSIVE_VERSION,
        group.tickets,
        vec![
            "选三至选十共用每注的取号顺序。每升一级，同一注只增加一个号码。".into(),
            format!(
                "本组 {} 注共覆盖 {} 个不同号码。增加注数时保留原有各注。",
                request.count,
                group.used.iter().filter(|&&used| used).count()
            ),
        ],
        group.reasons,
        trace,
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

pub fn minimum_positive_hits(pick: usize) -> usize {
    [usize::MAX, 1, 2, 2, 2, 3, 3, 4, 4, 4, 5][pick]
}

pub fn wins(pick: usize, hits: usize) -> bool {
    hits >= minimum_positive_hits(pick) || (hits == 0 && pick >= 7)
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

    #[test]
    fn primary_uses_every_available_slot_before_repeating_and_reports_actual_overlap()
    -> anyhow::Result<()> {
        let mut repaired = false;
        for picks in 1..=10 {
            let play = format!("pick{picks}");
            let request = Request {
                game: crate::domain::Game::Kl8,
                issue: "2026344",
                play: &play,
                count: 12,
                role: Role::Primary,
                sample: 0,
                history: &[],
            };
            let plan = super::super::generate(&request)?;
            let mut union = HashSet::new();
            for (i, line) in plan.tickets.iter().enumerate() {
                let fresh = line.main.iter().filter(|&&n| union.insert(n)).count();
                assert_eq!(union.len(), ((i + 1) * picks).min(80));
                assert_eq!(line.main.len(), picks);
                assert!(line.main.windows(2).all(|pair| pair[0] < pair[1]));
                let repeated = plan.tickets[..i]
                    .iter()
                    .map(|other| overlap(&other.main, &line.main))
                    .max()
                    .unwrap_or(0);
                assert!(repeated <= 2);
                assert!(plan.ticket_reasons[i].contains(&format!(
                    "新增覆盖 {fresh} 个号码，与任一已选注最多重叠 {repeated} 个"
                )));
                repaired |= plan.ticket_reasons[i].contains("替换");
            }
            for count in [4, 8] {
                let small = super::super::generate(&Request { count, ..request })?;
                assert!(plan.tickets.starts_with(&small.tickets));
                assert!(plan.ticket_reasons.starts_with(&small.ticket_reasons));
            }
        }
        assert!(repaired);
        Ok(())
    }

    #[test]
    fn progressive_singles_keep_each_number_and_the_original_first_eight_pick10_lines()
    -> anyhow::Result<()> {
        for issue in ["2026337", "2027001", "2027002"] {
            let request = Request {
                game: crate::domain::Game::Kl8,
                issue,
                play: "pick10",
                count: 12,
                role: Role::Primary,
                sample: 0,
                history: &[],
            };
            let reference = generate_reference(&Request {
                count: 8,
                ..request
            });
            let mut wider = super::super::generate(&request)?;
            assert!(wider.tickets.starts_with(&reference.tickets));
            assert_eq!(wider.trace.sampled, reference.trace.sampled);
            for width in (3..10).rev() {
                let play = format!("pick{width}");
                let narrow = super::super::generate(&Request {
                    play: &play,
                    ..request
                })?;
                assert_eq!(narrow.version, "kl8-progressive-singles-v1");
                assert_eq!(narrow.version, wider.version);
                assert!(narrow.trace.sampled.is_empty());
                assert_eq!(narrow.tickets.len(), 12);
                for (small, large) in narrow.tickets.iter().zip(&wider.tickets) {
                    assert_eq!(overlap(&small.main, &large.main), width);
                }
                wider = narrow;
            }
        }
        Ok(())
    }

    #[test]
    fn tied_samples_keep_the_first_draw_and_narrow_plays_take_its_prefix() -> anyhow::Result<()> {
        let values: Vec<_> = (1..=80).collect();
        for picks in 1..=10 {
            let play = format!("pick{picks}");
            for role in [Role::Primary, Role::Challenger] {
                let request = Request {
                    game: crate::domain::Game::Kl8,
                    issue: "2026329",
                    play: &play,
                    count: 8,
                    role,
                    sample: 0,
                    history: &[],
                };
                let plan = super::super::generate(&request)?;
                let expected = if role == Role::Primary && picks >= 3 {
                    let anchor = Request {
                        play: "pick10",
                        ..request
                    };
                    let mut first = anchor.rng("exposure").sample(&values, 10);
                    let mut rng = anchor.rng("single-order");
                    first.sort_by_cached_key(|_| rng.next());
                    first.truncate(picks);
                    first.sort_unstable();
                    first
                } else {
                    request.rng("exposure").sample(&values, picks)
                };
                assert_eq!(plan.tickets[0].main, expected, "{play} {role:?}");
                assert!(
                    plan.trace
                        .selection_order
                        .iter()
                        .any(|rule| rule.contains("最先抽到"))
                );
            }
        }
        Ok(())
    }
}
