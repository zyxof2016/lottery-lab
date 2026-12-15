use super::{Selection, adaptive, exact_shapes, layout, selection, sized_specs};
use crate::{
    domain::{Form, Game, Money, Plan, Role, StructureKind},
    games::{
        ARCHIVE_TICKETS, Request,
        forms::{self, SizingMode},
    },
};
use serde::Serialize;
use std::collections::BTreeMap;

const MAX_ARCHIVE_TICKETS: usize = 120;
const COMPOUND_BUDGET_LIMITS: [Money; 4] = [1_000, 2_000, 5_000, 10_000];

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
    pub(crate) form: Form,
    pub option: BudgetOption,
    selection: Option<Selection>,
    adaptive: Vec<Selection>,
}

impl Budget {
    pub fn resolve(&self, request: &Request<'_>) -> anyhow::Result<ResolvedBudget<'_>> {
        let decision = if self.adaptive.is_empty() {
            None
        } else {
            let request = Request {
                role: Role::Primary,
                sample: 0,
                ..*request
            };
            let primary = forms::reference_plan(&request)?;
            if matches!(request.game, Game::Fc3d | Game::Ssq) {
                adaptive::choose_scored(&self.adaptive, &request, &primary)
            } else {
                adaptive::choose(&self.adaptive, &primary, request.history.len())
            }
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
            // Shapes can span more than one number zone, even when a cheaper old tier exists.
            for tickets in (1..=max_tickets).rev() {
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
            if game == Game::Ssq {
                // The blue count sets how often a tier wins, so each tier keeps its own. The draw
                // history only decides the red banker count.
                let blues = budget
                    .selection
                    .as_ref()
                    .map_or(template[1].total, |shape| shape.specs[1].total);
                budget
                    .adaptive
                    .retain(|shape| shape.specs[1].total == blues);
            }
            anyhow::ensure!(!budget.adaptive.is_empty(), "胆拖成本档没有合法的号码规格");
        }
    }
    if game == Game::Fc3d && options.kind == StructureKind::Positions {
        // The same pool sizes can sit on any position. The draw history decides which.
        let sizes = |shape: &Selection| {
            let mut sizes: Vec<_> = shape.specs.iter().map(|spec| spec.total).collect();
            sizes.sort_unstable();
            sizes
        };
        for budget in &mut budgets {
            let Some(selection) = &budget.selection else {
                continue;
            };
            let mut shapes =
                exact_shapes(game, form, &options, &template, budget.option.ticket_count);
            shapes.retain(|shape| sizes(shape) == sizes(selection));
            shapes.sort_by_key(|shape| shape.key != selection.key);
            budget.adaptive = shapes;
        }
    }
    budgets.retain(|budget| budget.option.cost <= forms::MAX_RECOMMENDED_COST);
    budgets.sort_by_key(|budget| budget.option.cost);
    Ok(budgets)
}

fn compound_limits(game: Game) -> impl Iterator<Item = Money> {
    let limits = if game == Game::Kl8 {
        &[][..]
    } else {
        &COMPOUND_BUDGET_LIMITS[..]
    };
    limits.iter().copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Draw, Plan, Role};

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
                    } else if form.is_dantuo() || game == Game::Kl8 {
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
                    let mut previous = None;
                    for budget in budgets {
                        assert!(budget.option.cost <= forms::MAX_RECOMMENDED_COST);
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
                            let mut plan = budget.resolve(&request)?.generate(&request)?;
                            if let Some(low) = &previous {
                                super::super::retention::attach(&request, low, &mut plan)?;
                            }
                            assert_eq!(plan.extra_budget, !budget.option.is_default);
                            assert_eq!(plan.budget_limits, budget.option.budget_limits);
                            assert!(plan.preset_label.is_none());
                            if role != Role::Primary {
                                assert!(plan.retention.is_none());
                                continue;
                            }
                            if let Some(low) = previous {
                                let pair = plan.retention.as_ref().unwrap();
                                assert_eq!(pair.lower_count, low.tickets.len());
                                assert_eq!(
                                    pair.kept,
                                    low.tickets
                                        .iter()
                                        .filter(|t| plan.tickets.contains(t))
                                        .count()
                                );
                                assert_eq!(pair.kept, pair.lower_count);
                                assert!(low.tickets.iter().all(|t| plan.tickets.contains(t)));
                                let base = plan.base_count.unwrap_or(plan.tickets.len());
                                let inputs = plan
                                    .structure
                                    .as_ref()
                                    .unwrap()
                                    .zones
                                    .iter()
                                    .map(|z| forms::manual::EntryNumbers {
                                        fixed: z.fixed.clone(),
                                        pool: z.pool.clone(),
                                    })
                                    .collect();
                                assert_eq!(
                                    forms::manual::schema(game, &play, form)?
                                        .tickets(game, form, inputs)?,
                                    plan.tickets[..base]
                                );
                                if let Some(alt) = &pair.alternative {
                                    assert!(alt.retention.is_none());
                                    assert_eq!(
                                        alt.tickets,
                                        budget.resolve(&request)?.generate(&request)?.tickets
                                    );
                                    assert_eq!(alt.cost, plan.cost);
                                    assert_eq!(
                                        pair.independent_kept,
                                        Some(
                                            low.tickets
                                                .iter()
                                                .filter(|t| alt.tickets.contains(t))
                                                .count()
                                        )
                                    );
                                }
                            }
                            previous = Some(plan);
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
            capped(Game::Dlt, "add", Form::MultipleBoth)?,
            BTreeMap::from([(10_000, 5400)])
        );
        Ok(())
    }

