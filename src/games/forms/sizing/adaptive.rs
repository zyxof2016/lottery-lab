use super::Selection;
use crate::{
    domain::{Game, Plan, StructureKind},
    games::{
        Request,
        forms::{Field, ZoneSpec, fc3d_pool, ssq_pool},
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
                .map(|spec| gap(plan, spec, shape.kind))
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
        "自动胆拖按同成本的合法规格比较，选择 {count} 个胆码。各独立方案使用同样的号码个数。",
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
        let margin = gap(plan, spec, selection.kind);
        let reason = if first == last {
            format!("{label}在此成本下可用 {fixed} 个胆码，本期配 {pool} 个拖码。")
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
                } else if distinct_bankers(spec, shape.kind) < spec.fixed {
                    format!("1 个重号胆码 {pool} 拖")
                } else {
                    format!("{zone}{} 胆 {pool} 拖", spec.fixed)
                }
            })
            .collect::<Vec<_>>()
            .join("、")
    };
    let bankers = |shape: &Selection| shape.specs.iter().map(|spec| spec.fixed).sum::<usize>();
    let compared = request.history.len() >= MIN_HISTORY && shapes.len() > 1;
    let totals: Vec<_> = shapes
        .iter()
        .map(|shape| {
            if !compared {
                0
            } else if request.game == Game::Ssq {
                ssq_pool::select(request, &shape.specs).total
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
            "自动胆拖按同成本的合法规格比较，本期选 {}。各独立方案使用同样的号码个数。",
            describe(selection)
        )
    } else {
        format!(
            "同成本下比较号码个数在各位置的分配，本期为{}。各独立方案使用同样的分配。",
            describe(selection)
        )
    }];
    reasons.push(if shapes.len() == 1 {
        "此成本下只有这一种合法规格。".into()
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

fn gap(plan: &Plan, spec: &ZoneSpec, kind: StructureKind) -> usize {
    if spec.fixed == 0 {
        return 0;
    }
    let boundary = distinct_bankers(spec, kind);
    let scores = rank(plan, spec, kind);
    scores[boundary - 1].1 - scores[boundary].1
}

pub(in crate::games::forms) fn distinct_bankers(spec: &ZoneSpec, kind: StructureKind) -> usize {
    spec.fixed - usize::from(kind == StructureKind::Group3 && spec.fixed == 2)
}

pub(in crate::games::forms) fn rank(
    plan: &Plan,
    spec: &ZoneSpec,
    kind: StructureKind,
) -> Vec<(u8, usize)> {
    let minimum = 1 + usize::from(kind == StructureKind::Group3 && spec.fixed == 2);
    let mut ranks: Vec<_> = (spec.min..=spec.max)
        .map(|number| {
            let mut first = plan.tickets.len();
            let mut count = 0;
            for (index, ticket) in plan.tickets.iter().enumerate() {
                let values = match spec.field {
                    Field::Main => ticket.main.as_slice(),
                    Field::Extra => ticket.extra.as_slice(),
                    Field::Position(index) => &ticket.main[index..=index],
                };
                if values.iter().filter(|&&value| value == number).count() >= minimum {
                    first = first.min(index);
                    count += 1;
                }
            }
            (number, count, first)
        })
        .collect();
    ranks.sort_by_key(|&(number, count, first)| (Reverse(count), first, number));
    ranks
        .into_iter()
        .map(|(number, count, _)| (number, count))
        .collect()
}
