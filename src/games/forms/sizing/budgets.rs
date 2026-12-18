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

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BudgetOption {
    pub cost: Money,
    pub ticket_count: usize,
    pub is_default: bool,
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

    if forms::recommendation_block(game, play, form).is_some() {
        return Ok(vec![]);
    }
    let (options, template) = layout(game, play, form)?;
    let mut sizes: Vec<_> = options
        .zones
        .iter()
        .map(|zone| (zone.default_fixed, zone.default_pool))
        .collect();
    let (_, default_count) = sized_specs(game, form, &options, template.clone(), &sizes)?;
    anyhow::ensure!(
        default_count <= options.max_tickets as u128,
        "默认规格超出单票上限"
    );
    // Vary one pool at a time around the original ticket. Price is computed only
    // after expansion. Identical counts share a preset, keeping the first zone.
    let mut presets = BTreeMap::from([(default_count, None)]);
    for (index, zone) in options.zones.iter().enumerate() {
        for delta in [-1, 1, 2] {
            sizes[index].1 = zone.default_pool.saturating_add_signed(delta);
            let Ok((specs, count)) = sized_specs(game, form, &options, template.clone(), &sizes)
            else {
                continue;
            };
            if count <= options.max_tickets as u128 {
                presets
                    .entry(count)
                    .or_insert_with(|| Some(selection(form, &options, specs, &sizes)));
            }
        }
        sizes[index].1 = zone.default_pool;
    }
    let mut budgets: Vec<_> = presets
        .into_iter()
        .map(|(count, shape)| make_budget(count as usize, shape, options.unit_cost))
        .collect();
    if form.is_dantuo() {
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
    Ok(budgets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{Draw, Plan, Role};

    // Construct a valid draw that hits the open slots of one line and none of
    // its bankers. Verify with the real prize engine, excluding KL8 zero hits.
    fn verify_missed_bankers(game: Game, plan: &Plan) -> anyhow::Result<()> {
        let zones = &plan.structure.as_ref().unwrap().zones;
        let (main, max, extra, extra_max) = game.shape();
        let draw_zone = |index: usize, count: usize, max: u8| {
            let Some(zone) = zones.get(index) else {
                return vec![];
            };
            let mut numbers = zone.pool[..zone.take].to_vec();
            for n in 1..=max {
                if numbers.len() == count {
                    break;
                }
                if !numbers.contains(&n) && !zone.fixed.contains(&n) {
                    numbers.push(n);
                }
            }
            numbers.sort_unstable();
            assert!(zone.fixed.iter().all(|n| !numbers.contains(n)));
            numbers
        };
        let main = draw_zone(0, main, max);
        let draw = Draw {
            game,
            issue: game.issue_for(2026, 139),
            date: "2026-12-04".parse()?,
            special: if game == Game::Qlc {
                (1..=max).find(|n| !main.contains(n) && !zones[0].fixed.contains(n))
            } else {
                None
            },
            main,
            extra: draw_zone(1, extra, extra_max),
            prizes: BTreeMap::new(),
            source: "fixture".into(),
            pool: None,
        };
        draw.validate()?;
        let result = crate::games::settle_ticket(game, &plan.play, &plan.tickets[0], &draw);
        assert!(
            result.grade.is_some() && result.main + result.extra > 0,
            "{game} {} {:?} {:?}",
            plan.play,
            plan.form,
            zones
        );
        Ok(())
    }

    #[test]
    fn all_presets_are_complete_tickets_with_a_prize_path_without_bankers() -> anyhow::Result<()> {
        for game in Game::ALL {
            for (play, _) in game.plays() {
                for (form, _) in forms::options(game, &play) {
                    let budgets = list(game, &play, form)?;
                    if forms::recommendation_block(game, &play, form).is_some() {
                        assert!(budgets.is_empty());
                        continue;
                    }
                    assert_eq!(budgets.iter().filter(|b| b.option.is_default).count(), 1);
                    if form == Form::Single {
                        assert_eq!(budgets.len(), 1);
                        continue;
                    }
                    assert!(budgets.len() >= 2, "{game} {play} {form:?}");
                    assert!(
                        budgets
                            .windows(2)
                            .all(|pair| pair[0].option.cost < pair[1].option.cost)
                    );
                    let schema = forms::manual::schema(game, &play, form)?;
                    for budget in budgets {
                        assert!(budget.option.cost <= forms::MAX_RECOMMENDED_COST);
                        let request = Request {
                            game,
                            issue: "2026139",
                            play: &play,
                            count: ARCHIVE_TICKETS,
                            role: Role::Primary,
                            sample: 0,
                            history: &[],
                        };
                        let resolved = budget.resolve(&request)?;
                        for role in Role::ALL {
                            let plan = resolved.generate(&Request { role, ..request })?;
                            assert_eq!(plan.extra_budget, !budget.option.is_default);
                            assert!(plan.retention.is_none() && plan.base_count.is_none());
                            assert!(plan.budget_limits.is_empty());
                            assert_eq!(plan.cost, schema.unit_cost * plan.tickets.len() as u64);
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
                            assert_eq!(schema.tickets(game, form, inputs)?, plan.tickets);
                            if form.is_dantuo() {
                                verify_missed_bankers(game, &plan)?;
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn dlt_uses_the_same_presets_regardless_of_unit_price() -> anyhow::Result<()> {
        for (form, _) in forms::options(Game::Dlt, "standard") {
            let counts = |play| -> anyhow::Result<Vec<_>> {
                Ok(list(Game::Dlt, play, form)?
                    .into_iter()
                    .map(|b| b.option.ticket_count)
                    .collect())
            };
            assert_eq!(counts("standard")?, counts("add")?);
        }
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
            [800, 2000, 4000]
        );
        for (role, version) in [
            (
                Role::Primary,
                "kl8-coverage-sample-ties-v1-multiple-pool-v2",
            ),
            (
                Role::Challenger,
                "kl8-pairs-sample-ties-v1-multiple-pool-v2",
            ),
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
    fn fc3d_positional_compound_widens_the_position_with_the_flattest_history() {
        for wide in 0..3 {
            // Two positions always repeat one digit. The third one cycles through all ten.
            let history = fc3d_history((0..20).map(|index| {
                let mut main = [7, 7, 7];
                main[wide] = index % 10;
                main
            }));
            let plans = fc3d_plans("direct", Form::Multiple, 2400, &history);
            for plan in &plans {
                let zones = &plan.structure.as_ref().unwrap().zones;
                for (position, zone) in zones.iter().enumerate() {
                    assert_eq!(zone.pool.len(), if position == wide { 3 } else { 2 });
                }
                assert_eq!(plan.cost, 2400);
                assert!(plan.version.ends_with("-multiple-adaptive-pool-v2"));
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
                    assert!(zone.pool.contains(&7));
                }
            }
        }
    }

    #[test]
    fn ssq_banker_tiers_keep_their_blue_count_and_compare_red_bankers() -> anyhow::Result<()> {
        for (cost, blues, bankers) in [
            (2400, 3, vec![3, 5]),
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
