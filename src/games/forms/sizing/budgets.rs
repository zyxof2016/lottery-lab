use super::{Selection, adaptive, exact_shapes, layout, manual, selection, sized_specs};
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
const COMPOUND_BUDGET_LIMITS: [Money; 4] = [1_000, 2_000, 5_000, 10_000];
const KL8_EXTRA_COMPOUND_LIMITS: [Money; 3] = [20_000, 50_000, forms::MAX_RECOMMENDED_COST];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetOption {
    pub cost: Money,
    pub ticket_count: usize,
    pub is_default: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub budget_limits: Vec<Money>,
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
            let reference = Request {
                count: adaptive::REFERENCE_TICKETS,
                role: Role::Primary,
                sample: 0,
                ..*request
            };
            let primary = if request.game == Game::Kl8 {
                crate::games::kl8::banker_reference(&reference)
            } else {
                generate(&reference)?
            };
            adaptive::choose(
                &self.adaptive,
                request.game,
                &primary,
                request.history.len(),
            )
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
        let mut plan = if let Some(decision) = &self.decision {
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
        plan.budget_limits.clone_from(&budget.option.budget_limits);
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
                budget_limits: vec![],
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
    if form.is_multiple() {
        for limit in compound_limits(game) {
            let max_tickets = (limit / options.unit_cost) as usize;
            let ticket_range = if game == Game::Kl8 {
                let zone = &options.zones[0];
                let Some(tickets) = (zone.total_min..=zone.total_max)
                    .map(|pool| manual::combinations(pool, zone.width))
                    .take_while(|&tickets| tickets <= max_tickets as u128)
                    .last()
                else {
                    continue;
                };
                tickets as usize..=tickets as usize
            } else {
                1..=max_tickets
            };
            // Shapes can span more than one number zone, even when a cheaper old tier exists.
            for tickets in ticket_range.rev() {
                if let Some(budget) = budgets
                    .iter_mut()
                    .find(|budget| budget.option.ticket_count == tickets)
                {
                    budget.option.budget_limits.push(limit);
                    break;
                }
                if let Some(shape) = exact_shapes(game, form, &options, &template, tickets)
                    .into_iter()
                    .next()
                {
                    let mut budget = make_budget(tickets, Some(shape), options.unit_cost);
                    budget.option.budget_limits.push(limit);
                    budgets.push(budget);
                    break;
                }
            }
        }
    } else if form.is_dantuo() {
        for budget in &mut budgets {
            budget.adaptive =
                exact_shapes(game, form, &options, &template, budget.option.ticket_count);
            anyhow::ensure!(!budget.adaptive.is_empty(), "胆拖成本档没有合法的号码规格");
        }
    }
    budgets.retain(|budget| budget.option.cost <= forms::MAX_RECOMMENDED_COST);
    budgets.sort_by_key(|budget| budget.option.cost);
    Ok(budgets)
}

fn compound_limits(game: Game) -> impl Iterator<Item = Money> {
    let extra = if game == Game::Kl8 {
        &KL8_EXTRA_COMPOUND_LIMITS[..]
    } else {
        &[]
    };
    COMPOUND_BUDGET_LIMITS
        .into_iter()
        .chain(extra.iter().copied())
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
                    } else if form.is_dantuo() {
                        assert!((2..=3).contains(&budgets.len()), "{game} {play} {form:?}");
                        assert!(
                            budgets
                                .iter()
                                .all(|budget| budget.option.budget_limits.is_empty())
                        );
                    } else {
                        assert!(
                            (2..=3 + compound_limits(game).count()).contains(&budgets.len()),
                            "{game} {play} {form:?}"
                        );
                        for limit in compound_limits(game) {
                            let fitting = budgets
                                .iter()
                                .filter(|budget| budget.option.cost <= limit)
                                .next_back();
                            if let Some(budget) = fitting {
                                assert!(budget.option.budget_limits.contains(&limit));
                            }
                            assert!(
                                budgets
                                    .iter()
                                    .filter(|budget| budget.option.budget_limits.contains(&limit))
                                    .count()
                                    <= 1
                            );
                        }
                    }
                    assert!(
                        budgets
                            .windows(2)
                            .all(|pair| pair[0].option.cost < pair[1].option.cost)
                    );
                    for budget in budgets {
                        assert!(budget.option.cost <= forms::MAX_RECOMMENDED_COST);
                        if game != Game::Kl8 || !form.is_multiple() {
                            assert!(budget.option.ticket_count <= MAX_ARCHIVE_TICKETS);
                        }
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
                            assert_eq!(plan.budget_limits, budget.option.budget_limits);
                            assert!(plan.preset_label.is_none());
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn compound_caps_use_the_best_legal_amount_and_share_identical_tiers() -> anyhow::Result<()> {
        let capped = |game, play, form| -> anyhow::Result<BTreeMap<Money, Money>> {
            Ok(list(game, play, form)?
                .into_iter()
                .flat_map(|budget| {
                    budget
                        .option
                        .budget_limits
                        .into_iter()
                        .map(move |limit| (limit, budget.option.cost))
                })
                .collect())
        };
        assert_eq!(
            capped(Game::Ssq, "standard", Form::MultipleBoth)?,
            BTreeMap::from([(5000, 4200), (10_000, 9800)])
        );
        assert_eq!(
            capped(Game::Ssq, "standard", Form::MultipleFront)?,
            BTreeMap::from([(2000, 1400), (5000, 1400), (10_000, 5600)])
        );
        assert_eq!(
            capped(Game::Kl8, "pick10", Form::Multiple)?,
            BTreeMap::from([
                (5000, 2200),
                (10_000, 2200),
                (20_000, 13_200),
                (50_000, 13_200),
                (100_000, 57_200)
            ])
        );
        assert_eq!(
            capped(Game::Kl8, "pick3", Form::Multiple)?
                .range(20_000..)
                .map(|(&limit, &cost)| (limit, cost))
                .collect::<Vec<_>>(),
            vec![(20_000, 16_800), (50_000, 44_000), (100_000, 91_000)]
        );
        assert_eq!(
            capped(Game::Dlt, "add", Form::MultipleBoth)?,
            BTreeMap::from([(10_000, 5400)])
        );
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
