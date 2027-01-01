//! A paired experiment on the primary ticket's pool. Never feeds back into
//! ticket selection, shape choice, accounting or any of the three roles.
use super::{Field, ZoneSpec, banker_hits, expand, kl8_lottery};
use crate::{
    domain::{
        BankerTrial, Draw, Game, Plan, PoolEvidence, Role, TrialModel, TrialPick, TrialResult,
        TrialRound, TrialZone,
    },
    games::{Request, settle_ticket},
};
use std::cmp::Reverse;

const VERSION: &str = "banker-vote-v1";
const KL8_VERSION: &str = "kl8-progressive-vote-v1";
const WINDOWS: [usize; 6] = [30, 60, 90, 120, 180, 360];
const METHODS: [&str; 5] = ["频次", "遗漏", "上期转移", "上期共现", "热度变化"];
const LONGEST: usize = 360;
const BLOCK: usize = 60;
pub(crate) const HISTORY: usize = LONGEST + 2 * BLOCK;
type Scores = [i32; 81];
type Grid<T> = [[T; WINDOWS.len()]; METHODS.len()];

struct Sample {
    numbers: Vec<usize>,
    mask: u128,
}

impl Sample {
    fn from_draw(draw: &Draw, field: Field) -> Self {
        let zone = match field {
            Field::Main => &draw.main,
            Field::Extra => &draw.extra,
            Field::Position(_) => unreachable!(),
        };
        let mut numbers: Vec<_> = zone.iter().map(|&n| usize::from(n)).collect();
        if draw.game == Game::Qlc
            && let Some(n) = draw.special
        {
            numbers.push(usize::from(n));
        }
        let mask = numbers.iter().fold(0, |mask, n| mask | (1u128 << n));
        Self { numbers, mask }
    }
}

// Traverse the prefix once, taking snapshots at the six window boundaries.
// The transition score centers overlap weights over exactly the same pairs.
fn scores(prefix: &[Sample], max: usize, mut visit: impl FnMut(usize, usize, &Scores)) {
    let latest = prefix.last().unwrap().mask;
    let mut freq = [0; 81];
    let mut gaps = [LONGEST as i32; 81];
    let mut joint = [0; 81];
    let mut weighted = [0; 81];
    let mut total = 0;
    let mut recent = [[0; 81]; WINDOWS.len()];
    let mut w = 0;
    let mut third = 0;
    for (age, row) in prefix.iter().rev().take(LONGEST).enumerate() {
        let overlap = (row.mask & latest).count_ones() as i32;
        for &n in &row.numbers {
            freq[n] += 1;
            gaps[n] = gaps[n].min(age as i32);
            joint[n] += overlap - ((latest >> n) & 1) as i32;
        }
        if age > 0 {
            total += overlap;
            for &n in &prefix[prefix.len() - age].numbers {
                weighted[n] += overlap;
            }
        }
        let size = age + 1;
        if third < WINDOWS.len() && size == WINDOWS[third] / 3 {
            recent[third] = freq;
            third += 1;
        }
        if size == WINDOWS[w] {
            let mut lift = [0; 81];
            let mut gap = [0; 81];
            let mut change = [0; 81];
            for n in 1..=max {
                let targets = freq[n] - ((row.mask >> n) & 1) as i32;
                lift[n] = age as i32 * weighted[n] - total * targets;
                gap[n] = gaps[n].min(size as i32);
                change[n] = recent[w][n] * 3 - freq[n];
            }
            for (m, values) in [&freq, &gap, &lift, &joint, &change]
                .into_iter()
                .enumerate()
            {
                visit(m, w, values);
            }
            w += 1;
        }
    }
}

// Credit a tie at the cutoff proportionally. Validation ranks the full zone,
// never today's pool, which itself depends on the validation draws.
fn hits(scores: &Scores, actual: &Sample, max: usize, k: usize) -> f64 {
    let mut sorted = *scores;
    let threshold = *sorted[1..=max].select_nth_unstable(max - k).1;
    let mut ahead = 0;
    let mut tied = 0;
    for &s in &scores[1..=max] {
        ahead += usize::from(s > threshold);
        tied += usize::from(s == threshold);
    }
    let share = (k - ahead) as f64 / tied as f64;
    actual
        .numbers
        .iter()
        .map(|&n| {
            if scores[n] == threshold {
                share
            } else {
                f64::from(scores[n] > threshold)
            }
        })
        .sum()
}

fn weights(history: &[Sample], max: usize, k: usize) -> Grid<u8> {
    let mut result = [[1; WINDOWS.len()]; METHODS.len()];
    for start in [LONGEST, LONGEST + BLOCK] {
        let mut credit = [[0.0; WINDOWS.len()]; METHODS.len()];
        for i in start..start + BLOCK {
            scores(&history[..i], max, |m, w, values| {
                credit[m][w] += hits(values, &history[i], max, k);
            });
        }
        let expected = (BLOCK * k * history[start].numbers.len()) as f64 / max as f64;
        for (row, observed) in result.iter_mut().zip(credit) {
            for (weight, count) in row.iter_mut().zip(observed) {
                *weight += u8::from(count > expected + 1e-9);
            }
        }
    }
    result
}

