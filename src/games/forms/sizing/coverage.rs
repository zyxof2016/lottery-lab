//! Compare entire KL8 tickets under a ceiling without changing a requested
//! exact-cost preview. All scores use counts of draws, never rounded rates.
use super::{
    MAX_RECOMMENDED_COST, ZoneSpec, budgets, layout, manual::combinations, prepare, zone_choices,
};
use crate::{
    domain::{Form, Game, Money},
    games::{forms::kl8_pool, kl8, unit_cost},
};
use anyhow::ensure;
use serde::Serialize;
use std::cmp::Reverse;

#[derive(Clone, Copy)]
struct Shape {
    spec: ZoneSpec,
    lines: u128,
    weight: u128,
}

impl Shape {
    fn new(spec: ZoneSpec, lines: u128) -> Self {
        Self {
            spec,
            lines,
            weight: kl8_pool::best_line_weight(spec),
        }
    }

    fn form(self) -> Form {
        if self.spec.fixed == 0 {
            Form::Multiple
        } else {
            Form::Dantuo
        }
    }

    // Condition on exactly b banker hits, then choose d drag hits and
    // 20-b-d numbers outside the ticket. Every possible draw occurs once.
    fn at_least(self, target: usize, missed_bankers: bool) -> u128 {
        let spec = self.spec;
        let pool = spec.total - spec.fixed;
        let outside = 80 - spec.total;
        let max_b = if missed_bankers { 0 } else { spec.fixed };
        let mut ways = 0;
        for b in 0..=max_b {
            let needed = target.saturating_sub(b);
            if needed > spec.take {
                continue;
            }
            let low = needed.max((20 - b).saturating_sub(outside));
            for d in low..=pool.min(20 - b) {
                ways += combinations(spec.fixed, b)
                    * combinations(pool, d)
                    * combinations(outside, 20 - b - d);
            }
        }
        ways
    }

    fn rank(self, target: usize) -> (u128, Reverse<u128>, u128, Reverse<usize>) {
        let score = if target == 0 {
            self.weight
        } else {
            self.at_least(target, false)
        };
        (
            score,
            Reverse(self.lines),
            self.weight,
            Reverse(self.spec.fixed),
        )
    }

    fn describe(self, play: &str, threshold: usize, unit: Money) -> anyhow::Result<Choice> {
        let spec = self.spec;
        let width = spec.fixed + spec.take;
        let cost = self.lines as Money * unit;
        let total = combinations(80, 20) as f64;
        let form = self.form();
        let default = super::template(Game::Kl8, play, form).1[0];
        // A price alone cannot identify a custom shape. A target such as
        // all hits may prefer a different banker count at the same price.
        let preset = budgets::list(Game::Kl8, play, form)?.iter().any(|budget| {
            budget.option.cost == cost && budget.kl8_spec(default).fixed == spec.fixed
        });
        Ok(Choice {
            form,
            cost,
            preset,
            fixed: spec.fixed,
            pool: spec.total - spec.fixed,
            mean: self.weight as f64 / total,
            at_least: self.at_least(threshold, false) as f64 / total,
            full: self.at_least(width, false) as f64 / total,
            positive_on_miss: (spec.fixed > 0).then(|| {
                self.at_least(kl8::minimum_positive_hits(width), true) as f64
                    / combinations(80 - spec.fixed, 20) as f64
            }),
        })
    }
}

fn shapes(play: &str, form: Form) -> anyhow::Result<Vec<Shape>> {
    let (options, specs) = layout(Game::Kl8, play, form)?;
    Ok(zone_choices(
        specs[0],
        &options.zones[0],
        options.kind,
        options.max_tickets as u128,
    )
    .into_iter()
    .map(|(spec, count)| Shape::new(spec, count))
    .collect())
}

fn best(shapes: &[Shape], limit: u128, target: usize) -> Option<Shape> {
    shapes
        .iter()
        .copied()
        .filter(|s| s.lines <= limit)
        .max_by_key(|s| s.rank(target))
}

