use super::{
    Form, MAX_RECOMMENDED_COST, Plan, Request, Role, Trace, ZoneSpec, kl8_lottery, manual,
    sizing::adaptive,
};

pub(super) const SHAPE_RULE: &str =
    "同注数下，优先选择单注最高命中数的理论均值最大的规格。并列时优先少胆。";

// In a complete expansion the best line contains every hit banker and
// min(hit pool numbers, open slots). Sum over all C(80,20) equally likely
// draws. Each banker occurs in C(79,19) draws. No independence assumption
// between expanded lines, and no rounding until presentation.
pub(super) fn best_line_weight(spec: ZoneSpec) -> u128 {
    let pool = spec.total - spec.fixed;
    let outside = 80 - pool;
    let open_hits = (20_usize.saturating_sub(outside)..=20.min(pool))
        .map(|hits| {
            manual::combinations(pool, hits)
                * manual::combinations(outside, 20 - hits)
                * hits.min(spec.take) as u128
        })
        .sum::<u128>();
    spec.fixed as u128 * manual::combinations(79, 19) + open_hits
}

pub(super) fn mean_best(spec: ZoneSpec) -> f64 {
    best_line_weight(spec) as f64 / manual::combinations(80, 20) as f64
}

// The original strategy uses the primary single-ticket generator and its
// role-specific seeds. Keep those inputs stable when it runs as challenger.
fn reference_request<'a>(request: &Request<'a>) -> Request<'a> {
    Request {
        role: Role::Primary,
        ..*request
    }
}

pub(super) fn plan(request: &Request<'_>, form: Form) -> anyhow::Result<Plan> {
    if request.role == Role::Challenger {
        let mut plan = super::reference_plan(&reference_request(request))?;
        plan.role = request.role;
        if form == Form::Multiple {
            plan.name = "复式分组轮选".into();
            plan.version = "kl8-interleaved-v1".into();
        } else {
            plan.name = "胆拖分区轮选去重".into();
            plan.version = "kl8-bands-distinct-v3".into();
        }
        return Ok(plan);
    }
    request.validate()?;
    let (name, version) = match (request.role, form) {
        (Role::Primary, Form::Multiple) if request.history.len() < kl8_lottery::MIN_ROTATION => {
            ("复式综合加权（样本不足）", "lottery-weighted-v1")
        }
        (Role::Primary, Form::Multiple) => ("复式多模型轮选", "lottery-rotation-v1"),
        (Role::Primary, _) => ("递进选号胆拖", "progressive-bankers-v1"),
        (_, Form::Multiple) => ("同票型随机对照", "uniform-v1"),
        _ => ("同票型随机对照", "uniform-best-line-v1"),
    };
    let trace = Trace {
        sample_size: (request.role == Role::Primary)
            .then_some(request.history.len().min(kl8_lottery::HISTORY)),
        ..Trace::default()
    };
    Ok(request.plan(name, version, vec![], vec![], vec![], trace))
}

pub(super) fn selection_order(role: Role, form: Form, ticket_reason: &str) -> Vec<String> {
    let mut steps = Vec::new();
    if role == Role::Baseline {
        steps.push("在 01 至 80 中按期次种子均匀抽取不同号码。".into());
    } else if form == Form::Multiple {
        steps.push("沿用原单式主策略，按本玩法新增覆盖数优先选 12 注参考票，按首次出现顺序取号。同注新号码和未入选号码分别按期次种子排序。".into());
        steps.push("按本玩法最大复式规格保留候选，每组与一注选号数相同，末组可不足。先取各组第一个号码，再取各组第二个，依次轮选，减少整注复用第一组号码。".into());
    } else {
        steps.push("为同玩法实验策略的全部复式规格留出号码。".into());
        steps.push("按 01 至 10、11 至 20 等八区分组，按期次打乱区序和区内顺序。每轮从仍有候选的区各取一个，先取胆码再取拖码。".into());
        steps.push("按本玩法最大可用号码池和第一胆统一检查与 12 注参考单式的重合。优先从后向前用同区号码替换，再按相同顺序取各档胆码和拖码。".into());
    }
    steps.push(ticket_reason.into());
    steps
}

