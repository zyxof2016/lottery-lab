use super::Selection;
use crate::{
    domain::{Game, Plan},
    games::{
        Request,
        forms::{Field, ZoneSpec, fc3d_pool, kl8_pool, ssq_pool},
    },
};
use std::cmp::Reverse;

const MIN_HISTORY: usize = 10;
const MIN_GAP: usize = 2;
pub(in crate::games::forms) const REFERENCE_TICKETS: usize = 12;

pub(super) struct Decision<'a> {
    pub(super) selection: &'a Selection,
    pub(super) reasons: Vec<String>,
}

// KL8 has one zone. exact_shapes has already enforced the banker miss rule.
pub(super) fn best_line(shapes: &[Selection]) -> Option<&Selection> {
    shapes.iter().min_by_key(|shape| {
        let spec = shape.specs[0];
        (Reverse(kl8_pool::best_line_weight(spec)), spec.fixed)
    })
}

pub(super) fn choose_best_line(shapes: &[Selection]) -> Option<Decision<'_>> {
    let selection = best_line(shapes)?;
    let spec = selection.specs[0];
    let mut reasons = vec![format!(
        "选 {} 胆 {} 拖，每注保留全部胆码和 {} 个拖码。",
        spec.fixed,
        spec.total - spec.fixed,
        spec.take
    )];
    if shapes.len() > 1 {
        let alternatives = shapes
            .iter()
            .map(|shape| {
                let zone = shape.specs[0];
                format!(
                    "{} 胆 {} 拖为 {:.3} 个",
                    zone.fixed,
                    zone.total - zone.fixed,
                    kl8_pool::mean_best(zone)
                )
            })
            .collect::<Vec<_>>()
            .join("，");
        reasons.push(format!(
            "同价规格的单注最高命中数理论均值，{alternatives}。"
        ));
    }
    Some(Decision { selection, reasons })
}

pub(super) fn choose<'a>(
    shapes: &'a [Selection],
    plan: &Plan,
    history_count: usize,
) -> Option<Decision<'a>> {
    let score = |shape: &Selection| {
        let gap = if history_count >= MIN_HISTORY {
            shape
                .specs
                .iter()
                .map(|spec| gap(plan, spec))
                .filter(|&value| value >= MIN_GAP)
                .sum()
        } else {
            0
        };
        let bankers: usize = shape.specs.iter().map(|spec| spec.fixed).sum();
        // A sharp cutoff supports using additional bankers. When signals tie, leave more places open.
        (Reverse(gap), bankers)
    };
    let selection = shapes.iter().min_by_key(|shape| score(shape))?;
    let mut reasons = vec![format!(
        "自动胆拖比较展开注数相同的可选规格，本期选择 {count} 个胆码。各策略使用同样的号码个数。",
        count = selection.specs.iter().map(|spec| spec.fixed).sum::<usize>()
    )];
    for (index, spec) in selection
        .specs
        .iter()
        .enumerate()
        .filter(|(_, spec)| spec.fixed > 0)
    {
        let counts = || shapes.iter().map(|shape| shape.specs[index].fixed);
        let first = counts().min().unwrap();
        let last = counts().max().unwrap();
        let pool = spec.total - spec.fixed;
        let label = spec.label;
        let fixed = spec.fixed;
        let margin = gap(plan, spec);
        let reason = if first == last {
            format!("{label}选 {fixed} 胆 {pool} 拖。")
        } else if history_count < MIN_HISTORY {
            format!(
                "{label}样本少于 {MIN_HISTORY} 期，本期选 {fixed} 胆 {pool} 拖。同等信号时优先少胆。"
            )
        } else {
            format!(
                "{label}可选 {first} 至 {last} 个胆码。按主策略参考票频次，本期选 {fixed} 胆 {pool} 拖，胆码分界领先 {margin} 次。分界至少领先 {MIN_GAP} 次才计入比较，同分优先少胆。"
            )
        };
        reasons.push(reason);
    }
    Some(Decision { selection, reasons })
}