    #[test]
    fn kl8_pick_three_uses_regular_compound_costs_and_reference_tickets() -> anyhow::Result<()> {
        let budgets = list(Game::Kl8, "pick3", Form::Multiple)?;
        assert_eq!(
            budgets
                .iter()
                .map(|budget| budget.option.cost)
                .collect::<Vec<_>>(),
            [800, 4000, 7000]
        );
        for (role, version) in [
            (Role::Primary, "kl8-coverage-sample-ties-v1-multiple-v1"),
            (Role::Challenger, "kl8-pairs-sample-ties-v1-multiple-v1"),
        ] {
            let request = Request {
                game: Game::Kl8,
                issue: "2026324",
                play: "pick3",
                count: ARCHIVE_TICKETS,
                role,
                sample: 0,
                history: &[],
            };
            let plan = budgets[0].resolve(&request)?.generate(&request)?;
            assert_eq!(plan.version, version);
            let first_candidate = request
                .rng("exposure")
                .sample(&(1..=80).collect::<Vec<_>>(), 3);
            let picks = &plan.trace.pool_evidence[0].picks;
            assert_eq!(
                picks[..3]
                    .iter()
                    .map(|pick| pick.number)
                    .collect::<Vec<_>>(),
                first_candidate
            );
            assert!(
                picks[..3]
                    .iter()
                    .all(|pick| pick.source.contains("策略参考第 1 注"))
            );
        }
        Ok(())
    }

    fn fc3d_history(draws: impl Iterator<Item = [u8; 3]>) -> Vec<Draw> {
        draws
            .enumerate()
            .map(|(index, main)| Draw {
                game: Game::Fc3d,
                issue: Game::Fc3d.issue_for(2026, index as u32 + 1),
                date: "2026-01-01".parse().unwrap(),
                main: main.to_vec(),
                extra: vec![],
                special: None,
                prizes: BTreeMap::new(),
                source: "fixture".into(),
                pool: None,
            })
            .collect()
    }

    fn fc3d_plans(play: &str, form: Form, cost: Money, history: &[Draw]) -> Vec<Plan> {
        let budget = list(Game::Fc3d, play, form)
            .unwrap()
            .into_iter()
            .find(|budget| budget.option.cost == cost)
            .unwrap();
        let request = Request {
            game: Game::Fc3d,
            issue: "2026100",
            play,
            count: ARCHIVE_TICKETS,
            role: Role::Primary,
            sample: 0,
            history,
        };
        let resolved = budget.resolve(&request).unwrap();
        Role::ALL
            .into_iter()
            .map(|role| resolved.generate(&Request { role, ..request }).unwrap())
            .collect()
    }

    #[test]
    fn fc3d_banker_count_follows_the_best_total_at_the_same_cost() {
        // Digits 1 and 2 lead together, then only digit 1 leads three equal followers.
        let pair = fc3d_history((0..12).map(|index| [1, 2, 3 + index % 3]));
        let single =
            fc3d_history((0..12).map(|index| [[1, 2, 3], [1, 3, 4], [1, 2, 4]][index % 3]));
        for (history, bankers) in [(pair, vec![1, 2]), (single, vec![1])] {
            let plans = fc3d_plans("group6", Form::Dantuo, 600, &history);
            for plan in &plans {
                let zone = &plan.structure.as_ref().unwrap().zones[0];
                assert_eq!((zone.fixed.len(), zone.pool.len()), (bankers.len(), 3));
                assert_eq!(plan.tickets.len(), 3);
                assert!(plan.version.ends_with("-dantuo-adaptive-v1"));
            }
            assert_eq!(plans[0].structure.as_ref().unwrap().zones[0].fixed, bankers);
        }
    }

    #[test]
    fn fc3d_positional_compound_widens_the_position_with_the_flattest_history() {
        for wide in 0..3 {
            // Two positions always repeat one digit. The third one cycles through all ten.
            let history = fc3d_history((0..20).map(|index| {
                let mut main = [7, 7, 7];
                main[wide] = index % 10;
                main
            }));
            let plans = fc3d_plans("direct", Form::Multiple, 1000, &history);
            for plan in &plans {
                let zones = &plan.structure.as_ref().unwrap().zones;
                for (position, zone) in zones.iter().enumerate() {
                    assert_eq!(zone.pool.len(), if position == wide { 5 } else { 1 });
                }
                assert_eq!(plan.cost, 1000);
                assert_eq!(plan.budget_limits, [1000]);
                assert!(plan.version.ends_with("-multiple-adaptive-v1"));
            }
            for (position, zone) in plans[0]
                .structure
                .as_ref()
                .unwrap()
                .zones
                .iter()
                .enumerate()
            {
                if position != wide {
                    assert_eq!(zone.pool, [7]);
                }
            }
        }
    }

    #[test]
    fn ssq_banker_tiers_keep_their_blue_count_and_compare_red_bankers() -> anyhow::Result<()> {
        for (cost, blues, bankers) in [
            (800, 2, vec![5]),
            (1600, 2, vec![3, 5]),
            (3200, 4, vec![3, 5]),
        ] {
            let budget = list(Game::Ssq, "standard", Form::DantuoBoth)?
                .into_iter()
                .find(|budget| budget.option.cost == cost)
                .unwrap();
            let shapes = &budget.adaptive;
            assert!(shapes.iter().all(|shape| shape.specs[1].total == blues));
            let mut fixed: Vec<_> = shapes.iter().map(|shape| shape.specs[0].fixed).collect();
            fixed.sort_unstable();
            assert_eq!(fixed, bankers, "{cost}");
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
                assert_eq!(zones[1].pool.len(), 2);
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
