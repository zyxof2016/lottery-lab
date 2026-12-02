use super::{Selection, adaptive, layout, selection, sized_specs};
use crate::{
    domain::{Form, Game, Money, Plan, Role},
    games::{
        ARCHIVE_TICKETS, Request,
        forms::{self, SizingMode},
        generate,
    },
};
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_ARCHIVE_TICKETS: usize = 120;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetOption {
    pub cost: Money,
    pub ticket_count: usize,
    pub is_default: bool,
}

pub struct Budget {
    form: Form,
    pub option: BudgetOption,
    selection: Option<Selection>,
    adaptive: Vec<Selection>,
}

impl Budget {
    pub fn resolve(&self, request: &Request<'_>) -> anyhow::Result<ResolvedBudget<'_>> {
        let decision = if self.adaptive.is_empty() {
            None
        } else {
            let primary = generate(&Request {
                count: adaptive::REFERENCE_TICKETS,
                role: Role::Primary,
                sample: 0,
                ..*request
            })?;
            adaptive::choose(&self.adaptive, &primary, request.history.len())
        };
        Ok(ResolvedBudget {
            budget: self,
            decision,
        })
    }
}

pub struct ResolvedBudget<'a> {
    budget: &'a Budget,
    decision: Option<adaptive::Decision<'a>>,
}

impl ResolvedBudget<'_> {
    pub fn generate(&self, request: &Request<'_>) -> anyhow::Result<Plan> {
        let budget = self.budget;
        let plan = if let Some(decision) = &self.decision {
            forms::generate_sized(
                request,
                decision.selection,
                SizingMode::Adaptive {
                    reasons: &decision.reasons,
                    extra_budget: !budget.option.is_default,
                },
            )?
        } else if let Some(selection) = &budget.selection {
            forms::generate_sized(request, selection, SizingMode::Budget)?
        } else {
            forms::generate_form(request, budget.form)?
        };
        anyhow::ensure!(
            plan.cost == budget.option.cost && plan.tickets.len() == budget.option.ticket_count,
            "自动留档成本与展开注数不符"
        );
        Ok(plan)
    }
}

