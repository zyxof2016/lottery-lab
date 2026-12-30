//! Compare banker events for complete tickets with the same form and price.
//! The identities of the numbers are immaterial under uniform draws.
use super::{ZoneSpec, exact_shapes, layout, manual::combinations};
use crate::domain::{Game, Plan};
use serde::Serialize;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Choice {
    pub sizes: String,
    pub label: String,
    pub count: usize,
    pub all_hit: f64,
    pub any_hit: f64,
}

fn describe(game: Game, specs: &[ZoneSpec]) -> Choice {
    let (main, _, extra, _) = game.shape();
    let mut all = 1.0;
    let mut none = 1.0;
    let mut labels = Vec::new();
    let mut sizes = Vec::new();
    for (spec, drawn) in specs
        .iter()
        .zip([main + usize::from(game == Game::Qlc), extra])
    {
        let total = usize::from(spec.max);
        let fixed = spec.fixed;
        let pool = spec.total - fixed;
        let denominator = combinations(total, fixed) as f64;
        all *= combinations(drawn, fixed) as f64 / denominator;
        none *= combinations(total - drawn, fixed) as f64 / denominator;
        let zone = if game == Game::Dlt { spec.label } else { "" };
        labels.push(if fixed > 0 {
            format!("{zone}{fixed} 胆 {pool} 拖")
        } else {
            format!("{zone}{pool} 个")
        });
        sizes.push(format!("{fixed}:{pool}"));
    }
    Choice {
        sizes: sizes.join(","),
        label: labels.join(" · "),
        count: specs.iter().map(|s| s.fixed).sum(),
        all_hit: all,
        any_hit: 1.0 - none,
    }
}

pub fn choices(game: Game, plan: &Plan) -> anyhow::Result<Vec<Choice>> {
    if !matches!(game, Game::Dlt | Game::Qlc | Game::Kl8) || !plan.form.is_dantuo() {
        return Ok(vec![]);
    }
    let Some(structure) = &plan.structure else {
        return Ok(vec![]);
    };
    let (options, template) = layout(game, &plan.play, plan.form)?;
    let mut shapes = exact_shapes(game, plan.form, &options, &template, plan.tickets.len());
    // Prefer the actual ticket, then the nearest number of drags. DLT back
    // bankers are fixed by form, so each banker count has unique probabilities.
    shapes.sort_by_key(|shape| {
        shape
            .specs
            .iter()
            .zip(&structure.zones)
            .map(|(s, z)| {
                s.fixed.abs_diff(z.fixed.len()) + (s.total - s.fixed).abs_diff(z.pool.len())
            })
            .sum::<usize>()
    });
    let mut result = Vec::<Choice>::new();
    for s in shapes {
        let choice = describe(game, &s.specs);
        if !result.iter().any(|r| r.count == choice.count) {
            result.push(choice);
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::super::prepare;
    use super::*;
    use crate::{
        domain::{Form, Role},
        games::{
            Request,
            forms::{SizingMode, generate_sized},
        },
    };

    #[test]
    fn banker_probabilities_use_independent_dlt_zones_and_include_qlc_special() -> anyhow::Result<()>
    {
        for (game, play, form, key, all, none) in [
            (
                Game::Dlt,
                "standard",
                Form::DantuoBoth,
                "1:5,1:2",
                5. / 35. * 2. / 12.,
                30. / 35. * 10. / 12.,
            ),
            (
                Game::Dlt,
                "add",
                Form::DantuoBack,
                "0:5,1:2",
                2. / 12.,
                10. / 12.,
            ),
            (
                Game::Qlc,
                "standard",
                Form::Dantuo,
                "1:7",
                8. / 30.,
                22. / 30.,
            ),
            (
                Game::Kl8,
                "pick5",
                Form::Dantuo,
                "2:4",
                20. * 19. / (80. * 79.),
                60. * 59. / (80. * 79.),
            ),
        ] {
            let s = prepare(game, play, form, key)?;
            let c = describe(game, &s.specs);
            assert!((c.all_hit - all).abs() < 1e-12);
            assert!((1. - c.any_hit - none).abs() < 1e-12);
        }
        Ok(())
    }

    #[test]
    fn banker_choices_keep_custom_current_first_and_reproduce_exact_cost() -> anyhow::Result<()> {
        for (game, play, form, key) in [
            (Game::Dlt, "add", Form::DantuoFront, "3:3,0:2"),
            (Game::Dlt, "standard", Form::DantuoBoth, "3:3,1:4"),
            (Game::Qlc, "standard", Form::Dantuo, "1:10"),
            (Game::Kl8, "pick6", Form::Dantuo, "1:8"),
        ] {
            let q = Request {
                game,
                play,
                issue: "2026100",
                count: 8,
                role: Role::Primary,
                sample: 0,
                history: &[],
            };
            let generate = |sizes: &str| {
                generate_sized(&q, &prepare(game, play, form, sizes)?, SizingMode::Custom)
            };
            let plan = generate(key)?;
            let variants = choices(game, &plan)?;
            assert_eq!(variants[0].sizes, key);
            assert!(variants.len() > 1, "{game} {key}");
            for v in variants {
                assert_eq!(generate(&v.sizes)?.cost, plan.cost);
            }
        }
        Ok(())
    }
}
