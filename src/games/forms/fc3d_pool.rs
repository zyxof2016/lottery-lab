use super::{Field, Selected, ZoneSpec, sizing::adaptive};
use crate::{
    domain::{NumberZone, Plan, PoolEvidence, PoolPick, Role, StructureKind},
    games::{Request, fc3d},
};
use std::cmp::Reverse;

type Code = [u8; 3];
/// Banker and pool digits of one zone as bit masks.
type Zone = (u16, u16);

/// Picks the bankers and pools whose expanded tickets have the highest summed strategy score.
pub(super) fn select(
    request: &Request<'_>,
    plan: &Plan,
    kind: StructureKind,
    specs: &[ZoneSpec],
) -> Selected {
    let search = Search::new(request, plan, kind, specs);
    let (zones, total) = search.best();
    let scores = fc3d::scores(request, true);
    let evidence = search.evidence(&zones, &scores, request.role == Role::Challenger);
    let zones = zones
        .iter()
        .zip(specs)
        .map(|(&(bankers, pool), spec)| {
            let mut fixed: Vec<_> = digits(bankers).collect();
            if search.repeated {
                fixed.push(fixed[0]);
            }
            NumberZone {
                label: spec.label.into(),
                fixed,
                pool: digits(pool).collect(),
                take: spec.take,
            }
        })
        .collect();
    Selected {
        zones,
        evidence,
        total,
    }
}

pub(super) fn best_total(
    request: &Request<'_>,
    plan: &Plan,
    kind: StructureKind,
    specs: &[ZoneSpec],
) -> usize {
    Search::new(request, plan, kind, specs).best().1
}

fn bit(digit: u8) -> u16 {
    1 << digit
}

fn digits(mask: u16) -> impl Iterator<Item = u8> {
    (0..10).filter(move |&digit| mask & bit(digit) != 0)
}

/// Every `size`-digit set, enumerated in the seeded digit order.
fn subsets(order: &[u8; 10], size: usize) -> Vec<u16> {
    (0..1_u16 << 10)
        .filter(|mask| mask.count_ones() as usize == size)
        .map(|mask| {
            digits(mask)
                .map(|index| bit(order[usize::from(index)]))
                .sum()
        })
        .collect()
}

struct Search<'a> {
    kind: StructureKind,
    specs: &'a [ZoneSpec],
    /// A group 3 ticket form whose banker is the repeated digit of every ticket.
    repeated: bool,
    /// Strategy score of each legal ticket of the play.
    codes: Vec<(Code, usize)>,
    /// Issue-seeded digit order of each zone. Equal totals keep the first candidate in this order.
    orders: Vec<[u8; 10]>,
}

impl<'a> Search<'a> {
    fn new(request: &Request<'_>, plan: &Plan, kind: StructureKind, specs: &'a [ZoneSpec]) -> Self {
        let codes = plan
            .trace
            .ranked_codes
            .iter()
            .zip(&plan.trace.digit_scores)
            .map(|(code, parts)| {
                let code = code.as_bytes();
                (
                    [code[0] - b'0', code[1] - b'0', code[2] - b'0'],
                    parts.digit_frequency + parts.sum_bonus,
                )
            })
            .collect();
        let orders = specs
            .iter()
            .map(|spec| {
                let mut rng = request.rng(spec.label);
                let mut order: Vec<_> = (0..10_u8).map(|digit| (rng.next(), digit)).collect();
                order.sort_unstable();
                std::array::from_fn(|index| order[index].1)
            })
            .collect();
        Self {
            kind,
            specs,
            repeated: kind == StructureKind::Group3 && specs[0].fixed == 2,
            codes,
            orders,
        }
    }

    /// Whether the ticket form expands to this ticket. Mirrors `forms::expand`.
    fn contains(&self, zones: &[Zone], code: Code) -> bool {
        let (bankers, pool) = zones[0];
        match self.kind {
            StructureKind::Positions => zones
                .iter()
                .zip(code)
                .all(|(&(_, pool), digit)| pool & bit(digit) != 0),
            StructureKind::Group3 if self.repeated => {
                let single = if code[0] == code[1] { code[2] } else { code[0] };
                bankers == bit(code[1]) && pool & bit(single) != 0
            }
            _ => {
                let used = code.iter().fold(0, |mask, &digit| mask | bit(digit));
                bankers & !used == 0 && used & !(bankers | pool) == 0
            }
        }
    }

    fn total(&self, zones: &[Zone]) -> usize {
        self.codes
            .iter()
            .filter(|&&(code, _)| self.contains(zones, code))
            .map(|&(_, score)| score)
            .sum()
    }

