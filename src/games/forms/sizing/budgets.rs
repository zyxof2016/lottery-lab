use super::{
    Selection, SizingOptions, ZoneSpec, adaptive, coverage, exact_shapes, has_multiple_position,
    layout, selection, sized_specs, ssq, zone_choices,
};
use crate::{
    domain::{Form, Game, Money, Plan, Role, StructureKind},
    games::{
        ARCHIVE_TICKETS, Request,
        forms::{self, SizingMode, kl8_pool},
        unit_cost,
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pool_size: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expected_best_main: Option<f64>,
}

pub struct Budget {
    pub(crate) form: Form,
    pub option: BudgetOption,
    selection: Option<Selection>,
    adaptive: Vec<Selection>,
}

impl Budget {
    pub(super) fn kl8_spec(&self, default: ZoneSpec) -> ZoneSpec {
        adaptive::best_line(&self.adaptive)
            .or(self.selection.as_ref())
            .map_or(default, |shape| shape.specs[0])
    }

    pub(super) fn ssq_specs<'a>(&'a self, default: &'a [ZoneSpec]) -> &'a [ZoneSpec] {
        ssq::best_four(&self.adaptive)
            .or(self.selection.as_ref())
            .map_or(default, |shape| &shape.specs)
    }

    pub fn resolve(&self, request: &Request<'_>) -> anyhow::Result<ResolvedBudget<'_>> {
        let decision = if self.adaptive.is_empty() {
            None
        } else if request.game == Game::Kl8 {
            adaptive::choose_best_line(&self.adaptive)
        } else if request.game == Game::Ssq {
            ssq::choose(&self.adaptive)
        } else {
            let request = Request {
                role: Role::Primary,
                sample: 0,
                ..*request
            };
            let primary = forms::reference_plan(&request)?;
            if request.game == Game::Fc3d {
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

// Keep one representative per reachable count after each zone. This bounds the
// search even for seven positions. Prefer balanced changes from the template.
fn reachable_shapes(
    game: Game,
    form: Form,
    options: &SizingOptions,
    template: &[ZoneSpec],
) -> BTreeMap<u128, Vec<ZoneSpec>> {
    let limit = options.max_tickets as u128;
    let mut partial = BTreeMap::from([(1_u128, (0_usize, Vec::<ZoneSpec>::new()))]);
    for (&original, zone) in template.iter().zip(&options.zones) {
        let choices = zone_choices(original, zone, options.kind, limit);
        let mut next = BTreeMap::new();
        for (count, (distance, prefix)) in partial {
            for &(spec, factor) in &choices {
                let total = count * factor;
                if total > limit {
                    continue;
                }
                let score = distance + spec.total.abs_diff(original.total).pow(2);
                if next.get(&total).is_some_and(|(best, _)| *best <= score) {
                    continue;
                }
                let mut specs = prefix.clone();
                specs.push(spec);
                if specs.len() == template.len()
                    && !has_multiple_position(
                        game,
                        form,
                        options.kind,
                        specs.iter().map(|s| s.total),
                    )
                {
                    continue;
                }
                next.insert(total, (score, specs));
            }
        }
        partial = next;
    }
    partial
        .into_iter()
        .map(|(n, (_, specs))| (n, specs))
        .collect()
}

// Only sample counts produced by a single complete structure. Scale the
// squared gap by the combined count so small tickets get finer steps.
fn extend_presets(
    presets: &mut BTreeMap<u128, Option<Selection>>,
    mut candidates: BTreeMap<u128, Vec<ZoneSpec>>,
    form: Form,
    options: &SizingOptions,
    extra: usize,
) {
    let largest = candidates.keys().chain(presets.keys()).copied().max();
    for _ in 0..extra {
        let Some(count) = candidates.keys().copied().max_by_key(|&count| {
            let gap = presets
                .keys()
                .map(|&n| 1_000 * n.abs_diff(count).pow(2) / (n + count))
                .min();
            (Some(count) == largest, gap)
        }) else {
            break;
        };
        let specs = candidates.remove(&count).unwrap();
        presets.insert(count, Some(selection(form, options, specs)));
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
                pool_size: None,
                expected_best_main: None,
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
                    .or_insert_with(|| Some(selection(form, &options, specs)));
            }
        }
        sizes[index].1 = zone.default_pool;
    }
    let mut candidates = reachable_shapes(game, form, &options, &template);
    candidates.retain(|count, _| *count > default_count && !presets.contains_key(count));
    // Pick the common DLT tiers first so adding the surcharge preserves the
    // same shapes. Only basic play can use the remaining, larger tickets.
    let basic_only = if game == Game::Dlt {
        let shared_limit = options.max_cost / unit_cost(game, "add");
        candidates.split_off(&u128::from(shared_limit + 1))
    } else {
        BTreeMap::new()
    };
    extend_presets(&mut presets, candidates, form, &options, 8);
    extend_presets(&mut presets, basic_only, form, &options, 2);
    if game == Game::Kl8 && form.is_dantuo() {
        // These additions are independent tickets. Never replace a selected
        // price, the default shape, or the multiple menu.
        let additions = coverage::banker_tiers(play, presets.keys().copied())?;
        for (spec, count) in additions {
            presets
                .entry(count)
                .or_insert_with(|| Some(selection(form, &options, vec![spec])));
        }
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
                // Keep blue coverage unchanged when comparing automatic red shapes.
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
    if game == Game::Kl8 {
        for budget in &mut budgets {
            let spec = budget.kl8_spec(template[0]);
            budget.option.pool_size = Some(spec.total);
            budget.option.expected_best_main = Some(kl8_pool::mean_best(spec));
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
        let bankers = forms::banker_hits(plan.structure.as_ref().unwrap(), &draw).unwrap();
        assert_eq!(bankers.hits, 0);
        assert_eq!(
            bankers.total,
            zones.iter().map(|zone| zone.fixed.len()).sum::<usize>()
        );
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
                            if game == Game::Kl8 {
                                assert_eq!(
                                    plan.trace.expected_best_main,
                                    budget.option.expected_best_main
                                );
                                let zone = &plan.structure.as_ref().unwrap().zones[0];
                                assert_eq!(
                                    budget.option.pool_size,
                                    Some(zone.pool.len() + zone.fixed.len())
                                );
                            } else {
                                assert!(budget.option.pool_size.is_none());
                            }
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
    fn dlt_preserves_every_shared_preset_when_switching_to_add() -> anyhow::Result<()> {
        for (form, _) in forms::options(Game::Dlt, "standard") {
            let shared = |play| -> anyhow::Result<Vec<_>> {
                Ok(list(Game::Dlt, play, form)?
                    .into_iter()
                    .filter(|b| b.option.ticket_count * 300 <= 100_000)
                    .map(|b| (b.option.ticket_count, b.selection.map(|s| s.key)))
                    .collect())
            };
            assert_eq!(shared("standard")?, shared("add")?, "{form:?}");
        }
        Ok(())
    }

    #[test]
    fn presets_reach_the_largest_whole_ticket_within_the_cap() -> anyhow::Result<()> {
        use Form::*;
        use Game::*;
        for (game, play, form, largest) in [
            (Ssq, "standard", MultipleFront, 462),
            (Ssq, "standard", MultipleBack, 16),
            (Ssq, "standard", MultipleBoth, 448),
            (Ssq, "standard", Dantuo, 495),
            (Ssq, "standard", DantuoBoth, 495),
            (Dlt, "standard", MultipleFront, 462),
            (Dlt, "add", MultipleFront, 252),
            (Dlt, "standard", MultipleBoth, 441),
            (Dlt, "add", MultipleBoth, 330),
            (Dlt, "standard", DantuoFront, 496),
            (Dlt, "standard", DantuoBoth, 495),
            (Dlt, "add", DantuoBoth, 330),
            (Kl8, "pick10", Multiple, 286),
            (Kl8, "pick10", Dantuo, 495),
            (Qlc, "standard", Dantuo, 495),
            (Fc3d, "direct", Multiple, 500),
            (Pl3, "direct", Multiple, 500),
            (Pl5, "standard", Multiple, 500),
            (Qxc, "standard", MultipleBoth, 500),
        ] {
            let budgets = list(game, play, form)?;
            assert_eq!(
                budgets.last().unwrap().option.ticket_count,
                largest,
                "{game} {play} {form:?}"
            );
        }
        Ok(())
    }

    #[test]
    fn ssq_adds_mid_and_high_tiers_without_changing_existing_presets() -> anyhow::Result<()> {
        for (form, original) in [
            (Form::MultipleBoth, [14, 21, 28, 56, 168]),
            (Form::DantuoBoth, [8, 12, 16, 20, 40]),
        ] {
            let budgets = list(Game::Ssq, "standard", form)?;
            let counts: Vec<_> = budgets.iter().map(|b| b.option.ticket_count).collect();
            assert_eq!(counts.len(), original.len() + 8);
            assert!(original.iter().all(|n| counts.contains(n)));
            assert!(budgets[0].option.is_default);
            assert!(counts.iter().any(|n| (60..100).contains(n)));
            assert!(counts.iter().any(|n| (200..300).contains(n)));
            assert!(counts.iter().any(|n| (300..400).contains(n)));
        }
        Ok(())
    }

    #[test]
    fn kl8_presets_include_best_expected_line_and_keep_the_default() -> anyhow::Result<()> {
        for (play, default, optimum) in [
            ("pick4", 600, 91000),
            ("pick5", 800, 91000),
            ("pick6", 800, 91000),
            ("pick10", 1600, 92400),
        ] {
            let tiers = list(Game::Kl8, play, Form::Dantuo)?;
            assert_eq!(
                tiers
                    .iter()
                    .find(|b| b.option.is_default)
                    .unwrap()
                    .option
                    .cost,
                default
            );
            let best = tiers
                .iter()
                .max_by(|a, b| {
                    a.option
                        .expected_best_main
                        .partial_cmp(&b.option.expected_best_main)
                        .unwrap()
                })
                .unwrap();
            assert_eq!(best.option.cost, optimum);
        }
        Ok(())
    }

    #[test]
    fn kl8_pick_three_uses_regular_compound_costs_and_dedicated_pools() -> anyhow::Result<()> {
        let budgets = list(Game::Kl8, "pick3", Form::Multiple)?;
        let costs: Vec<_> = budgets.iter().map(|budget| budget.option.cost).collect();
        assert_eq!(&costs[..3], &[800, 2000, 4000]);
        assert_eq!(costs.len(), 11);
        assert_eq!(costs.last(), Some(&91_000));
        for (role, version) in [
            (Role::Primary, "kl8-lottery-weighted-v1-multiple-pool-v2"),
            (
                Role::Challenger,
                "kl8-interleaved-v1-multiple-seeded-pool-v2",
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
            let evidence = &plan.trace.pool_evidence[0];
            assert_eq!(evidence.reference.len(), 80);
            assert_eq!(evidence.picks.len(), 4);
            if role == Role::Challenger {
                let expected = Request {
                    role: Role::Primary,
                    ..request
                }
                .rng("exposure")
                .sample(&(1..=80).collect::<Vec<_>>(), 3);
                // 15 reserved candidates make five groups of three. The
                // first reference ticket is now spread over three rounds.
                let mut first = [0, 5, 10].map(|index| evidence.reference[index]).to_vec();
                first.sort_unstable();
                assert_eq!(first, expected);
                assert_eq!(
                    evidence.reference[..4]
                        .iter()
                        .filter(|n| expected.contains(n))
                        .count(),
                    1
                );
            }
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
    fn ssq_four_red_coverage_sets_the_same_shape_for_all_histories_and_roles() -> anyhow::Result<()>
    {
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
        for concentrated in [false, true] {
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
                assert!(plan.version.contains("four-red-v1"));
                assert_eq!(zones[0].fixed.len(), 5);
                assert_eq!(zones[0].pool.len(), 4);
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
