use super::{
    Form, MAX_RECOMMENDED_COST, Plan, Request, Role, Trace, ZoneSpec, manual, sizing::adaptive,
};

pub(super) const SHAPE_RULE: &str =
    "同注数下，优先选择单注最高命中数的理论均值最大的规格。并列时优先少胆。";
pub(super) const DIRECTION: &str =
    "同一期、同一玩法和策略共用 80 个号码的顺序。复式从头取，胆拖从尾部倒取，先取胆码再取拖码。";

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
        if form.is_dantuo() {
            plan.name = "分区轮选避重".into();
            plan.version.push_str("-best-line-v1");
        }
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

pub(super) fn rule(role: Role) -> &'static str {
    match role {
        Role::Primary => {
            "按覆盖的不同号码数优先选出 12 注参考票。按首次出现顺序取号，同注新号码和未入选号码分别按期次种子排序。"
        }
        Role::Challenger => {
            "将 01 至 80 按号码每十个分一区。打乱区序和区内顺序，每轮从每区各取一个。"
        }
        Role::Baseline => "在 01 至 80 中按期次种子均匀抽取不同号码。",
    }
}

// Only the prefix reachable by a legal multiple needs to be reserved.
// The selected price never enters the ordering. Keep all previous multiple
// prefixes and fill the opposite end from one unused number per band per round.
pub(super) fn order(
    request: &Request<'_>,
    plan: &Plan,
    form: Form,
    spec: &ZoneSpec,
) -> Vec<(u8, String)> {
    let mut order = Vec::new();
    let width = spec.fixed + spec.take;
    if request.role == Role::Primary {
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
        if width < 3 {
            return candidates;
        }
        let max_lines = MAX_RECOMMENDED_COST / crate::games::unit_cost(request.game, request.play);
        let reserved = (width..=80)
            .take_while(|&size| manual::combinations(size, width) <= u128::from(max_lines))
            .last()
            .unwrap_or(width);
        order.extend(candidates.into_iter().take(reserved));
    }

    let mut rng = request.rng("kl8-pool");
    let mut bands: Vec<Vec<u8>> = (0..8)
        .map(|i| (i * 10 + 1..=i * 10 + 10).collect())
        .collect();
    bands.sort_by_cached_key(|_| rng.next());
    for band in &mut bands {
        band.sort_by_cached_key(|_| rng.next());
        band.retain(|n| !order.iter().any(|(picked, _)| picked == n));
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
    order.extend(drag.into_iter().rev());
    if form.is_dantuo() {
        order.reverse();
    }
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::Game,
        games::forms::{
            SizingMode, generate_sized,
            sizing::{self, budgets},
        },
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

    #[test]
    fn all_paired_presets_use_disjoint_prefixes_including_seeded_fill() -> anyhow::Result<()> {
        for width in 3..=10 {
            let play = format!("pick{width}");
            for role in [Role::Primary, Role::Challenger] {
                let request = Request {
                    game: Game::Kl8,
                    issue: "2026342",
                    play: &play,
                    role,
                    count: 8,
                    sample: 0,
                    history: &[],
                };
                let mut sides = Vec::new();
                for form in [Form::Multiple, Form::Dantuo] {
                    let mut order = Vec::new();
                    let mut union = BTreeSet::new();
                    for budget in budgets::list(Game::Kl8, &play, form)? {
                        let plan = budget.resolve(&request)?.generate(&request)?;
                        let evidence = &plan.trace.pool_evidence[0];
                        if order.is_empty() {
                            order = evidence.reference.clone();
                            assert_eq!(
                                order.iter().copied().collect::<BTreeSet<_>>(),
                                (1..=80).collect()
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
                            }
                            if role == Role::Challenger {
                                for round in order.chunks(8) {
                                    assert_eq!(
                                        round
                                            .iter()
                                            .map(|n| (n - 1) / 10)
                                            .collect::<BTreeSet<_>>()
                                            .len(),
                                        8
                                    );
                                }
                            }
                        }
                        assert_eq!(evidence.reference, order);
                        let zone = &plan.structure.as_ref().unwrap().zones[0];
                        let size = zone.fixed.len() + zone.pool.len();
                        assert_eq!(
                            zone.fixed.iter().copied().collect::<BTreeSet<_>>(),
                            order[..zone.fixed.len()].iter().copied().collect()
                        );
                        assert_eq!(
                            zone.pool.iter().copied().collect::<BTreeSet<_>>(),
                            order[zone.fixed.len()..size].iter().copied().collect()
                        );
                        union.extend(zone.fixed.iter().chain(&zone.pool).copied());
                    }
                    sides.push((order, union));
                }
                assert!(sides[0].0.iter().eq(sides[1].0.iter().rev()));
                assert!(sides[0].1.is_disjoint(&sides[1].1));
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