    fn best(&self) -> (Vec<Zone>, usize) {
        if self.kind == StructureKind::Positions {
            return self.best_positions();
        }
        let spec = &self.specs[0];
        let order = &self.orders[0];
        let pools = subsets(order, spec.total - spec.fixed);
        let mut best: Option<(Zone, usize)> = None;
        for bankers in subsets(order, adaptive::distinct_bankers(spec, self.kind)) {
            for &pool in pools.iter().filter(|&&pool| pool & bankers == 0) {
                let total = self.total(&[(bankers, pool)]);
                if best.is_none_or(|(_, top)| total > top) {
                    best = Some(((bankers, pool), total));
                }
            }
        }
        let (zone, total) = best.expect("the ticket form has a legal selection");
        (vec![zone], total)
    }

    fn best_positions(&self) -> (Vec<Zone>, usize) {
        const WEIGHT: [usize; 3] = [100, 10, 1];
        let mut table = [0_usize; 1000];
        for &(code, score) in &self.codes {
            table[(0..3)
                .map(|i| usize::from(code[i]) * WEIGHT[i])
                .sum::<usize>()] = score;
        }
        let choices: Vec<_> = self
            .specs
            .iter()
            .zip(&self.orders)
            .map(|(spec, order)| subsets(order, spec.total))
            .collect();
        // Enumerate two positions. Per-digit gains then give the best pool of the widest one exactly.
        let last = (0..3).max_by_key(|&i| choices[i].len()).unwrap();
        let (a, b) = match last {
            0 => (1, 2),
            1 => (0, 2),
            _ => (0, 1),
        };
        let mut best: Option<([u16; 3], usize)> = None;
        for &first in &choices[a] {
            // Scores summed over the first pool, by the digits of the other two positions.
            let mut partial = [[0_usize; 10]; 10];
            for x in digits(first) {
                for (y, row) in partial.iter_mut().enumerate() {
                    let base = usize::from(x) * WEIGHT[a] + y * WEIGHT[b];
                    for (digit, sum) in row.iter_mut().enumerate() {
                        *sum += table[base + digit * WEIGHT[last]];
                    }
                }
            }
            for &second in &choices[b] {
                let mut gains = [0_usize; 10];
                for y in digits(second) {
                    for (gain, sum) in gains.iter_mut().zip(&partial[usize::from(y)]) {
                        *gain += sum;
                    }
                }
                let mut ranked = self.orders[last];
                ranked.sort_by_key(|&digit| Reverse(gains[usize::from(digit)]));
                let picked = &ranked[..self.specs[last].total];
                let total = picked.iter().map(|&digit| gains[usize::from(digit)]).sum();
                if best.is_none_or(|(_, top)| total > top) {
                    let mut pools = [0; 3];
                    pools[a] = first;
                    pools[b] = second;
                    pools[last] = picked.iter().map(|&digit| bit(digit)).sum();
                    best = Some((pools, total));
                }
            }
        }
        let (pools, total) = best.expect("each position has a legal pool");
        (pools.iter().map(|&pool| (0, pool)).collect(), total)
    }

    fn evidence(&self, zones: &[Zone], scores: &fc3d::Scores, follow: bool) -> Vec<PoolEvidence> {
        let total = self.total(zones);
        zones
            .iter()
            .zip(self.specs)
            .enumerate()
            .map(|(index, (&(bankers, pool), spec))| {
                let position = match spec.field {
                    Field::Position(position) => Some(position),
                    _ => None,
                };
                let pick = |digit: u8| {
                    let (count, sum) = self
                        .codes
                        .iter()
                        .filter(|&&(code, _)| {
                            position.map_or(code.contains(&digit), |i| code[i] == digit)
                                && self.contains(zones, code)
                        })
                        .fold((0, 0), |(count, sum), &(_, score)| (count + 1, sum + score));
                    // A zone without a position covers every position of the play.
                    let score: usize = match position {
                        Some(i) => scores.digits[i][usize::from(digit)],
                        None => scores
                            .digits
                            .iter()
                            .map(|row| row[usize::from(digit)])
                            .sum(),
                    };
                    let weighted = match (position, follow) {
                        (Some(_), true) => format!("{}跟随分 {score}", spec.label),
                        (None, true) => format!("各位置跟随分共 {score}"),
                        (Some(_), false) => format!("{}加权出现 {score} 次", spec.label),
                        (None, false) => format!("各位置加权共出现 {score} 次"),
                    };
                    let pick = PoolPick {
                        number: digit,
                        banker: bankers & bit(digit) != 0,
                        source: format!("{weighted}，所在 {count} 注合计 {sum} 分"),
                    };
                    (pick, sum)
                };
                let mut picks: Vec<_> = digits(bankers).map(|digit| pick(digit).0).collect();
                if self.repeated {
                    picks.push(picks[0].clone());
                }
                let mut pooled: Vec<_> = digits(pool).map(pick).collect();
                pooled.sort_by_key(|(_, sum)| Reverse(*sum));
                picks.extend(pooled.into_iter().map(|(pick, _)| pick));

                // Unselected digits are ordered by the total they reach when swapped into the pool.
                let mut rest: Vec<_> = self.orders[index]
                    .iter()
                    .filter(|&&digit| (bankers | pool) & bit(digit) == 0)
                    .map(|&digit| {
                        let swapped = digits(pool)
                            .map(|out| {
                                let mut zones = zones.to_vec();
                                zones[index].1 = (pool ^ bit(out)) | bit(digit);
                                self.total(&zones)
                            })
                            .max()
                            .unwrap_or(0);
                        debug_assert!(swapped <= total);
                        (digit, swapped)
                    })
                    .collect();
                rest.sort_by_key(|&(_, swapped)| Reverse(swapped));
                let mut reference: Vec<_> = picks.iter().map(|pick| pick.number).collect();
                reference.dedup();
                reference.extend(rest.into_iter().map(|(digit, _)| digit));
                PoolEvidence {
                    label: spec.label.into(),
                    picks,
                    reference,
                    capped: vec![],
                }
            })
            .collect()
    }
}