/// FC3D and SSQ compare same-cost shapes by the best summed ticket score the primary strategy
/// can reach.
pub(super) fn choose_scored<'a>(
    shapes: &'a [Selection],
    request: &Request<'_>,
    plan: &Plan,
) -> Option<Decision<'a>> {
    let describe = |shape: &Selection| {
        shape
            .specs
            .iter()
            .map(|spec| {
                let pool = spec.total - spec.fixed;
                // One banker zone needs no name. Several zones each carry theirs.
                let zone = if shape.specs.len() > 1 {
                    format!("{} ", spec.label)
                } else {
                    String::new()
                };
                if spec.fixed == 0 {
                    format!("{} {pool} 个", spec.label)
                } else {
                    format!("{zone}{} 胆 {pool} 拖", spec.fixed)
                }
            })
            .collect::<Vec<_>>()
            .join("、")
    };
    let bankers = |shape: &Selection| shape.specs.iter().map(|spec| spec.fixed).sum::<usize>();
    let compared = request.history.len() >= MIN_HISTORY && shapes.len() > 1;
    let ssq_scores =
        (compared && request.game == Game::Ssq).then(|| crate::games::ssq::scores(request));
    let totals: Vec<_> = shapes
        .iter()
        .map(|shape| {
            if !compared {
                0
            } else if let Some(scores) = &ssq_scores {
                ssq_pool::select(request, &shape.specs, scores).total
            } else {
                fc3d_pool::best_total(request, plan, shape.kind, &shape.specs)
            }
        })
        .collect();
    let (chosen, selection) = shapes
        .iter()
        .enumerate()
        .min_by_key(|&(index, shape)| (Reverse(totals[index]), bankers(shape)))?;

    let dantuo = bankers(selection) > 0;
    let others = || {
        shapes
            .iter()
            .zip(&totals)
            .enumerate()
            .filter(move |&(index, _)| index != chosen)
            .map(|(_, shape)| shape)
    };
    let mut reasons = vec![if dantuo {
        format!(
            "自动胆拖比较展开注数相同的可选规格，本期选 {}。各策略使用同样的号码个数。",
            describe(selection)
        )
    } else {
        format!(
            "比较号码个数在各位置的分配，本期为{}。各策略使用同样的分配。",
            describe(selection)
        )
    }];
    reasons.push(if shapes.len() == 1 {
        "该预设只有这一种可选规格。".into()
    } else if !compared {
        format!(
            "样本少于 {MIN_HISTORY} 期，不比较总分，{}。",
            if dantuo {
                "优先少胆"
            } else {
                "沿用默认分配"
            }
        )
    } else if dantuo {
        format!(
            "主策略在该规格下展开后最高合计 {} 分。{}。同分优先少胆。",
            totals[chosen],
            others()
                .map(|(shape, total)| format!("{}最高 {total} 分", describe(shape)))
                .collect::<Vec<_>>()
                .join("，")
        )
    } else {
        format!(
            "主策略按这一分配展开后最高合计 {} 分，其余 {} 种分配最高 {} 分。同分时优先默认分配，其次优先靠前位置号码较少的分配。",
            totals[chosen],
            shapes.len() - 1,
            others().map(|(_, &total)| total).max().unwrap_or(0)
        )
    });
    Some(Decision { selection, reasons })
}

fn gap(plan: &Plan, spec: &ZoneSpec) -> usize {
    if spec.fixed == 0 {
        return 0;
    }
    let boundary = spec.fixed;
    let mut scores = references(plan, spec);
    scores.sort_unstable_by_key(|item| Reverse(item.count));
    scores[boundary - 1].count - scores[boundary].count
}

struct Reference {
    number: u8,
    count: usize,
    first: usize,
}

fn references(plan: &Plan, spec: &ZoneSpec) -> Vec<Reference> {
    let mut refs: Vec<_> = (spec.min..=spec.max)
        .map(|number| Reference {
            number,
            count: 0,
            first: plan.tickets.len(),
        })
        .collect();
    for (index, ticket) in plan.tickets.iter().enumerate() {
        let numbers = match spec.field {
            Field::Main => &ticket.main,
            Field::Extra => &ticket.extra,
            Field::Position(_) => unreachable!("only set games rank reference numbers"),
        };
        for &n in numbers {
            let entry = &mut refs[usize::from(n - spec.min)];
            entry.first = entry.first.min(index);
            entry.count += 1;
        }
    }
    refs.retain(|entry| entry.count > 0);
    refs
}

// Reference tickets are sorted for display. Their numeric order must not
// decide which tied numbers make a partial pool or become bankers.
pub(in crate::games::forms) fn pool_order(
    request: &Request<'_>,
    plan: &Plan,
    spec: &ZoneSpec,
    automatic: bool,
) -> Vec<(u8, String)> {
    let mut entries = references(plan, spec);
    let mut rng = request.rng(spec.label);
    let ties: Vec<_> = (spec.min..=spec.max).map(|_| rng.next()).collect();
    let order = |entry: &Reference| (entry.first, ties[usize::from(entry.number - spec.min)]);
    let bankers = if automatic { spec.fixed } else { 0 };
    if bankers > 0 {
        entries.sort_by_key(|entry| (Reverse(entry.count), order(entry)));
    }
    entries[bankers..].sort_by_key(order);
    entries
        .into_iter()
        .enumerate()
        .map(|(i, entry)| {
            let source = if i < bankers {
                format!("按胆码频次排序，{} 注策略参考票包含该号码", entry.count)
            } else {
                format!("首次出现在策略参考第 {} 注", entry.first + 1)
            };
            (entry.number, source)
        })
        .collect()
}
