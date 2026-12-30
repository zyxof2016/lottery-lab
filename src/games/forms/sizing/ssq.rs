//! Exact coverage of one complete SSQ ticket. Lines in the expansion are dependent.
use super::{
    Selection, ZoneSpec, adaptive::Decision, budgets, exact_shapes, layout, manual::combinations,
};
use crate::{
    domain::{Form, Game, Plan},
    games::forms,
};
use serde::Serialize;
use std::cmp::Reverse;

const REDS: usize = 33;
const DRAW: usize = 6;
const BLUES: usize = 16;

// With b winning bankers and d winning drags, the best line has b + min(d, take)
// hits. Count each draw once, including the draws where every banker misses.
fn four_red_draws(red: ZoneSpec) -> u128 {
    let drags = red.total - red.fixed;
    let outside = REDS - red.total;
    let mut ways = 0;
    for b in 0..=red.fixed {
        let needed = 4_usize.saturating_sub(b);
        if needed > red.take {
            continue;
        }
        let rest = DRAW - b;
        for d in needed.max(rest.saturating_sub(outside))..=drags.min(rest) {
            ways += combinations(red.fixed, b)
                * combinations(drags, d)
                * combinations(outside, rest - d);
        }
    }
    ways
}

// The preset keeps the number of blues fixed, so this also maximizes
// the chance of any regular prize over its eligible banker shapes.
pub(super) fn best_four(shapes: &[Selection]) -> Option<&Selection> {
    shapes.iter().max_by_key(|s| {
        let red = s.specs[0];
        (four_red_draws(red), Reverse(red.fixed))
    })
}

pub(super) fn choose(shapes: &[Selection]) -> Option<Decision<'_>> {
    let selection = best_four(shapes)?;
    let red = selection.specs[0];
    let blues = selection.specs[1].total;
    let mut reasons = vec![format!(
        "自动胆拖保留 {blues} 个蓝球，选 {} 胆 {} 拖。主策略、实验策略和随机对照使用相同规格。",
        red.fixed,
        red.total - red.fixed
    )];
    if shapes.len() > 1 {
        let alternatives = shapes
            .iter()
            .map(|s| {
                let r = s.specs[0];
                format!(
                    "{} 胆 {} 拖为 {:.3}%",
                    r.fixed,
                    r.total - r.fixed,
                    four_red_draws(r) as f64 * 100.0 / combinations(REDS, DRAW) as f64
                )
            })
            .collect::<Vec<_>>()
            .join("，");
        reasons.push(format!(
            "按均匀开奖计算，至少一注中 4 红及以上的概率，{alternatives}。胆码越多，全部命中的概率越低。"
        ));
    }
    Some(Decision { selection, reasons })
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub form: Form,
    pub fixed: usize,
    pub pool: usize,
    pub blues: usize,
    pub preset: bool,
    pub four_red: f64,
    pub all_bankers: Option<f64>,
    pub regular_win: f64,
}

fn describe(shape: &Selection, preset: bool) -> Choice {
    let red = shape.specs[0];
    let blues = shape.specs[1].total;
    let total = combinations(REDS, DRAW);
    let four = four_red_draws(red);
    // Count every draw with a covered blue, plus uncovered blues with at least four reds.
    let win = total * blues as u128 + four * (BLUES - blues) as u128;
    Choice {
        form: shape.form,
        fixed: red.fixed,
        pool: red.total - red.fixed,
        blues,
        preset,
        four_red: four as f64 / total as f64,
        all_bankers: (red.fixed > 0)
            .then(|| combinations(REDS - red.fixed, DRAW - red.fixed) as f64 / total as f64),
        regular_win: win as f64 / (total * BLUES as u128) as f64,
    }
}

