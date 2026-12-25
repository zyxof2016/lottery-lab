use super::{
    Form, MAX_RECOMMENDED_COST, Plan, Request, Role, Trace, ZoneSpec, manual,
    sizing::{adaptive, budgets},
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

pub(super) fn plan(request: &Request<'_>, form: Form) -> anyhow::Result<Plan> {
    if request.role == Role::Primary {
        let mut plan = super::reference_plan(request)?;
        if form == Form::Multiple {
            plan.name = "复式分组轮选".into();
            plan.version = "kl8-interleaved-v1".into();
        } else {
            plan.name = "胆拖分区轮选去重".into();
            plan.version = "kl8-bands-distinct-v2".into();
        }
        return Ok(plan);
    }
    if request.role == Role::Challenger && form == Form::Multiple {
        // A standalone experimental preview must reproduce the same primary
        // candidates as the paired replay, including non-default custom sizes.
        let mut plan = super::reference_plan(&Request {
            role: Role::Primary,
            ..*request
        })?;
        plan.role = Role::Challenger;
        plan.name = "复式反选实验".into();
        plan.version = "kl8-reverse-v1".into();
        return Ok(plan);
    }
    request.validate()?;
    let (name, version) = if request.role == Role::Challenger {
        ("分区轮选", "bands-v1")
    } else if form.is_dantuo() {
        ("同票型随机对照", "uniform-best-line-v1")
    } else {
        ("同票型随机对照", "uniform-v1")
    };
    Ok(request.plan(name, version, vec![], vec![], vec![], Trace::default()))
}

pub(super) fn selection_order(role: Role, form: Form, ticket_reason: &str) -> Vec<String> {
    let mut steps = Vec::new();
    if role == Role::Baseline {
        steps.push("在 01 至 80 中按期次种子均匀抽取不同号码。".into());
    } else if form == Form::Multiple {
        steps.push("主策略按新增覆盖数优先选 12 注参考票，按首次出现顺序取号。同注新号码和未入选号码分别按期次种子排序。".into());
        if role == Role::Primary {
            steps.push("按本玩法最大复式规格保留候选，每组与一注选号数相同，末组可不足。先取各组第一个号码，再取各组第二个，依次轮选，减少整注复用第一组号码。".into());
        }
        if role == Role::Challenger {
            steps.push("选二至选十排除同玩法主策略的全部复式候选，再按分区轮选顺序取号。选一从主策略候选末尾的 40 个号码轮选，超过 40 个时从后向前补齐。".into());
            steps.push("反选从上一个较小预设结束的位置接着取，候选用完后从头继续。自定义与同规格预设取号一致。".into());
        }
    } else {
        if role == Role::Primary {
            steps.push("为同玩法的全部复式规格留出号码。".into());
        }
        steps.push("按 01 至 10、11 至 20 等八区分组，按期次打乱区序和区内顺序。每轮从仍有候选的区各取一个，先取胆码再取拖码。".into());
        if role == Role::Primary {
            steps.push("若展开后有一注与主策略的 12 注单式参考票重复，从后向前找该注拖码，优先用同区未选号码替换。保持胆码和注数，找不到合适的同区号码则保留原票。".into());
        }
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

fn primary_candidates(request: &Request<'_>, plan: &Plan, spec: &ZoneSpec) -> Vec<Candidate> {
    let primary = Request {
        role: Role::Primary,
        ..*request
    };
    let mut candidates = adaptive::pool_order(&primary, plan, spec, false);
    let mut fill = primary.rng(Form::Multiple.code());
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

pub(super) fn order(
    request: &Request<'_>,
    plan: &Plan,
    form: Form,
    spec: &ZoneSpec,
) -> anyhow::Result<Vec<Candidate>> {
    let width = spec.fixed + spec.take;
    let max_lines = MAX_RECOMMENDED_COST / crate::games::unit_cost(request.game, request.play);
    let capacity = (width..=80)
        .take_while(|&size| manual::combinations(size, width) <= u128::from(max_lines))
        .last()
        .unwrap_or(width);

    if form == Form::Multiple && request.role == Role::Challenger {
        return reverse_order(request, plan, spec, capacity);
    }

    let mut order = if request.role == Role::Primary {
        primary_candidates(request, plan, spec)
    } else {
        Vec::new()
    };
    if form == Form::Multiple && request.role == Role::Primary {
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
        order.extend(band_order(request, &order));
        if form.is_dantuo() {
            order.reverse();
            if request.role == Role::Primary {
                avoid_reference_lines(&mut order[..80 - capacity], spec, plan);
            }
        }
    }
    Ok(order)
}

fn reverse_order(
    request: &Request<'_>,
    plan: &Plan,
    spec: &ZoneSpec,
    capacity: usize,
) -> anyhow::Result<Vec<Candidate>> {
    let main = primary_candidates(request, plan, spec);
    let mut order = if spec.take == 1 {
        // The last 40 are always available through size 40. Beyond that
        // include every unselected number and only the unavoidable repeats.
        main.into_iter()
            .rev()
            .map(|(n, _)| (n, "从主策略候选末尾反选".into()))
            .collect()
    } else {
        // Capacity is at most 32 for picks 2..10. Stable partition of the
        // first 2 * capacity leaves the tail used by banker plans untouched.
        let mut alternate = band_order(request, &[]);
        alternate[..2 * capacity]
            .sort_by_key(|(n, _)| main[..capacity].iter().any(|(v, _)| n == v));
        alternate
    };
    // Advance by the actual smaller pool sizes, including across gaps in
    // the menu. The same configuration always uses the same starting point.
    let window = capacity.min(40);
    let offset = budgets::list(request.game, request.play, Form::Multiple)?
        .into_iter()
        .filter_map(|tier| tier.option.pool_size)
        .take_while(|&size| size < spec.total)
        .sum::<usize>()
        % window;
    order[..window].rotate_left(offset);
    Ok(order)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::Game,
        games::forms::{SizingMode, generate_sized, sizing},
    };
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
            ..request("pick3", Role::Primary)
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
        let singles = super::super::reference_plan(&req)?;
        assert!(preset.tickets.iter().all(|t| !singles.tickets.contains(t)));
        Ok(())
    }

    #[test]
    fn all_presets_keep_bankers_separate_and_reverse_the_main_pool() -> anyhow::Result<()> {
        for width in 1..=10 {
            let play = format!("pick{width}");
            let mut pools = Vec::new();
            for role in [Role::Primary, Role::Challenger] {
                let request = request(&play, role);
                let mut multiples = Vec::new();
                let mut banker_union = BTreeSet::new();
                for form in [Form::Multiple, Form::Dantuo] {
                    if width < 3 && form.is_dantuo() {
                        continue;
                    }
                    for budget in budgets::list(Game::Kl8, &play, form)? {
                        let plan = budget.resolve(&request)?.generate(&request)?;
                        let order = &plan.trace.pool_evidence[0].reference;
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
                        if form.is_dantuo() {
                            assert_eq!(
                                order[..8]
                                    .iter()
                                    .map(|n| (n - 1) / 10)
                                    .collect::<BTreeSet<_>>()
                                    .len(),
                                8
                            );
                            banker_union.extend(order[..size].iter().copied());
                        } else {
                            multiples.push(pool);
                        }
                    }
                }
                assert!(multiples.iter().all(|pool| pool.is_disjoint(&banker_union)));
                pools.push(multiples);
            }
            for (main, reverse) in pools[0].iter().zip(&pools[1]) {
                assert_eq!(main.len(), reverse.len());
                assert_eq!(
                    main.intersection(reverse).count(),
                    (2 * main.len()).saturating_sub(80)
                );
            }
        }
        Ok(())
    }

    #[test]
    fn reverse_presets_rotate_while_primary_and_custom_stay_consistent() -> anyhow::Result<()> {
        for width in 1..=10 {
            let play = format!("pick{width}");
            let budgets = budgets::list(Game::Kl8, &play, Form::Multiple)?;
            let capacity = budgets.last().unwrap().option.pool_size.unwrap();
            for role in [Role::Primary, Role::Challenger] {
                let request = request(&play, role);
                let mut prior = BTreeSet::new();
                for budget in &budgets {
                    let preset = budget.resolve(&request)?.generate(&request)?;
                    let size = budget.option.pool_size.unwrap();
                    let pool = preset.structure.as_ref().unwrap().zones[0]
                        .pool
                        .iter()
                        .copied()
                        .collect::<BTreeSet<_>>();
                    if role == Role::Primary {
                        assert!(prior.is_subset(&pool));
                    } else if size <= 40 {
                        assert_eq!(
                            pool.intersection(&prior).count(),
                            (size + prior.len()).saturating_sub(capacity.min(40))
                        );
                    }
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
