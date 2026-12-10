use super::{Field, ZoneSpec, sizing::adaptive};
use crate::{
    domain::{NumberZone, Plan, PoolEvidence, PoolPick, StructureKind},
    games::{Random, Request},
};
use std::cmp::Reverse;

const POOL_MARGIN: usize = 2;
const BANKER_MARGIN: usize = 1;

pub(super) fn select(
    request: &Request<'_>,
    plan: &Plan,
    spec: ZoneSpec,
    kind: StructureKind,
) -> (NumberZone, PoolEvidence) {
    let mut rng = request.rng(spec.label);
    let mut scores = [0_usize; 10];
    for (code, parts) in plan.trace.ranked_codes.iter().zip(&plan.trace.digit_scores) {
        let values = match spec.field {
            Field::Position(index) => &code.as_bytes()[index..index + 1],
            _ => code.as_bytes(),
        };
        for &digit in values {
            let score = &mut scores[usize::from(digit - b'0')];
            *score = (*score).max(parts.digit_frequency + parts.sum_bonus);
        }
    }

    let banker_count = adaptive::distinct_bankers(&spec, kind);
    let bankers = if banker_count == 0 {
        vec![]
    } else {
        let ranks = adaptive::rank(plan, &spec, kind);
        select_near_cutoff(&ranks, banker_count, BANKER_MARGIN, &mut rng)
    };

    let mut ranked: Vec<_> = (spec.min..=spec.max)
        .filter(|number| !bankers.iter().any(|(banker, _)| banker == number))
        .map(|number| (number, scores[usize::from(number)], rng.next()))
        .collect();
    ranked.sort_unstable_by_key(|&(_, score, tie)| (Reverse(score), tie));
    let ranked: Vec<_> = ranked
        .into_iter()
        .map(|(number, score, _)| (number, score))
        .collect();
    let pool = select_near_cutoff(&ranked, spec.total - spec.fixed, POOL_MARGIN, &mut rng);

    let mut fixed: Vec<_> = bankers.iter().map(|&(number, _)| number).collect();
    let mut picks: Vec<_> = bankers
        .iter()
        .map(|&(number, count)| PoolPick {
            number,
            banker: true,
            source: format!("{count} 注加权参考票支持该胆码，分界附近按期次种子取号"),
        })
        .collect();
    if kind == StructureKind::Group3 && spec.fixed == 2 {
        fixed.push(fixed[0]);
        picks.push(picks[0].clone());
    }
    let mut numbers: Vec<_> = pool.iter().map(|&(number, _)| number).collect();
    picks.extend(pool.into_iter().map(|(number, score)| PoolPick {
        number,
        banker: false,
        source: format!("包含该数字的最佳组合得 {score} 分，分界附近按期次种子取号"),
    }));
    let reference = bankers
        .into_iter()
        .chain(ranked)
        .map(|(number, _)| number)
        .collect();
    fixed.sort_unstable();
    numbers.sort_unstable();
    (
        NumberZone {
            label: spec.label.into(),
            fixed,
            pool: numbers,
            take: spec.take,
        },
        PoolEvidence {
            label: spec.label.into(),
            picks,
            reference,
            capped: vec![],
        },
    )
}

fn select_near_cutoff(
    ranked: &[(u8, usize)],
    count: usize,
    margin: usize,
    rng: &mut Random,
) -> Vec<(u8, usize)> {
    let (top, tail) = ranked.split_at(count - 1);
    let minimum = tail[0].1.saturating_sub(margin);
    let available = tail.partition_point(|&(_, score)| score >= minimum);
    let mut selected = top.to_vec();
    selected.push(tail[rng.index(available)]);
    selected
}

pub(super) fn selection_order(dantuo: bool, ticket_reason: &str) -> Vec<String> {
    let mut order = vec![format!(
        "用近 36 期给组合计分，最近 {} 期的权重为其余期次的 {} 倍。实验策略另计加权和值频次。",
        super::super::fc3d::RECENT_DRAWS,
        super::super::fc3d::RECENT_WEIGHT
    )];
    if dantuo {
        order.push(format!(
            "按前 12 注加权参考票的支持注数选胆码。最后一个胆码可在少至多 {BANKER_MARGIN} 注的候选中按期次种子选取。"
        ));
    }
    order.extend([
        "各位置或号码区按包含该数字的最高组合分排序，依规格取足号码。".into(),
        format!(
            "最后一个池内号码按期次种子从达到分界分数或低至多 {POOL_MARGIN} 分的候选中取，用于复式号码池或胆拖的拖码。"
        ),
        ticket_reason.into(),
    ]);
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_cutoff_rotation_preserves_top_digits_and_score_margin() {
        let ranked = [(0, 12), (1, 10), (2, 8), (3, 7)];
        let mut alternatives = std::collections::BTreeSet::new();
        for issue in 1..=32 {
            let mut rng = Random::new(&issue.to_string());
            let selection = select_near_cutoff(&ranked, 2, POOL_MARGIN, &mut rng);
            assert_eq!(selection[0], ranked[0]);
            alternatives.insert(selection[1]);
        }
        assert_eq!(alternatives, [ranked[1], ranked[2]].into());
    }
}
