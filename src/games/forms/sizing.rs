use super::{MAX_RECOMMENDED_COST, ZoneSpec, banker_rule, manual, recommendation_block, template};
use crate::domain::{Form, Game, StructureKind};
use anyhow::{Context, ensure};
use serde::Serialize;

pub(super) mod adaptive;
pub mod budgets;
pub mod retention;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SizingOptions {
    pub label: &'static str,
    kind: StructureKind,
    zones: Vec<ZoneOptions>,
    unit_cost: u64,
    max_tickets: usize,
    max_cost: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    banker_note: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ZoneOptions {
    label: &'static str,
    range: usize,
    total_min: usize,
    total_max: usize,
    fixed_min: usize,
    fixed_max: usize,
    default_fixed: usize,
    default_pool: usize,
    width: usize,
}

pub struct Selection {
    pub(super) form: Form,
    pub(super) label: &'static str,
    pub(super) kind: StructureKind,
    pub(super) specs: Vec<ZoneSpec>,
    pub(super) key: String,
}

pub fn options(game: Game, play: &str, form: Form) -> anyhow::Result<SizingOptions> {
    Ok(layout(game, play, form)?.0)
}

fn layout(game: Game, play: &str, form: Form) -> anyhow::Result<(SizingOptions, Vec<ZoneSpec>)> {
    ensure!(form != Form::Single, "单式请直接选择注数。");
    let mut schema = manual::schema(game, play, form)?;
    if let Some(reason) = recommendation_block(game, play, form) {
        anyhow::bail!(reason);
    }
    let banker_note = form.is_dantuo().then(|| {
        let main = &mut schema.fields[0];
        let (limit, note) = banker_rule(game, form, main.width);
        main.fixed_max = main.fixed_max.min(limit);
        note
    });
    let (kind, specs) = template(game, play, form);
    let zones = specs
        .iter()
        .zip(schema.fields)
        .map(|(spec, field)| ZoneOptions {
            label: spec.label,
            range: usize::from(spec.max - spec.min) + 1,
            total_min: field.total_min,
            total_max: field.total_max,
            fixed_min: field.fixed_min,
            fixed_max: field.fixed_max,
            default_fixed: spec.fixed,
            default_pool: spec.total - spec.fixed,
            width: field.width,
        })
        .collect();
    Ok((
        SizingOptions {
            label: schema.label,
            kind,
            zones,
            unit_cost: schema.unit_cost,
            max_tickets: (MAX_RECOMMENDED_COST / schema.unit_cost) as usize,
            max_cost: MAX_RECOMMENDED_COST,
            banker_note,
        },
        specs,
    ))
}

pub fn prepare(game: Game, play: &str, form: Form, input: &str) -> anyhow::Result<Selection> {
    let (options, specs) = layout(game, play, form)?;
    ensure!(
        input.len() <= 6 * specs.len(),
        "请为每个号码区填写有效个数。"
    );
    let sizes = input
        .split(',')
        .map(|part| {
            let (fixed, pool) = part.split_once(':').context("号码个数格式无效。")?;
            let fixed = fixed.parse::<usize>().context("胆码个数须为整数。")?;
            let pool = pool.parse::<usize>().context("号码或拖码个数须为整数。")?;
            Ok((fixed, pool))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    ensure!(sizes.len() == specs.len(), "请填写每个号码区或位置的个数。");

    let (specs, ticket_count) = sized_specs(game, form, &options, specs, &sizes)?;
    ensure!(
        ticket_count <= options.max_tickets as u128,
        "会展开 {ticket_count} 注，超过单票 {} 元的推荐上限。请减少号码个数。",
        options.max_cost / 100
    );
    Ok(selection(form, &options, specs, &sizes))
}

fn sized_specs(
    game: Game,
    form: Form,
    options: &SizingOptions,
    mut specs: Vec<ZoneSpec>,
    sizes: &[(usize, usize)],
) -> anyhow::Result<(Vec<ZoneSpec>, u128)> {
    let mut count = 1_u128;
    for ((spec, zone), &(fixed, pool)) in specs.iter_mut().zip(&options.zones).zip(sizes) {
        count *= size_zone(spec, zone, options.kind, fixed, pool)?;
    }

    ensure!(
        has_multiple_position(
            game,
            form,
            options.kind,
            sizes.iter().map(|&(_, pool)| pool)
        ),
        "{}至少有一个位置要选 2 个或更多号码。",
        if game == Game::Qxc && form != Form::MultipleBack {
            "前六位"
        } else {
            "定位复式"
        }
    );
    Ok((specs, count))
}

fn size_zone(
    spec: &mut ZoneSpec,
    zone: &ZoneOptions,
    kind: StructureKind,
    fixed: usize,
    pool: usize,
) -> anyhow::Result<u128> {
    use StructureKind::*;

    ensure!(
        (zone.fixed_min..=zone.fixed_max).contains(&fixed),
        "{}胆码个数应为 {} 至 {}。",
        zone.label,
        zone.fixed_min,
        zone.fixed_max
    );
    let minimum = zone.total_min.saturating_sub(fixed).max(1);
    let maximum = zone.total_max.min(zone.range) - fixed;
    ensure!(
        (minimum..=maximum).contains(&pool),
        "{}{}个数应为 {minimum} 至 {maximum}。",
        zone.label,
        if fixed == 0 { "号码" } else { "拖码" }
    );

    spec.fixed = fixed;
    spec.total = fixed + pool;
    spec.take = zone.width.saturating_sub(fixed);
    Ok(match kind {
        Positions => pool as u128,
        OrderedDantuo => anyhow::bail!("单选全胆拖仅供手工算奖。"),
        Group3 => manual::combinations(pool, spec.take) * 2,
        Sets | Group6 => manual::combinations(pool, spec.take),
    })
}

fn has_multiple_position(
    game: Game,
    form: Form,
    kind: StructureKind,
    mut pools: impl Iterator<Item = usize>,
) -> bool {
    if kind != StructureKind::Positions {
        return true;
    }
    if game == Game::Qxc && form != Form::MultipleBack {
        pools.take(6).any(|pool| pool > 1)
    } else {
        pools.any(|pool| pool > 1)
    }
}

fn exact_shapes(
    game: Game,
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
        .filter(|(specs, left)| {
            *left == 1
                && has_multiple_position(
                    game,
                    form,
                    layout.kind,
                    specs.iter().map(|spec| spec.total),
                )
        })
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

fn selection(
    form: Form,
    options: &SizingOptions,
    specs: Vec<ZoneSpec>,
    sizes: &[(usize, usize)],
) -> Selection {
    let key = sizes
        .iter()
        .map(|(fixed, pool)| format!("{fixed}x{pool}"))
        .collect::<Vec<_>>()
        .join("-");
    Selection {
        form,
        label: options.label,
        kind: options.kind,
        specs,
        key,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        domain::Role,
        games::{
            Request,
            forms::{SizingMode, generate_sized},
        },
    };
    use std::collections::BTreeSet;

    #[test]
    fn configurable_forms_expand_the_quoted_size_with_legal_numbers() -> anyhow::Result<()> {
        let cases = [
            (
                Game::Ssq,
                "standard",
                Form::MultipleBoth,
                "0:8,0:2",
                56,
                200,
            ),
            (Game::Dlt, "add", Form::DantuoBoth, "3:4,1:3", 18, 300),
            (Game::Dlt, "standard", Form::DantuoFront, "4:4,0:2", 4, 200),
            (Game::Fc3d, "group3", Form::Multiple, "0:4", 12, 200),
            (Game::Kl8, "pick3", Form::Dantuo, "1:4", 6, 200),
            (Game::Pl3, "group6", Form::Multiple, "0:5", 10, 200),
            (
                Game::Pl5,
                "standard",
                Form::Multiple,
                "0:1,0:1,0:1,0:1,0:4",
                4,
                200,
            ),
            (
                Game::Qxc,
                "standard",
                Form::MultipleBoth,
                "0:2,0:1,0:1,0:1,0:1,0:1,0:3",
                6,
                200,
            ),
            (Game::Qlc, "standard", Form::Multiple, "0:10", 120, 200),
            (
                Game::Pl5,
                "standard",
                Form::Multiple,
                "0:10,0:10,0:5,0:1,0:1",
                500,
                200,
            ),
            (Game::Dlt, "add", Form::DantuoBoth, "3:11,1:6", 330, 300),
        ];
        for (game, play, form, input, count, unit_cost) in cases {
            let selection = prepare(game, play, form, input)?;
            for role in Role::ALL {
                let request = Request {
                    game,
                    issue: "2026138",
                    play,
                    count: 8,
                    role,
                    sample: 0,
                    history: &[],
                };
                let plan = generate_sized(&request, &selection, SizingMode::Custom)?;
                assert_eq!(
                    (plan.tickets.len(), plan.cost),
                    (count, count as u64 * unit_cost),
                    "{game} {form:?}"
                );
                assert_eq!(plan.tickets.iter().collect::<BTreeSet<_>>().len(), count);
                let structure = plan.structure.unwrap();
                for (i, zone) in structure.zones.iter().enumerate() {
                    assert_eq!(
                        (zone.fixed.len(), zone.pool.len()),
                        (
                            selection.specs[i].fixed,
                            selection.specs[i].total - selection.specs[i].fixed
                        )
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn custom_banker_limits_leave_room_for_a_prize_in_one_line() -> anyhow::Result<()> {
        for (game, play, form, valid, invalid) in [
            (Game::Qlc, "standard", Form::Dantuo, "3:5", "4:5"),
            (Game::Dlt, "add", Form::DantuoBoth, "3:4,1:2", "4:4,1:2"),
            (Game::Kl8, "pick3", Form::Dantuo, "1:4", "2:4"),
            (Game::Kl8, "pick4", Form::Dantuo, "2:5", "3:5"),
            (Game::Kl8, "pick5", Form::Dantuo, "2:6", "3:6"),
            (Game::Kl8, "pick6", Form::Dantuo, "3:6", "4:6"),
            (Game::Kl8, "pick7", Form::Dantuo, "3:6", "4:6"),
            (Game::Kl8, "pick8", Form::Dantuo, "4:6", "5:6"),
            (Game::Kl8, "pick9", Form::Dantuo, "5:6", "6:6"),
            (Game::Kl8, "pick10", Form::Dantuo, "5:6", "6:6"),
        ] {
            let selected = prepare(game, play, form, valid)?;
            assert!(prepare(game, play, form, invalid).is_err(), "{game} {play}");
            assert_eq!(
                options(game, play, form)?.zones[0].fixed_max,
                selected.specs[0].fixed
            );
        }
        for (game, play, input) in [
            (Game::Fc3d, "direct", "1:3"),
            (Game::Fc3d, "group3", "2:5"),
            (Game::Fc3d, "group6", "1:3"),
            (Game::Pl3, "group3", "1:3"),
            (Game::Pl3, "group6", "2:5"),
            (Game::Kl8, "pick2", "1:12"),
        ] {
            assert!(prepare(game, play, Form::Dantuo, input).is_err());
            assert!(options(game, play, Form::Dantuo).is_err());
            assert!(budgets::list(game, play, Form::Dantuo)?.is_empty());
            assert!(manual::schema(game, play, Form::Dantuo).is_ok());
        }
        Ok(())
    }

    #[test]
    fn rejects_illegal_sizes_before_trying_to_expand() {
        assert!(prepare(Game::Ssq, "standard", Form::MultipleFront, "0:8,0:2").is_err());
        assert!(prepare(Game::Ssq, "standard", Form::Dantuo, "6:2,0:1").is_err());
        assert!(
            prepare(
                Game::Qxc,
                "standard",
                Form::MultipleBoth,
                "0:1,0:1,0:1,0:1,0:1,0:1,0:4"
            )
            .is_err()
        );
        assert!(
            prepare(Game::Ssq, "standard", Form::MultipleBoth, "0:33,0:16")
                .err()
                .unwrap()
                .to_string()
                .contains("1000")
        );
        assert!(prepare(Game::Pl3, "group3", Form::Dantuo, "1:1").is_err());
    }

    #[test]
    fn recommendation_cap_is_based_on_cost_including_dlt_addition() {
        let within = "0:10,0:10,0:5,0:1,0:1";
        let above = "0:10,0:10,0:6,0:1,0:1";
        assert!(prepare(Game::Pl5, "standard", Form::Multiple, within).is_ok());
        assert!(prepare(Game::Pl5, "standard", Form::Multiple, above).is_err());
        assert!(prepare(Game::Dlt, "add", Form::DantuoBoth, "3:11,1:6").is_ok());
        assert!(prepare(Game::Dlt, "add", Form::DantuoBoth, "3:12,1:6").is_err());
        assert!(prepare(Game::Dlt, "standard", Form::DantuoBoth, "3:12,1:6").is_ok());
        assert!(prepare(Game::Kl8, "pick7", Form::Dantuo, "2:12").is_err());
    }
}