type Candidate = (u8, String);

// A reference line occurs in the expansion iff it contains every banker
// and all its other numbers are drags. No need to expand up to 500 lines
// to detect this. Restrict replacements to the unreserved band order.
fn avoid_reference_lines(order: &mut [Candidate], spec: &ZoneSpec, plan: &Plan) {
    let eligible: Vec<_> = plan
        .tickets
        .iter()
        .filter(|ticket| {
            order[..spec.fixed]
                .iter()
                .all(|(n, _)| ticket.main.contains(n))
        })
        .collect();
    for line in &eligible {
        if !line
            .main
            .iter()
            .all(|n| order[..spec.total].iter().any(|(m, _)| m == n))
        {
            continue;
        }
        for drag in (spec.fixed..spec.total).rev() {
            let old = order[drag].0;
            if !line.main.contains(&old) {
                continue;
            }
            // Exclude all eligible lines so a swap cannot complete another one.
            if let Some(next) = (spec.total..order.len()).find(|&k| {
                let n = order[k].0;
                (n - 1) / 10 == (old - 1) / 10
                    && eligible.iter().all(|ticket| !ticket.main.contains(&n))
            }) {
                order.swap(drag, next);
                order[drag]
                    .1
                    .push_str(&format!("，替换 {old:02} 以避开重复单式"));
                break;
            }
        }
    }
}

fn reference_candidates(request: &Request<'_>, plan: &Plan, spec: &ZoneSpec) -> Vec<Candidate> {
    let mut candidates = adaptive::pool_order(request, plan, spec, false);
    let mut fill = request.rng(Form::Multiple.code());
    let mut rest: Vec<_> = (1..=80).map(|n| (fill.next(), n)).collect();
    rest.sort_unstable();
    let mut seen = [false; 81];
    for &(number, _) in &candidates {
        seen[number as usize] = true;
    }
    candidates.extend(
        rest.into_iter()
            .filter(|&(_, n)| !seen[n as usize])
            .map(|(_, n)| (n, "按期次种子补位".into())),
    );
    candidates
}

fn band_order(request: &Request<'_>, reserved: &[Candidate]) -> Vec<Candidate> {
    let mut rng = request.rng("kl8-pool");
    let mut bands: Vec<Vec<u8>> = (0..8)
        .map(|i| (i * 10 + 1..=i * 10 + 10).collect())
        .collect();
    bands.sort_by_cached_key(|_| rng.next());
    for band in &mut bands {
        band.sort_by_cached_key(|_| rng.next());
        band.retain(|n| !reserved.iter().any(|(picked, _)| picked == n));
    }
    let mut drag = Vec::new();
    for _ in 0..10 {
        for band in bands.iter_mut().rev() {
            if let Some(number) = band.pop() {
                let start = (number - 1) / 10 * 10;
                drag.push((
                    number,
                    format!("{:02} 至 {:02} 区轮选", start + 1, start + 10),
                ));
            }
        }
    }
    drag.reverse();
    drag
}