pub(super) const SHAPE_RULE: &str = "同成本有多种规格时，比较主策略在各规格下能达到的最高总分，取最高的规格。同分时胆拖优先少胆，定位复式优先默认分配。";

pub(super) fn selection_order(
    request: &Request<'_>,
    automatic: bool,
    ticket_reason: &str,
) -> Vec<String> {
    let mut order = vec![if request.role == Role::Challenger {
        fc3d::follow_rule(request.play == "direct")
    } else {
        format!(
            "用近 36 期给本玩法的全部合法组合计分，最近 {} 期的权重为其余期次的 {} 倍。",
            fc3d::RECENT_DRAWS,
            fc3d::RECENT_WEIGHT
        )
    }];
    if automatic {
        order.push(SHAPE_RULE.into());
    }
    order.extend([
        "枚举该规格下胆码、拖码或各位置号码的全部搭配，把展开后每一注的得分相加。".into(),
        "取总分最高的搭配。总分相同时，按期次种子确定先后。".into(),
        ticket_reason.into(),
    ]);
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Draw, Form, Game, Role, TicketStructure},
        games::forms::{expand, reference_plan, sizing},
    };
    use std::collections::BTreeSet;

    fn history() -> Vec<Draw> {
        let mut rng = crate::games::Random::new("fc3d-pool-fixture");
        (1..=40)
            .map(|index| Draw {
                game: Game::Fc3d,
                issue: Game::Fc3d.issue_for(2026, index),
                date: "2026-01-01".parse().unwrap(),
                main: (0..3).map(|_| rng.index(10) as u8).collect(),
                extra: vec![],
                special: None,
                prizes: Default::default(),
                source: "fixture".into(),
                pool: None,
            })
            .collect()
    }

    const SHAPES: [(&str, Form, &str); 9] = [
        ("direct", Form::Multiple, "0:2,0:3,0:1"),
        ("direct", Form::Multiple, "0:1,0:2,0:5"),
        ("direct", Form::Dantuo, "1:3"),
        ("direct", Form::Dantuo, "2:2"),
        ("group3", Form::Multiple, "0:4"),
        ("group3", Form::Dantuo, "1:3"),
        ("group3", Form::Dantuo, "2:4"),
        ("group6", Form::Multiple, "0:5"),
        ("group6", Form::Dantuo, "2:3"),
    ];

    #[test]
    fn selection_scores_exactly_the_expanded_tickets_and_no_swap_scores_higher()
    -> anyhow::Result<()> {
        let history = history();
        for (play, form, sizes) in SHAPES {
            let shape = sizing::prepare(Game::Fc3d, play, form, sizes)?;
            for role in [Role::Primary, Role::Challenger] {
                let request = Request {
                    game: Game::Fc3d,
                    issue: "2026041",
                    play,
                    count: 8,
                    role,
                    sample: 0,
                    history: &history,
                };
                let plan = reference_plan(&request)?;
                let search = Search::new(&request, &plan, shape.kind, &shape.specs);
                let selected = select(&request, &plan, shape.kind, &shape.specs);
                let tickets: BTreeSet<_> = expand(
                    Game::Fc3d,
                    &TicketStructure {
                        label: String::new(),
                        kind: shape.kind,
                        zones: selected.zones.clone(),
                    },
                )
                .into_iter()
                .map(|ticket| ticket.main)
                .collect();
                let (zones, total) = search.best();
                let scored: BTreeSet<_> = search
                    .codes
                    .iter()
                    .filter(|&&(code, _)| search.contains(&zones, code))
                    .map(|&(code, _)| code.to_vec())
                    .collect();
                assert_eq!(tickets, scored, "{play} {form:?} {sizes}");
                assert_eq!(
                    selected.total,
                    search
                        .codes
                        .iter()
                        .filter(|(code, _)| tickets.contains(code.as_slice()))
                        .map(|&(_, score)| score)
                        .sum::<usize>()
                );

                // Moving any single digit in or out of a zone never beats the selection.
                for index in 0..zones.len() {
                    let (bankers, pool) = zones[index];
                    for out in digits(bankers | pool) {
                        for digit in digits(!(bankers | pool)) {
                            let mut swapped = zones.clone();
                            swapped[index] = if bankers & bit(out) != 0 {
                                ((bankers ^ bit(out)) | bit(digit), pool)
                            } else {
                                (bankers, (pool ^ bit(out)) | bit(digit))
                            };
                            assert!(search.total(&swapped) <= total, "{play} {form:?} {sizes}");
                        }
                    }
                }
                for (zone, evidence) in selected.zones.iter().zip(&selected.evidence) {
                    assert_eq!(evidence.reference.len(), 10);
                    assert_eq!(evidence.picks.len(), zone.fixed.len() + zone.pool.len());
                }
            }
        }
        Ok(())
    }

    #[test]
    fn evidence_of_a_zone_without_positions_adds_up_every_position() -> anyhow::Result<()> {
        let history = history();
        let shape = sizing::prepare(Game::Fc3d, "direct", Form::Dantuo, "1:3")?;
        for role in [Role::Primary, Role::Challenger] {
            let request = Request {
                game: Game::Fc3d,
                issue: "2026041",
                play: "direct",
                count: 8,
                role,
                sample: 0,
                history: &history,
            };
            let plan = reference_plan(&request)?;
            let selected = select(&request, &plan, shape.kind, &shape.specs);
            let banker = &selected.evidence[0].picks[0];
            let rows = fc3d::scores(&request, true).digits;
            let score: usize = rows.iter().map(|row| row[usize::from(banker.number)]).sum();
            assert!(rows[1..].iter().flatten().any(|&value| value > 0));
            assert!(
                banker.source.contains(&format!(
                    "共{} {score}",
                    if role == Role::Primary { "出现" } else { "" }
                )),
                "{}",
                banker.source
            );
        }
        Ok(())
    }

    #[test]
    fn positional_search_matches_exhaustive_enumeration() -> anyhow::Result<()> {
        let history = history();
        let shape = sizing::prepare(Game::Fc3d, "direct", Form::Multiple, "0:2,0:1,0:2")?;
        let request = Request {
            game: Game::Fc3d,
            issue: "2026041",
            play: "direct",
            count: 8,
            role: Role::Challenger,
            sample: 0,
            history: &history,
        };
        let plan = reference_plan(&request)?;
        let search = Search::new(&request, &plan, shape.kind, &shape.specs);
        let pools: Vec<_> = shape
            .specs
            .iter()
            .zip(&search.orders)
            .map(|(spec, order)| subsets(order, spec.total))
            .collect();
        let mut exhaustive = 0;
        for &a in &pools[0] {
            for &b in &pools[1] {
                for &c in &pools[2] {
                    exhaustive = exhaustive.max(search.total(&[(0, a), (0, b), (0, c)]));
                }
            }
        }
        assert_eq!(search.best().1, exhaustive);
        Ok(())
    }

    #[test]
    fn equal_scores_do_not_favor_small_digits() -> anyhow::Result<()> {
        let shape = sizing::prepare(Game::Fc3d, "group6", Form::Dantuo, "1:3")?;
        let mut bankers = BTreeSet::new();
        for issue in 1..=40 {
            let issue = Game::Fc3d.issue_for(2026, issue);
            let request = Request {
                game: Game::Fc3d,
                issue: &issue,
                play: "group6",
                count: 8,
                role: Role::Primary,
                sample: 0,
                history: &[],
            };
            let plan = reference_plan(&request)?;
            let selected = select(&request, &plan, shape.kind, &shape.specs);
            bankers.insert(selected.zones[0].fixed[0]);
        }
        assert!(bankers.len() >= 8, "{bankers:?}");
        Ok(())
    }
}