fn tally(models: &mut [TrialModel], pool: &[u8]) -> Vec<TrialPick> {
    for i in 0..models.len() {
        models[i].counted = !models[..i].iter().any(|prior| {
            prior
                .rounds
                .iter()
                .zip(&models[i].rounds)
                .all(|(a, b)| a.fixed == b.fixed)
        });
    }
    let mut ranking: Vec<_> = pool
        .iter()
        .map(|&number| {
            let mut pick = TrialPick {
                number,
                support: 0,
                points: 0,
            };
            for model in models.iter().filter(|m| m.counted) {
                let mut votes = 0;
                let mut points = 0;
                for r in model.rounds.iter().filter(|r| r.fixed.contains(&number)) {
                    votes += 1;
                    points += usize::from(r.weight);
                }
                if votes >= WINDOWS.len() / 2 {
                    pick.support += 1;
                    pick.points += points;
                }
            }
            pick
        })
        .collect();
    ranking.sort_by_key(|p| Reverse(p.points));
    ranking
}

fn zone(
    request: &Request<'_>,
    index: usize,
    spec: ZoneSpec,
    evidence: &PoolEvidence,
    skipped: Option<u8>,
) -> TrialZone {
    let history: Vec<_> = request.history[request.history.len() - HISTORY..]
        .iter()
        .map(|d| Sample::from_draw(d, spec.field))
        .collect();
    let pool: Vec<_> = evidence.picks.iter().map(|p| p.number).collect();
    if request.game != Game::Kl8 {
        return vote(index, spec, &history, &pool, None, None, skipped);
    }

    // Only use the prefix available on EVERY legal ticket at each count.
    // Neither adding drags nor switching pick widths may change an earlier vote.
    let mut previous = None;
    let latest = &request.history.last().unwrap().main;
    for k in 1..=spec.fixed {
        let width = (3..=10)
            .find(|&width| width - crate::games::kl8::minimum_positive_hits(width) >= k)
            .unwrap();
        previous = Some(vote(
            index,
            ZoneSpec { fixed: k, ..spec },
            &history,
            &pool[..=width],
            Some(latest),
            previous.as_ref(),
            skipped,
        ));
    }
    previous.unwrap()
}

fn vote(
    index: usize,
    spec: ZoneSpec,
    history: &[Sample],
    pool: &[u8],
    latest: Option<&[u8]>,
    prior: Option<&TrialZone>,
    skipped: Option<u8>,
) -> TrialZone {
    let max = spec.max as usize;
    let k = spec.fixed;
    let choose = |rank: &[u8], locked: &[u8]| {
        let mut fixed: Vec<u8> = if let Some(latest) = latest {
            let mut order = locked.to_vec();
            order.extend(rank.iter().filter(|n| !locked.contains(n)));
            kl8_lottery::take_ranked(&order, latest, k, skipped)
                .into_iter()
                .map(|p| p.0)
                .collect()
        } else {
            rank[..k].to_vec()
        };
        debug_assert_eq!(fixed.len(), k);
        fixed.sort_unstable();
        fixed
    };
    let weight = weights(history, max, k);
    let mut models: Vec<_> = METHODS
        .iter()
        .map(|name| TrialModel {
            name: name.to_string(),
            counted: true,
            rounds: vec![],
        })
        .collect();
    scores(history, max, |m, w, values| {
        let mut order = pool.to_vec();
        order.sort_by_key(|&n| Reverse(values[n as usize]));
        models[m].rounds.push(TrialRound {
            window: WINDOWS[w],
            weight: weight[m][w],
            fixed: choose(
                &order,
                prior.map_or(&[], |z| z.models[m].rounds[w].fixed.as_slice()),
            ),
        });
    });
    let ranking = tally(&mut models, pool);
    // Always keep the original bankers eligible. They form a feasible subset
    // even under the KL8 repeat cap and the skipped-banker exclusion.
    let eligible: Vec<_> = ranking
        .iter()
        .filter(|p| p.support >= 2 || pool[..k].contains(&p.number))
        .map(|p| p.number)
        .collect();
    let locked = prior.map_or_else(Vec::new, |z| z.fixed.clone());
    TrialZone {
        index,
        fixed: choose(&eligible, &locked),
        locked,
        models,
        ranking,
    }
}