// Only live structured previews use this comparison. A price match alone
// does not identify a preset, particularly when the blue count changes.
pub fn choices(plan: &Plan) -> anyhow::Result<Vec<Choice>> {
    let mut choices = Vec::new();
    for (form, _) in forms::options(Game::Ssq, &plan.play) {
        if form == Form::Single {
            continue;
        }
        let (options, template) = layout(Game::Ssq, &plan.play, form)?;
        let shapes = exact_shapes(Game::Ssq, form, &options, &template, plan.tickets.len());
        if shapes.is_empty() {
            continue;
        }
        let preset = budgets::list(Game::Ssq, &plan.play, form)?
            .into_iter()
            .find(|b| b.option.cost == plan.cost);
        for shape in shapes {
            let matches = preset.as_ref().is_some_and(|b| {
                let specs = b.ssq_specs(&template);
                specs
                    .iter()
                    .zip(&shape.specs)
                    .all(|(a, b)| a.fixed == b.fixed && a.total == b.total)
            });
            choices.push(describe(&shape, matches));
        }
    }
    Ok(choices)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::Role,
        games::{ARCHIVE_TICKETS, Request},
    };

    #[test]
    fn ssq_counts_match_exhaustive_draws_against_expanded_tickets() -> anyhow::Result<()> {
        // Enumerate all six-bit subsets of 33 bits independently of the formula.
        let cases = [
            (Form::Dantuo, "3:4,0:1"),
            (Form::DantuoBoth, "5:4,0:2"),
            (Form::MultipleBoth, "0:7,0:3"),
            (Form::MultipleBack, "0:6,0:16"),
        ];
        for (form, sizes) in cases {
            let shape = super::super::prepare(Game::Ssq, "standard", form, sizes)?;
            let plan = forms::generate_sized(&request(), &shape, forms::SizingMode::Custom)?;
            let mask = |ns: &[u8]| ns.iter().fold(0_u64, |bits, n| bits | (1 << (n - 1)));
            let mut lines: Vec<_> = plan.tickets.iter().map(|t| mask(&t.main)).collect();
            lines.sort_unstable();
            lines.dedup();
            let fixed = mask(&plan.structure.as_ref().unwrap().zones[0].fixed);
            let (mut total, mut four, mut bankers) = (0, 0, 0);
            let mut win = 0b111111_u64;
            while win < 1 << 33 {
                total += 1;
                four += u128::from(lines.iter().any(|line| (win & line).count_ones() >= 4));
                bankers += u128::from(win & fixed == fixed);
                let low = win & win.wrapping_neg();
                let carry = win + low;
                win = carry | (((win ^ carry) >> 2) / low);
            }
            let choice = describe(&shape, false);
            assert_eq!(total, 1_107_568_u128);
            assert_eq!(four_red_draws(shape.specs[0]), four);
            assert_eq!(
                choice.all_bankers,
                (fixed != 0).then_some(bankers as f64 / total as f64)
            );
            let losing = (total - four) * (16 - choice.blues as u128);
            assert!(
                (choice.regular_win - (1.0 - losing as f64 / (total * 16) as f64)).abs() < 1e-14
            );
        }
        Ok(())
    }

    fn request() -> Request<'static> {
        Request {
            game: Game::Ssq,
            play: "standard",
            issue: "2026100",
            count: ARCHIVE_TICKETS,
            role: Role::Primary,
            sample: 0,
            history: &[],
        }
    }

    #[test]
    fn ssq_same_price_alternatives_reproduce_the_quoted_structure_and_cost() -> anyhow::Result<()> {
        let request = request();
        for (form, _) in forms::options(Game::Ssq, request.play) {
            if form == Form::Single {
                continue;
            }
            for budget in budgets::list(Game::Ssq, request.play, form)? {
                let plan = budget.resolve(&request)?.generate(&request)?;
                let rows = choices(&plan)?;
                let mut current = 0;
                for row in rows {
                    let generated = if row.preset {
                        let preset = budgets::list(Game::Ssq, request.play, row.form)?
                            .into_iter()
                            .find(|b| b.option.cost == plan.cost)
                            .unwrap();
                        if form == row.form {
                            current += 1;
                        }
                        preset.resolve(&request)?.generate(&request)?
                    } else {
                        let input = format!("{}:{},0:{}", row.fixed, row.pool, row.blues);
                        let shape =
                            super::super::prepare(Game::Ssq, request.play, row.form, &input)?;
                        forms::generate_sized(&request, &shape, forms::SizingMode::Custom)?
                    };
                    assert_eq!(generated.cost, plan.cost);
                    let zones = &generated.structure.as_ref().unwrap().zones;
                    assert_eq!(
                        (
                            zones[0].fixed.len(),
                            zones[0].pool.len(),
                            zones[1].pool.len()
                        ),
                        (row.fixed, row.pool, row.blues)
                    );
                    if form == row.form
                        && form.is_dantuo()
                        && row.blues == plan.structure.as_ref().unwrap().zones[1].pool.len()
                    {
                        let chosen = &plan.structure.as_ref().unwrap().zones[0];
                        let red = forms::set(
                            "红球",
                            forms::Field::Main,
                            33,
                            6,
                            chosen.fixed.len() + chosen.pool.len(),
                            chosen.fixed.len(),
                        );
                        assert!(
                            four_red_draws(red) as f64 / combinations(33, 6) as f64 >= row.four_red
                        );
                    }
                }
                assert_eq!(current, 1);
            }
        }
        Ok(())
    }
}
