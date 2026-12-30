//! Reassign bankers inside an already chosen pool, without changing the
//! budget, the number of bankers, or the set of numbers covered.
use super::{Field, ZoneSpec};
use crate::{
    domain::{Draw, Game, Role},
    games::Request,
};
use std::{cmp::Reverse, collections::BTreeMap};

const WINDOW: usize = 90;

#[derive(Clone, Copy)]
pub(super) enum Rule {
    Frequency,
    Omission,
    Transition,
}

impl Rule {
    pub(super) fn for_pool(request: &Request<'_>, specs: &[ZoneSpec]) -> Option<Self> {
        if request.role != Role::Primary || !specs.iter().any(|s| s.fixed > 0) {
            return None;
        }
        match request.game {
            Game::Dlt => Some(Self::Frequency),
            Game::Qlc => Some(Self::Omission),
            Game::Kl8 if specs[0].fixed >= 3 => Some(Self::Transition),
            _ => None,
        }
    }

    pub(super) fn version(self) -> &'static str {
        match self {
            Self::Frequency => "-banker-frequency-v1",
            Self::Omission => "-banker-gap-v1",
            Self::Transition => "-banker-lift-v1",
        }
    }

    pub(super) fn explanation(self, history: usize) -> String {
        if history < WINDOW {
            return format!("不足 {WINDOW} 期，沿用原候选顺序取胆。");
        }
        match self {
            Self::Frequency => "在已选号码池内，前后区分别按最近 90 期本区出现次数从高到低取胆。".into(),
            Self::Omission => "在已选号码池内，按最近 90 期遗漏期数从高到低取胆。基本号和特别号都算开出，未开出按 90 期计。".into(),
            Self::Transition => "三胆及以上在已选池内复排。取最近 90 期组成 89 对相邻开奖，按前一期与上期的重号数给后一期号码加分。总分乘 89，减去该号在后 89 期的出现次数乘全部重号数。按得分从高到低取胆，保留重号限制及初选跳过的号码限制。".into(),
        }
    }

    pub(super) fn sample(history: usize) -> usize {
        history.min(WINDOW)
    }

    fn scores(self, history: &[Draw], field: Field) -> [i32; 81] {
        let mut scores = [0; 81];
        match self {
            Self::Frequency => {
                for draw in history {
                    let zone = if matches!(field, Field::Extra) {
                        &draw.extra
                    } else {
                        &draw.main
                    };
                    for &n in zone {
                        scores[n as usize] += 1;
                    }
                }
            }
            Self::Omission => {
                scores.fill(history.len() as i32);
                for (age, draw) in history.iter().rev().enumerate() {
                    for &n in draw.main.iter().chain(&draw.special) {
                        scores[n as usize] = scores[n as usize].min(age as i32);
                    }
                }
            }
            Self::Transition => {
                let latest = &history.last().unwrap().main;
                let mut counts = [0; 81];
                let mut total = 0;
                // Enumerate adjacent draws only. Center the weights using the
                // same 89 target draws so a constant overlap gives a zero score.
                for pair in history.windows(2) {
                    let weight = pair[0].main.iter().filter(|n| latest.contains(n)).count() as i32;
                    total += weight;
                    for &n in &pair[1].main {
                        counts[n as usize] += 1;
                        scores[n as usize] += weight;
                    }
                }
                for (score, count) in scores.iter_mut().zip(counts) {
                    *score = *score * (history.len() as i32 - 1) - total * count;
                }
            }
        }
        scores
    }

    pub(super) fn assign(
        self,
        history: &[Draw],
        spec: ZoneSpec,
        pool: &mut [u8],
        sources: &mut BTreeMap<u8, String>,
        skipped: Option<u8>,
    ) {
        if spec.fixed == 0 || history.len() < WINDOW {
            return;
        }
        let history = &history[history.len() - WINDOW..];
        let scores = self.scores(history, spec.field);
        let mut ranked = pool.to_vec();
        ranked.sort_by_key(|&n| Reverse(scores[n as usize]));
        let mut fixed = Vec::with_capacity(spec.fixed);
        let mut repeats = 0;
        let latest = &history.last().unwrap().main;
        for n in ranked {
            if Some(n) == skipped {
                continue;
            }
            if matches!(self, Self::Transition) && latest.contains(&n) {
                if repeats == spec.fixed / 2 {
                    continue;
                }
                repeats += 1;
            }
            fixed.push(n);
            if fixed.len() == spec.fixed {
                break;
            }
        }
        // The original bankers always form a feasible subset. Preserve
        // the original relative order of every number that stays a drag.
        debug_assert_eq!(fixed.len(), spec.fixed);
        pool.sort_by_key(|n| fixed.iter().position(|v| v == n).unwrap_or(spec.fixed));
        for &n in pool.iter() {
            let score = scores[n as usize];
            let metric = match self {
                Self::Frequency => format!("近 90 期本区出现 {score} 次"),
                Self::Omission => format!("遗漏 {score} 期（含特别号）"),
                Self::Transition => format!("池内转移得分 {score}"),
            };
            let origin = sources.get_mut(&n).unwrap();
            *origin = format!("{metric}，初选依据为{origin}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::Form,
        games::forms::{self, SizingMode, kl8_lottery, sizing},
    };

    fn fixture(game: Game) -> Vec<Draw> {
        (1..=WINDOW + 1)
            .map(|i| Draw {
                game,
                issue: game.issue_for(2026, i as u32),
                date: "2026-01-01".parse().unwrap(),
                main: (1..=game.shape().0 as u8).collect(),
                extra: if game == Game::Dlt {
                    vec![6, 7]
                } else {
                    vec![]
                },
                special: (game == Game::Qlc).then_some(8),
                prizes: Default::default(),
                pool: None,
                source: "test".into(),
            })
            .collect()
    }

    #[test]
    fn dlt_ranks_the_two_zones_separately_and_uses_only_the_last_90_draws() {
        let mut history = fixture(Game::Dlt);
        history[0].main = vec![2, 3, 4, 5, 6];
        let mut pool = [6, 1, 7, 2, 8, 9];
        let mut sources = pool.iter().map(|&n| (n, String::new())).collect();
        let zone = forms::set("前区", Field::Main, 35, 5, 6, 2);
        Rule::Frequency.assign(&history[..89], zone, &mut pool, &mut sources, None);
        assert_eq!(pool, [6, 1, 7, 2, 8, 9]);
        Rule::Frequency.assign(&history, zone, &mut pool, &mut sources, None);
        assert_eq!(pool, [1, 2, 6, 7, 8, 9]);
        let back = forms::set("后区", Field::Extra, 12, 2, 6, 1);
        Rule::Frequency.assign(&history, back, &mut pool, &mut sources, None);
        assert_eq!(pool, [6, 1, 2, 7, 8, 9]);
    }

    #[test]
    fn qlc_omissions_reset_on_special_and_preserve_initial_ties() {
        let mut history = fixture(Game::Qlc);
        history.last_mut().unwrap().special = Some(9);
        let mut pool = [1, 9, 8, 15, 11, 10, 2, 3];
        let mut sources = pool.iter().map(|&n| (n, String::new())).collect();
        let zone = forms::set("号码", Field::Main, 30, 7, 8, 3);
        Rule::Omission.assign(&history, zone, &mut pool, &mut sources, None);
        assert_eq!(pool, [15, 11, 10, 1, 9, 8, 2, 3]);
        assert!(sources[&8].contains("遗漏 1 期"));
        assert!(sources[&9].contains("遗漏 0 期"));
    }

    #[test]
    fn kl8_transition_centers_on_the_same_successor_draws() {
        let mut history = fixture(Game::Kl8);
        history[1].main = (21..=40).collect();
        history[3].main = (41..=60).collect();
        let scores = Rule::Transition.scores(&history[..4], Field::Main);
        assert_eq!(scores, [0; 81]);
        history[0].main = (41..=60).collect();
        let scores = Rule::Transition.scores(&history[..4], Field::Main);
        assert_eq!(
            (scores[21], scores[1], scores[41], scores[61]),
            (40, -20, -20, 0)
        );
    }

    #[test]
    fn kl8_keeps_the_excluded_banker_out_and_respects_repeat_cap() {
        let history = fixture(Game::Kl8);
        let mut pool = [1, 2, 3, 21, 22, 23, 24, 25];
        let mut sources = pool.iter().map(|&n| (n, String::new())).collect();
        let zone = forms::set("号码", Field::Main, 80, 7, 8, 3);
        assert!(
            Rule::Transition
                .scores(&history, zone.field)
                .iter()
                .all(|&v| v == 0)
        );
        Rule::Transition.assign(&history, zone, &mut pool, &mut sources, Some(1));
        assert_eq!(pool, [2, 21, 22, 1, 3, 23, 24, 25]);
    }

    #[test]
    fn primary_uses_the_same_pool_for_fixed_banker_count_and_keeps_dlt_add_identical()
    -> anyhow::Result<()> {
        for (game, play, form, sizes) in [
            (Game::Dlt, "standard", Form::DantuoBoth, "3:3,1:2"),
            (Game::Qlc, "standard", Form::Dantuo, "3:5"),
            (Game::Kl8, "pick8", Form::Dantuo, "3:6"),
        ] {
            let history = if game == Game::Kl8 {
                kl8_lottery::fixture()
            } else {
                fixture(game)
            };
            let issue = game.issue_for(2027, 1);
            let selection = sizing::prepare(game, play, form, sizes)?;
            let request = Request {
                game,
                play,
                issue: &issue,
                count: 8,
                role: Role::Primary,
                sample: 0,
                history: &history,
            };
            let generate = |r: &Request| forms::generate_sized(r, &selection, SizingMode::Custom);
            let plan = generate(&request)?;
            assert!(plan.version.contains("-banker-"));
            assert_eq!(plan.tickets, generate(&request)?.tickets);
            for (i, z) in plan.structure.as_ref().unwrap().zones.iter().enumerate() {
                let mut original = if game == Game::Kl8 {
                    kl8_lottery::select(&history, selection.specs[i])
                        .order
                        .iter()
                        .map(|row| row.0)
                        .collect::<Vec<_>>()
                } else {
                    generate(&Request {
                        history: &[],
                        ..request
                    })?
                    .trace
                    .pool_evidence[i]
                        .reference
                        .clone()
                };
                original.truncate(z.fixed.len() + z.pool.len());
                original.sort_unstable();
                let mut selected = z.fixed.clone();
                selected.extend(&z.pool);
                selected.sort_unstable();
                assert_eq!(selected, original);
                assert!(
                    plan.tickets
                        .iter()
                        .all(|t| z.fixed.iter().all(|n| if i == 0 {
                            t.main.contains(n)
                        } else {
                            t.extra.contains(n)
                        }))
                );
            }
            if game == Game::Dlt {
                assert_eq!(
                    plan.tickets,
                    generate(&Request {
                        play: "add",
                        ..request
                    })?
                    .tickets
                );
            }
            for role in [Role::Challenger, Role::Baseline] {
                let other = generate(&Request { role, ..request })?;
                assert!(!other.version.contains("-banker-"));
                assert_eq!(plan.cost, other.cost);
            }
        }
        Ok(())
    }
}