// Include the best affordable banker shape at each existing banker price
// and wherever it improves on a legal multiple. No dependency on list().
pub(super) fn banker_tiers(
    play: &str,
    counts: impl Iterator<Item = u128>,
) -> anyhow::Result<Vec<(ZoneSpec, u128)>> {
    let bankers = shapes(play, Form::Dantuo)?;
    let ceilings = counts
        .chain(std::iter::once(u128::MAX))
        .map(|n| (n, 0))
        .chain(
            shapes(play, Form::Multiple)?
                .into_iter()
                .map(|s| (s.lines, s.weight)),
        );
    Ok(ceilings
        .filter_map(|(limit, floor)| {
            let choice = best(&bankers, limit, 0)?;
            (choice.weight > floor).then_some((choice.spec, choice.lines))
        })
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    form: Form,
    cost: Money,
    preset: bool,
    fixed: usize,
    pool: usize,
    mean: f64,
    at_least: f64,
    full: f64,
    positive_on_miss: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    current: Choice,
    same_form: Option<Choice>,
    other_form: Option<Choice>,
    threshold: usize,
    compared: usize,
}

pub fn compare(
    play: &str,
    form: Form,
    sizes: &str,
    ceiling: Money,
    target: usize,
) -> anyhow::Result<Comparison> {
    ensure!(
        matches!(form, Form::Multiple | Form::Dantuo),
        "请选择可用的复式或胆拖。"
    );
    ensure!(
        (1..=MAX_RECOMMENDED_COST).contains(&ceiling),
        "单票上限须大于零且不超过 1,000 元。"
    );
    let spec = prepare(Game::Kl8, play, form, sizes)?.specs[0];
    let width = spec.fixed + spec.take;
    ensure!(target <= width, "目标不能超过每注选号数。");
    let threshold = if target == 0 {
        kl8::minimum_positive_hits(width)
    } else {
        target
    };
    let unit = unit_cost(Game::Kl8, play);
    let limit = u128::from(ceiling / unit);
    let current = Shape::new(spec, combinations(spec.total - spec.fixed, spec.take));
    let own = shapes(play, form)?;
    let other = match form {
        Form::Dantuo => shapes(play, Form::Multiple)?,
        Form::Multiple if width >= 3 => shapes(play, Form::Dantuo)?,
        _ => Vec::new(),
    };
    let same = best(&own, limit, target);
    let alternate = best(&other, limit, target)
        .filter(|s| same.is_none_or(|item| s.rank(target) > item.rank(target)));
    let describe = |shape: Shape| shape.describe(play, threshold, unit);
    Ok(Comparison {
        current: describe(current)?,
        same_form: same
            .filter(|s| s.lines != current.lines || s.spec.fixed != spec.fixed)
            .map(describe)
            .transpose()?,
        other_form: alternate.map(describe).transpose()?,
        threshold,
        compared: own
            .iter()
            .chain(&other)
            .filter(|s| s.lines <= limit)
            .count(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_counts_recover_the_exact_mean_for_every_legal_shape() -> anyhow::Result<()> {
        for width in 1..=10 {
            let play = format!("pick{width}");
            for form in [Form::Multiple, Form::Dantuo] {
                if width < 3 && form.is_dantuo() {
                    continue;
                }
                for s in shapes(&play, form)? {
                    let tails = (1..=width)
                        .map(|n| s.at_least(n, false))
                        .collect::<Vec<_>>();
                    assert_eq!(tails.iter().sum::<u128>(), s.weight);
                    assert!(tails.windows(2).all(|pair| pair[0] >= pair[1]));
                    assert_eq!(
                        tails[0],
                        combinations(80, 20)
                            - if s.spec.total <= 60 {
                                combinations(80 - s.spec.total, 20)
                            } else {
                                0
                            }
                    );
                    if form.is_dantuo() {
                        let missed = s.at_least(kl8::minimum_positive_hits(width), true);
                        assert!(missed > 0 && missed <= combinations(80 - s.spec.fixed, 20));
                        assert_eq!(s.at_least(width, true), 0);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn alternatives_fit_the_ceiling_and_keep_exact_prices_available() -> anyhow::Result<()> {
        let result = compare("pick5", Form::Dantuo, "1:10", 42000, 0)?;
        let best = result.same_form.unwrap();
        assert_eq!(result.current.cost, 42000);
        assert_eq!((best.cost, best.fixed, best.pool), (33000, 2, 11));
        assert!(best.mean > result.current.mean && best.full < result.current.full);
        assert!(best.preset && result.current.preset && result.other_form.is_none());
        let result = compare("pick5", Form::Dantuo, "1:10", 42000, 5)?;
        assert!(result.same_form.is_none() && result.other_form.is_none());
        let lower = compare("pick5", Form::Dantuo, "1:10", 25100, 0)?
            .same_form
            .unwrap();
        assert_eq!(
            (lower.cost, lower.fixed, lower.pool, lower.preset),
            (24000, 2, 10, true)
        );
        Ok(())
    }

    #[test]
    fn changing_form_requires_a_separate_choice_and_preserves_the_current_ticket()
    -> anyhow::Result<()> {
        let result = compare("pick6", Form::Multiple, "0:9", 16800, 0)?;
        let other = result.other_form.unwrap();
        assert!(result.same_form.is_none() && result.current.positive_on_miss.is_none());
        assert_eq!(result.current.form, Form::Multiple);
        assert_eq!(
            (other.form, other.cost, other.fixed, other.pool),
            (Form::Dantuo, 16800, 3, 9)
        );
        assert!(other.mean > result.current.mean && other.full < result.current.full);
        assert!(other.positive_on_miss.unwrap() > 0.);
        let full = compare("pick6", Form::Multiple, "0:9", 16800, 6)?;
        assert!(full.other_form.is_none());
        Ok(())
    }

    #[test]
    fn same_price_different_banker_count_requires_custom_sizes() -> anyhow::Result<()> {
        let result = compare("pick5", Form::Dantuo, "2:7", 7000, 5)?;
        let choice = result.same_form.unwrap();
        assert_eq!(
            (choice.fixed, choice.pool, choice.cost),
            (1, 7, result.current.cost)
        );
        assert!(!choice.preset && choice.full > result.current.full);
        Ok(())
    }

    #[test]
    fn ceilings_handle_saturation_no_affordable_shape_and_invalid_requests() -> anyhow::Result<()> {
        let result = compare("pick1", Form::Multiple, "0:80", 100000, 0)?;
        let cheapest = result.same_form.unwrap();
        assert_eq!(
            (cheapest.pool, cheapest.cost, cheapest.mean),
            (61, 12200, 1.)
        );
        assert!(result.other_form.is_none());
        let tiny = compare("pick2", Form::Multiple, "0:3", 599, 0)?;
        assert!(tiny.compared == 0 && tiny.same_form.is_none() && tiny.other_form.is_none());
        assert!(compare("pick2", Form::Dantuo, "1:3", 1000, 1).is_err());
        assert!(compare("pick6", Form::Dantuo, "4:5", 10000, 1).is_err());
        assert!(compare("pick6", Form::Multiple, "0:9", 100001, 0).is_err());
        assert!(compare("pick6", Form::Multiple, "0:9", 10000, 7).is_err());
        assert!(compare("pick6", Form::Single, "0:6", 1600, 0).is_err());
        Ok(())
    }
}
