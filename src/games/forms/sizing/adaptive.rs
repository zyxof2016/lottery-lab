use super::{Selection, SizingOptions, selection, size_zone};
use crate::{
    domain::{Form, Plan, StructureKind},
    games::forms::{Field, ZoneSpec},
};
use std::cmp::Reverse;

const MIN_HISTORY: usize = 10;
const MIN_GAP: usize = 2;
pub(in crate::games::forms) const REFERENCE_TICKETS: usize = 12;

pub(super) fn shapes(
    form: Form,
    layout: &SizingOptions,
    template: &[ZoneSpec],
    tickets: usize,
) -> Vec<Selection> {
    let mut partial = vec![(vec![], tickets as u128)];
    for (&spec, zone) in template.iter().zip(&layout.zones) {
        let mut choices = Vec::new();
        for fixed in zone.fixed_min..=zone.fixed_max {
            for pool in zone.total_min.saturating_sub(fixed).max(1)..=zone.total_max - fixed {
                let mut sized = spec;
                let Ok(count) = size_zone(&mut sized, zone, layout.kind, fixed, pool) else {
                    continue;
                };
                if count > tickets as u128 {
                    break;
                }
                if count != 0 && (tickets as u128) % count == 0 {
                    choices.push((sized, count));
                }
            }
        }
        partial = partial
            .into_iter()
            .flat_map(|(prefix, left)| {
                choices
                    .iter()
                    .filter(move |(_, count)| left % count == 0)
                    .map(move |&(spec, count)| {
                        let mut specs = prefix.clone();
                        specs.push(spec);
                        (specs, left / count)
                    })
            })
            .collect();
    }
    let mut shapes: Vec<_> = partial
        .into_iter()
        .filter(|(_, left)| *left == 1)
        .map(|(specs, _)| {
            let sizes = specs
                .iter()
                .map(|spec| (spec.fixed, spec.total - spec.fixed))
                .collect::<Vec<_>>();
            selection(form, layout, specs, &sizes)
        })
        .collect();
    shapes.sort_by_key(|shape| {
        shape
            .specs
            .iter()
            .zip(template)
            .map(|(candidate, original)| candidate.total.abs_diff(original.total))
            .sum::<usize>()
    });
    shapes
}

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
        "自动胆拖按同成本的合法规格比较，选择 {count} 个胆码。三套策略用同样的号码个数组票。",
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
            let basis = if plan.trace.main_ranks.is_empty() {
                "主策略参考票频次"
            } else {
                "主策略红球频次"
            };
            format!(
                "{label}可选 {first} 至 {last} 个胆码。按{basis}，本期选 {fixed} 胆 {pool} 拖，胆码分界领先 {margin} 次。分界至少领先 {MIN_GAP} 次才计入比较，同分优先少胆。"
            )
        };
        reasons.push(reason);
    }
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
    if matches!(spec.field, Field::Main) && !plan.trace.main_ranks.is_empty() {
        return plan
            .trace
            .main_ranks
            .iter()
            .map(|row| (row.number, row.occurrences))
            .collect();
    }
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