pub fn list(game: Game, play: &str, form: Form) -> anyhow::Result<Vec<Budget>> {
    let make_budget =
        |ticket_count: usize, selection: Option<Selection>, unit_cost: Money| Budget {
            form,
            option: BudgetOption {
                cost: ticket_count as Money * unit_cost,
                ticket_count,
                is_default: selection.is_none(),
            },
            selection,
            adaptive: vec![],
        };
    if form == Form::Single {
        let schema = forms::manual::schema(game, play, form)?;
        return Ok(vec![make_budget(ARCHIVE_TICKETS, None, schema.unit_cost)]);
    }

    let (options, template) = layout(game, play, form)?;
    let default_sizes: Vec<_> = options
        .zones
        .iter()
        .map(|zone| (zone.default_fixed, zone.default_pool))
        .collect();
    let (_, default_count) = sized_specs(game, form, &options, template.clone(), &default_sizes)?;
    let default_count = default_count as usize;
    let mut candidates = BTreeMap::new();
    let mut sizes = default_sizes.clone();
    for (index, zone) in options.zones.iter().enumerate() {
        let (default_fixed, default_pool) = default_sizes[index];
        for fixed in zone.fixed_min..=zone.fixed_max {
            for pool in zone.total_min.saturating_sub(fixed).max(1)..=zone.total_max - fixed {
                sizes[index] = (fixed, pool);
                let Ok((specs, count)) =
                    sized_specs(game, form, &options, template.clone(), &sizes)
                else {
                    continue;
                };
                if count > MAX_ARCHIVE_TICKETS as u128 || count == default_count as u128 {
                    continue;
                }
                // Prefer keeping the default banker count, then the smallest change to the pool.
                let rank = (fixed.abs_diff(default_fixed), pool.abs_diff(default_pool));
                let (best, choice) = candidates.entry(count as usize).or_insert((rank, None));
                if choice.is_none() || rank < *best {
                    *best = rank;
                    *choice = Some(selection(form, &options, specs, &sizes));
                }
            }
        }
        sizes[index] = default_sizes[index];
    }

    let lower = candidates
        .range(..default_count)
        .min_by_key(|&(&count, _)| count.abs_diff(default_count / 2))
        .map(|(&count, _)| count);
    let higher = candidates
        .range(default_count + 1..)
        .min_by_key(|&(&count, _)| count.abs_diff((default_count * 2).max(16)))
        .map(|(&count, _)| count);
    let third = if lower.is_none() {
        candidates
            .range(default_count + 1..)
            .filter(|&(&count, _)| Some(count) != higher)
            .min_by_key(|&(&count, _)| count.abs_diff((default_count * 4).max(32)))
            .map(|(&count, _)| count)
    } else if higher.is_none() {
        candidates
            .range(..default_count)
            .filter(|&(&count, _)| Some(count) != lower)
            .min_by_key(|&(&count, _)| count.abs_diff(default_count / 4))
            .map(|(&count, _)| count)
    } else {
        None
    };
    let mut budgets = vec![make_budget(default_count, None, options.unit_cost)];
    for count in [lower, higher, third].into_iter().flatten() {
        let (_, chosen) = candidates.remove(&count).unwrap();
        budgets.push(make_budget(count, chosen, options.unit_cost));
    }
    budgets.sort_by_key(|budget| budget.option.cost);
    if form.is_dantuo() {
        for budget in &mut budgets {
            budget.adaptive =
                adaptive::shapes(form, &options, &template, budget.option.ticket_count);
            anyhow::ensure!(!budget.adaptive.is_empty(), "胆拖成本档没有合法的号码规格");
        }
    }
    Ok(budgets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Draw, Role};

    #[test]
    fn supported_compound_and_banker_forms_cover_distinct_costs() -> anyhow::Result<()> {
        for game in Game::ALL {
            for (play, _) in game.plays() {
                for (form, _) in forms::options(game, &play) {
                    let budgets = list(game, &play, form)?;
                    assert_eq!(
                        budgets
                            .iter()
                            .filter(|budget| budget.option.is_default)
                            .count(),
                        1
                    );
                    if form == Form::Single {
                        assert_eq!(budgets.len(), 1);
                    } else {
                        assert!((2..=3).contains(&budgets.len()), "{game} {play} {form:?}");
                    }
                    assert!(
                        budgets
                            .windows(2)
                            .all(|pair| pair[0].option.cost < pair[1].option.cost)
                    );
                    for budget in budgets {
                        assert!(budget.option.ticket_count <= MAX_ARCHIVE_TICKETS);
                        for role in Role::ALL {
                            let request = Request {
                                game,
                                issue: "2026139",
                                play: &play,
                                count: ARCHIVE_TICKETS,
                                role,
                                sample: 0,
                                history: &[],
                            };
                            let plan = budget.resolve(&request)?.generate(&request)?;
                            assert_eq!(plan.extra_budget, !budget.option.is_default);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn draw_history_changes_bankers_at_the_same_cost_for_all_strategies() -> anyhow::Result<()> {
        let game = Game::Ssq;
        let play = game.default_play();
        let budget = list(game, play, Form::DantuoBoth)?
            .into_iter()
            .find(|budget| budget.option.is_default)
            .unwrap();
        let history = |concentrated| -> Vec<Draw> {
            (1..=10)
                .map(|index| Draw {
                    game,
                    issue: game.issue_for(2026, index),
                    date: "2026-01-01".parse().unwrap(),
                    main: vec![
                        1,
                        2,
                        3,
                        4,
                        5,
                        if concentrated { 5 + index as u8 } else { 6 },
                    ],
                    extra: vec![1],
                    special: None,
                    prizes: BTreeMap::new(),
                    source: "fixture".into(),
                    pool: None,
                })
                .collect()
        };
        let mut previous_version = None;
        for (concentrated, fixed_count) in [(false, 3), (true, 5)] {
            let history = history(concentrated);
            let request = Request {
                game,
                play,
                issue: "2026011",
                count: ARCHIVE_TICKETS,
                role: Role::Primary,
                sample: 0,
                history: &history,
            };
            let resolved = budget.resolve(&request)?;
            let mut sizes = None;
            for (role, sample) in [
                (Role::Primary, 0),
                (Role::Challenger, 0),
                (Role::Baseline, 0),
                (Role::Baseline, 15),
            ] {
                let plan = resolved.generate(&Request {
                    role,
                    sample,
                    ..request
                })?;
                assert_eq!(plan.cost, 1600);
                assert_eq!(plan.tickets.len(), 8);
                assert!(!plan.extra_budget);
                let zones = plan.structure.unwrap().zones;
                assert_eq!(zones[0].fixed.len(), fixed_count);
                let shape = zones
                    .iter()
                    .map(|zone| (zone.fixed.len(), zone.pool.len()))
                    .collect::<Vec<_>>();
                assert_eq!(&shape, sizes.get_or_insert_with(|| shape.clone()));
                if role == Role::Primary {
                    assert_eq!(
                        &plan.version,
                        previous_version.get_or_insert_with(|| plan.version.clone())
                    );
                    if concentrated {
                        assert_eq!(zones[0].fixed, vec![1, 2, 3, 4, 5]);
                    }
                }
            }
        }
        Ok(())
    }
}