pub(super) fn challenger_order(
    request: &Request<'_>,
    plan: &Plan,
    form: Form,
    spec: &ZoneSpec,
) -> Vec<Candidate> {
    let width = spec.fixed + spec.take;
    let max_lines = MAX_RECOMMENDED_COST / crate::games::unit_cost(request.game, request.play);
    let capacity = (width..=80)
        .take_while(|&size| manual::combinations(size, width) <= u128::from(max_lines))
        .last()
        .unwrap_or(width);

    let reference = reference_request(request);
    let mut order = reference_candidates(&reference, plan, spec);
    if form == Form::Multiple {
        // Deal by column within the reserved prefix. Neither the reserved
        // set nor its complement changes with the requested ticket size.
        let mut columns = vec![Vec::new(); width];
        for (index, candidate) in order.drain(..capacity).enumerate() {
            columns[index % width].push(candidate);
        }
        order = columns.into_iter().flatten().chain(order).collect();
    }
    if width >= 3 {
        order.truncate(capacity);
        order.extend(band_order(&reference, &order));
        if form.is_dantuo() {
            order.reverse();
            // Every legal line contains the first banker. Check once against
            // the largest possible pool, before slicing for a specific tier.
            let max_fixed = width - crate::games::kl8::minimum_positive_hits(width);
            let total = (width + 1..=80 - capacity)
                .take_while(|&size| {
                    manual::combinations(size - max_fixed, width - max_fixed)
                        <= u128::from(max_lines)
                })
                .last()
                .unwrap();
            let common = ZoneSpec {
                fixed: 1,
                take: width - 1,
                total,
                ..*spec
            };
            avoid_reference_lines(&mut order[..80 - capacity], &common, plan);
        }
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::Game,
        games::forms::{SizingMode, generate_sized, sizing},
    };
    use sizing::budgets;
    use std::collections::BTreeSet;

    #[test]
    fn best_line_weight_matches_joint_banker_and_drag_hit_counts() {
        let draws = manual::combinations(80, 20);
        for (fixed, pool, take) in [(0, 80, 1), (0, 11, 10), (1, 10, 3), (2, 16, 2), (5, 12, 4)] {
            let spec = super::super::set(
                "号码",
                super::super::Field::Main,
                80,
                fixed + take,
                fixed + pool,
                fixed,
            );
            let rest = 80 - spec.total;
            let (mut total, mut weight) = (0u128, 0u128);
            for b in 0..=fixed {
                for d in 0..=pool.min(20 - b) {
                    if 20 - b - d > rest {
                        continue;
                    }
                    let count = manual::combinations(fixed, b)
                        * manual::combinations(pool, d)
                        * manual::combinations(rest, 20 - b - d);
                    total += count;
                    weight += count * (b + d.min(take)) as u128;
                }
            }
            assert_eq!(total, draws);
            assert_eq!(weight, best_line_weight(spec));
        }
    }

    fn request(play: &str, role: Role) -> Request<'_> {
        Request {
            game: Game::Kl8,
            issue: "2026342",
            play,
            role,
            count: 8,
            sample: 0,
            history: &[],
        }
    }

    #[test]
    fn banker_dedup_keeps_bands_and_skips_swaps_that_create_a_second_duplicate()
    -> anyhow::Result<()> {
        let mut plan = super::super::reference_plan(&request("pick3", Role::Primary))?;
        let line = |n| crate::domain::Ticket::new(vec![1, 11, n], vec![]);
        plan.tickets = vec![line(21), line(22)];
        let spec = super::super::set("号码", super::super::Field::Main, 80, 3, 4, 1);
        let mut candidates = [1, 11, 21, 31, 22, 41, 23].map(|number| (number, String::new()));
        // Only 22 is available in the same band, and would duplicate line 2.
        avoid_reference_lines(&mut candidates[..6], &spec, &plan);
        assert_eq!(candidates[2].0, 21);
        avoid_reference_lines(&mut candidates, &spec, &plan);
        assert!(candidates[2].1.contains("替换 21"));
        assert_eq!(candidates.map(|(n, _)| n), [1, 11, 23, 31, 22, 41, 21]);
        Ok(())
    }

    #[test]
    fn deduplicated_bankers_match_the_same_custom_ticket() -> anyhow::Result<()> {
        let req = Request {
            issue: "2026210",
            ..request("pick3", Role::Challenger)
        };
        let budget = budgets::list(req.game, req.play, Form::Dantuo)?
            .into_iter()
            .find(|b| b.option.cost == 34_200)
            .unwrap();
        let preset = budget.resolve(&req)?.generate(&req)?;
        let selection = sizing::prepare(req.game, req.play, Form::Dantuo, "1:19")?;
        let custom = generate_sized(&req, &selection, SizingMode::Custom)?;
        assert_eq!(preset.tickets, custom.tickets);
        assert!(
            preset.trace.pool_evidence[0]
                .picks
                .iter()
                .any(|p| p.source.contains("替换"))
        );
        let singles = super::super::reference_plan(&reference_request(&req))?;
        assert!(preset.tickets.iter().all(|t| !singles.tickets.contains(t)));
        Ok(())
    }

    #[test]
    fn progressive_bankers_keep_smaller_sets_and_extra_drags_keep_every_ticket()
    -> anyhow::Result<()> {
        let mut history = kl8_lottery::fixture();
        history.extend(kl8_lottery::fixture().into_iter().take(180));
        let req = Request {
            history: &history,
            issue: "2027001",
            ..request("pick10", Role::Primary)
        };
        let generate = |req: &Request, k: usize, total: usize| {
            let shape = sizing::prepare(
                req.game,
                req.play,
                Form::Dantuo,
                &format!("{k}:{}", total - k),
            )?;
            generate_sized(req, &shape, SizingMode::Custom)
        };
        let mut previous: Option<Plan> = None;
        for k in 1..=5 {
            let small = generate(&req, k, 11)?;
            let large = generate(&req, k, 12)?;
            let a = &small.structure.as_ref().unwrap().zones[0];
            let b = &large.structure.as_ref().unwrap().zones[0];
            assert_eq!(a.fixed, b.fixed);
            assert!(a.pool.iter().all(|n| b.pool.contains(n)));
            assert!(
                small
                    .tickets
                    .iter()
                    .all(|ticket| large.tickets.contains(ticket))
            );
            assert_eq!(small.trace.banker_trial, large.trace.banker_trial);
            let trial = &small.trace.banker_trial.as_ref().unwrap().zones[0];
            assert_eq!(trial.fixed.len(), k);
            assert_eq!(trial.locked.len(), k - 1);
            let width = [3, 4, 6, 8, 9][k - 1];
            let play = format!("pick{width}");
            let narrow = generate(&Request { play: &play, ..req }, k, width + 1)?;
            assert_eq!(a.fixed, narrow.structure.as_ref().unwrap().zones[0].fixed);
            assert_eq!(small.trace.banker_trial, narrow.trace.banker_trial);
            if let Some(low) = previous {
                let first = &low.structure.as_ref().unwrap().zones[0];
                assert!(first.fixed.iter().all(|n| a.fixed.contains(n)));
                assert!(a.pool.iter().all(|n| first.pool.contains(n)));
                // At equal total size, adding a required number narrows the expansion.
                assert!(
                    small
                        .tickets
                        .iter()
                        .all(|ticket| low.tickets.contains(ticket))
                );
                let prior = &low.trace.banker_trial.as_ref().unwrap().zones[0];
                assert_eq!(trial.locked, prior.fixed);
                assert!(prior.fixed.iter().all(|n| trial.fixed.contains(n)));
                for (m, model) in trial.models.iter().enumerate() {
                    for (w, round) in model.rounds.iter().enumerate() {
                        assert!(
                            prior.models[m].rounds[w]
                                .fixed
                                .iter()
                                .all(|n| round.fixed.contains(n))
                        );
                    }
                }
            }
            previous = Some(small);
        }
        Ok(())
    }

    #[test]
    fn all_presets_follow_rankings_and_keep_challenger_banker_pools_separate() -> anyhow::Result<()>
    {
        let history = kl8_lottery::fixture();
        for width in 1..=10 {
            let play = format!("pick{width}");
            let mut pools = Vec::new();
            for role in [Role::Primary, Role::Challenger] {
                let request = Request {
                    history: &history,
                    ..request(&play, role)
                };
                let mut multiples = Vec::new();
                let mut banker_union = BTreeSet::new();
                let mut banker_order = None;
                for form in [Form::Multiple, Form::Dantuo] {
                    if width < 3 && form.is_dantuo() {
                        continue;
                    }
                    for budget in budgets::list(Game::Kl8, &play, form)? {
                        let plan = budget.resolve(&request)?.generate(&request)?;
                        assert_eq!(plan.role, role);
                        let prefix = if form.is_dantuo() {
                            "kl8-progressive-bankers-v1-"
                        } else {
                            "kl8-lottery-rotation-v1-"
                        };
                        assert_eq!(plan.version.starts_with(prefix), role == Role::Primary);
                        assert_eq!(
                            plan.version.ends_with("-seeded-pool-v2"),
                            role == Role::Challenger
                        );
                        let order = &plan.trace.pool_evidence[0].reference;
                        if form.is_dantuo() {
                            assert_eq!(banker_order.get_or_insert_with(|| order.clone()), order);
                        }
                        assert_eq!(
                            order.iter().copied().collect::<BTreeSet<_>>(),
                            (1..=80).collect()
                        );
                        let zone = &plan.structure.as_ref().unwrap().zones[0];
                        let size = zone.fixed.len() + zone.pool.len();
                        assert_eq!(
                            zone.fixed.iter().copied().collect::<BTreeSet<_>>(),
                            order[..zone.fixed.len()].iter().copied().collect()
                        );
                        let pool: BTreeSet<_> = zone.pool.iter().copied().collect();
                        assert_eq!(
                            pool,
                            order[zone.fixed.len()..size].iter().copied().collect()
                        );
                        if form.is_dantuo() && role == Role::Primary {
                            let latest = &history.last().unwrap().main;
                            let repeats = zone.fixed.iter().filter(|n| latest.contains(n)).count();
                            assert!(repeats <= (zone.fixed.len() / 2).max(1));
                        } else if form.is_dantuo() {
                            assert_eq!(
                                order[..8]
                                    .iter()
                                    .map(|n| (n - 1) / 10)
                                    .collect::<BTreeSet<_>>()
                                    .len(),
                                8
                            );
                            banker_union.extend(order[..size].iter().copied());
                        } else if !form.is_dantuo() {
                            multiples.push(pool);
                        }
                    }
                }
                assert!(multiples.iter().all(|pool| pool.is_disjoint(&banker_union)));
                pools.push(multiples);
            }
            for (main, experimental) in pools[0].iter().zip(&pools[1]) {
                assert_eq!(main.len(), experimental.len());
            }
        }
        Ok(())
    }

    #[test]
    fn larger_compound_presets_extend_the_same_order_as_custom_tickets() -> anyhow::Result<()> {
        let history = kl8_lottery::fixture();
        for width in 1..=10 {
            let play = format!("pick{width}");
            let budgets = budgets::list(Game::Kl8, &play, Form::Multiple)?;
            for role in [Role::Primary, Role::Challenger] {
                let request = Request {
                    history: &history,
                    ..request(&play, role)
                };
                let mut prior = BTreeSet::new();
                for budget in &budgets {
                    let preset = budget.resolve(&request)?.generate(&request)?;
                    let size = budget.option.pool_size.unwrap();
                    let pool = preset.structure.as_ref().unwrap().zones[0]
                        .pool
                        .iter()
                        .copied()
                        .collect::<BTreeSet<_>>();
                    assert!(prior.is_subset(&pool));
                    prior = pool;
                    let selection =
                        sizing::prepare(Game::Kl8, &play, Form::Multiple, &format!("0:{size}"))?;
                    let custom = generate_sized(&request, &selection, SizingMode::Custom)?;
                    assert_eq!(custom.tickets, preset.tickets);
                }
            }
        }
        Ok(())
    }

    #[test]
    fn best_line_can_favor_fewer_numbers_and_respects_custom_bankers() -> anyhow::Result<()> {
        let request = Request {
            game: Game::Kl8,
            issue: "2026342",
            play: "pick4",
            role: Role::Primary,
            count: 8,
            sample: 0,
            history: &[],
        };
        let budget = budgets::list(Game::Kl8, request.play, Form::Dantuo)?
            .into_iter()
            .find(|b| b.option.cost == 24_000)
            .unwrap();
        let custom = sizing::prepare(Game::Kl8, request.play, Form::Dantuo, "2:16")?;
        for role in Role::ALL {
            let r = Request { role, ..request };
            let automatic = budget.resolve(&r)?.generate(&r)?;
            let manual = generate_sized(&r, &custom, SizingMode::Custom)?;
            assert_eq!(automatic.cost, manual.cost);
            assert_eq!(automatic.tickets.len(), 120);
            let counts = |plan: &Plan| {
                let zone = &plan.structure.as_ref().unwrap().zones[0];
                (zone.fixed.len(), zone.pool.len(), zone.take)
            };
            assert_eq!(counts(&automatic), (1, 10, 3));
            assert_eq!(counts(&manual), (2, 16, 2));
        }
        Ok(())
    }
}