pub(super) fn measure(
    request: &Request<'_>,
    specs: &[ZoneSpec],
    evidence: &[PoolEvidence],
    skipped: Option<u8>,
) -> Option<BankerTrial> {
    if request.role != Role::Primary
        || request.history.len() < HISTORY
        || !matches!(request.game, Game::Ssq | Game::Dlt | Game::Qlc | Game::Kl8)
    {
        return None;
    }
    let zones: Vec<_> = specs
        .iter()
        .enumerate()
        .filter(|(_, spec)| spec.fixed > 0)
        .map(|(index, &spec)| zone(request, index, spec, &evidence[index], skipped))
        .collect();
    (!zones.is_empty()).then(|| BankerTrial {
        version: if request.game == Game::Kl8 {
            KL8_VERSION
        } else {
            VERSION
        }
        .into(),
        zones,
    })
}

pub(crate) fn settle(plan: &Plan, draw: &Draw) -> Option<TrialResult> {
    let trial = plan.trace.banker_trial.as_ref()?;
    let mut structure = plan.structure.clone()?;
    let mut changed = false;
    for choice in &trial.zones {
        let z = structure.zones.get_mut(choice.index)?;
        if z.fixed != choice.fixed {
            changed = true;
            z.pool.append(&mut z.fixed);
            z.pool.retain(|n| !choice.fixed.contains(n));
            z.pool.sort_unstable();
            z.fixed.clone_from(&choice.fixed);
        }
    }
    let bankers = banker_hits(&structure, draw)?;
    let tickets = expand(draw.game, &structure);
    debug_assert_eq!(tickets.len(), plan.tickets.len());
    let mut wins = 0;
    let mut positive_wins = 0;
    for ticket in &tickets {
        let outcome = settle_ticket(draw.game, &plan.play, ticket, draw);
        if outcome.grade.is_some() {
            wins += 1;
            positive_wins += usize::from(outcome.main + outcome.extra > 0);
        }
    }
    Some(TrialResult {
        version: trial.version.clone(),
        changed,
        bankers,
        wins,
        positive_wins,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::{Form, Ticket},
        games::{
            self,
            forms::{self, SizingMode, sizing},
        },
    };

    fn fixture(game: Game) -> Vec<Draw> {
        (1..=HISTORY + 1)
            .map(|n| Draw {
                issue: game.issue_for(2026, n as u32),
                game,
                date: "2026-01-01".parse().unwrap(),
                main: (1..=game.shape().0 as u8).collect(),
                extra: if game == Game::Dlt {
                    vec![1, 2]
                } else {
                    vec![]
                },
                special: (game == Game::Qlc).then_some(8),
                prizes: Default::default(),
                pool: None,
                source: "fixture".into(),
            })
            .collect()
    }

    #[test]
    fn trial_scores_center_transitions_and_count_specials_and_short_term_changes() {
        let mut draws = fixture(Game::Qlc);
        draws[HISTORY].special = Some(9);
        let samples: Vec<_> = draws
            .iter()
            .map(|d| Sample::from_draw(d, Field::Main))
            .collect();
        let mut visits = 0;
        scores(&samples, 30, |m, w, s| {
            let size = WINDOWS[w] as i32;
            let expected = match m {
                0 => [size, size - 1, 1, 0],
                1 => [0, 1, 0, size],
                2 => [0, 0, 0, 0],
                3 => [size * 6 + 1, 7 * (size - 1), 7, 0],
                4 => [0, -2, 2, 0],
                _ => unreachable!(),
            };
            assert_eq!([s[1], s[8], s[9], s[10]], expected);
            visits += 1;
        });
        assert_eq!(visits, 30);
        let w = weights(&samples[..HISTORY], 30, 3);
        assert_eq!(w[0], [3; 6]);
        assert_eq!(w[1], [1; 6]);
        assert_eq!(w[2], [1; 6]); // all tied, each candidate gets 3/30 credit
        let mut s = [0; 81];
        s[1] = 3;
        s[2] = 2;
        s[9] = 2;
        assert_eq!(hits(&s, &samples[0], 30, 2), 1.5);
    }

    #[test]
    fn banker_trial_counts_distinct_stable_methods_only_and_keeps_tie_order() {
        let model = |numbers: [u8; 6], weight| TrialModel {
            name: String::new(),
            counted: true,
            rounds: WINDOWS
                .into_iter()
                .zip(numbers)
                .map(|(window, n)| TrialRound {
                    window,
                    weight,
                    fixed: vec![n],
                })
                .collect(),
        };
        let mut models = [
            model([1, 1, 1, 2, 2, 2], 1),
            model([1, 1, 1, 2, 2, 2], 3),
            model([1, 1, 1, 3, 3, 4], 2),
        ];
        let ranking = tally(&mut models, &[4, 3, 2, 1]);
        assert!(!models[1].counted);
        assert_eq!(
            ranking
                .into_iter()
                .map(|p| (p.number, p.points, p.support))
                .collect::<Vec<_>>(),
            [(1, 9, 2), (2, 3, 1), (4, 0, 0), (3, 0, 0)]
        );
    }

    #[test]
    fn banker_trial_keeps_primary_tickets_and_settles_both_zones_independently()
    -> anyhow::Result<()> {
        let history = fixture(Game::Dlt);
        let selection = sizing::prepare(Game::Dlt, "standard", Form::DantuoBoth, "3:3,1:2")?;
        let req = Request {
            game: Game::Dlt,
            issue: "27001",
            play: "standard",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: &history,
        };
        let generate = |r: &Request| forms::generate_sized(r, &selection, SizingMode::Custom);
        let mut plan = generate(&req)?;
        let original = generate(&Request {
            history: &history[2..],
            ..req
        })?;
        assert!(original.trace.banker_trial.is_none());
        assert_eq!(plan.tickets, original.tickets);
        assert_eq!(plan.cost, original.cost);
        assert_eq!(
            plan.trace.banker_trial,
            generate(&Request {
                history: &history[1..],
                ..req
            })?
            .trace
            .banker_trial
        );
        assert_eq!(
            plan.trace.banker_trial,
            generate(&Request { play: "add", ..req })?
                .trace
                .banker_trial
        );
        for role in [Role::Challenger, Role::Baseline] {
            assert!(
                generate(&Request { role, ..req })?
                    .trace
                    .banker_trial
                    .is_none()
            );
        }
        assert!(
            generate(&Request {
                issue: "26481",
                ..req
            })
            .is_err()
        );
        let zones = &plan.structure.as_ref().unwrap().zones;
        let trial = plan.trace.banker_trial.as_mut().unwrap();
        assert_eq!(trial.zones.len(), 2);
        // Force a known swap at both ends and independently enumerate its 3 x 2 lines.
        let front = zones[0].pool.clone();
        let back = zones[1].pool[0];
        trial.zones[0].fixed = front.clone();
        trial.zones[1].fixed = vec![back];
        let mut draw = history[0].clone();
        draw.main = front.clone();
        draw.main.extend(&zones[0].fixed[..2]);
        draw.main.sort_unstable();
        draw.extra = vec![back, zones[1].pool[1]];
        draw.extra.sort_unstable();
        draw.issue = req.issue.into();
        let mut wins = 0;
        for skip in 0..3 {
            let mut main = zones[0].fixed.clone();
            main.remove(skip);
            main.extend(&front);
            main.sort_unstable();
            for n in [zones[1].fixed[0], zones[1].pool[1]] {
                let mut extra = vec![back, n];
                extra.sort_unstable();
                wins += usize::from(
                    settle_ticket(
                        Game::Dlt,
                        "standard",
                        &Ticket::new(main.clone(), extra),
                        &draw,
                    )
                    .grade
                    .is_some(),
                );
            }
        }
        let result = games::settle(Game::Dlt, &plan, &draw);
        assert_eq!(result.bankers.unwrap().hits, 2);
        let other = result.banker_trial.unwrap();
        assert_eq!(other.bankers.hits, 4);
        assert!(other.changed);
        assert_eq!(other.wins, wins);
        assert_eq!(plan.tickets, original.tickets);
        Ok(())
    }

    #[test]
    fn banker_trial_enforces_kl8_exclusion_and_cap_in_every_round() -> anyhow::Result<()> {
        let history: Vec<_> = kl8_lottery::fixture()
            .into_iter()
            .cycle()
            .take(HISTORY)
            .enumerate()
            .map(|(i, mut d)| {
                d.issue = Game::Kl8.issue_for(2026, i as u32 + 1);
                d
            })
            .collect();
        let request = Request {
            game: Game::Kl8,
            issue: "2028001",
            play: "pick8",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: &history,
        };
        let plan = forms::generate_form(&request, Form::Dantuo)?;
        let evidence = &plan.trace.pool_evidence[0];
        let spec = super::super::template(Game::Kl8, "pick8", Form::Dantuo).1[0];
        let excluded = evidence.picks.iter().find(|p| !p.banker).unwrap().number;
        let result = measure(
            &request,
            &[spec],
            std::slice::from_ref(evidence),
            Some(excluded),
        )
        .unwrap()
        .zones
        .remove(0);
        let last = &history.last().unwrap().main;
        for fixed in result
            .models
            .iter()
            .flat_map(|m| m.rounds.iter().map(|r| &r.fixed))
            .chain([&result.fixed])
        {
            assert_eq!(fixed.len(), spec.fixed);
            assert!(!fixed.contains(&excluded));
            assert!(fixed.iter().filter(|n| last.contains(n)).count() <= spec.fixed / 2);
            assert!(
                fixed
                    .iter()
                    .all(|&n| evidence.picks.iter().any(|p| p.number == n))
            );
        }
        Ok(())
    }
}
