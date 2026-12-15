//! Compare adjacent independent budgets. Only pre-draw data can enter construction.
use super::{
    ZoneSpec, adaptive,
    budgets::{self, Budget},
    exact_shapes, layout,
};
use crate::{
    domain::{
        Form, Game, Money, NumberZone, Outcome, Plan, PlanResult, PoolEvidence, PoolPick,
        Retention, Role, StructureKind, Ticket, TicketStructure, Trace,
    },
    games::{
        Request,
        forms::{
            self,
            manual::{self, EntryNumbers},
        },
    },
};
use serde::Serialize;
use std::collections::BTreeSet;

pub fn previous(game: Game, play: &str, form: Form, cost: Money) -> anyhow::Result<Option<Budget>> {
    if form == Form::Single {
        return Ok(None);
    }
    Ok(budgets::list(game, play, form)?
        .into_iter()
        .rev()
        .find(|b| b.option.cost < cost))
}

pub fn adjacent<'a>(plans: &'a [Plan], high: &Plan) -> Option<&'a Plan> {
    high.structure.as_ref()?;
    plans
        .iter()
        .filter(|p| {
            p.play == high.play
                && p.role == high.role
                && p.form == high.form
                && p.cost < high.cost
                && p.structure.is_some()
        })
        .max_by_key(|p| p.cost)
}

fn difference<'a>(low: &'a Plan, high: &Plan) -> Vec<(usize, &'a Ticket)> {
    let tickets: BTreeSet<_> = high.tickets.iter().collect();
    low.tickets
        .iter()
        .enumerate()
        .filter(|(_, t)| !tickets.contains(*t))
        .collect()
}

pub fn attach(request: &Request<'_>, low: &Plan, high: &mut Plan) -> anyhow::Result<()> {
    if high.role != Role::Primary
        || low.role != high.role
        || low.play != high.play
        || low.form != high.form
        || low.cost >= high.cost
        || high.structure.is_none()
        || low.structure.is_none()
    {
        return Ok(());
    }
    let lower_count = low.tickets.len();
    let kept = lower_count - difference(low, high).len();
    let alternative = if kept == lower_count {
        None
    } else {
        build(request, low, high)?.map(Box::new)
    };
    high.retention = Some(Retention {
        lower_count,
        kept,
        alternative,
    });
    Ok(())
}

fn build(request: &Request<'_>, low: &Plan, high: &Plan) -> anyhow::Result<Option<Plan>> {
    let (Some(before), Some(after)) = (&low.structure, &high.structure) else {
        return Ok(None);
    };
    let game = request.game;
    let (options, template) = layout(game, &high.play, high.form)?;
    let mut shapes = exact_shapes(game, high.form, &options, &template, high.tickets.len());
    // A new mandatory number cannot occur in every original ticket. Count a repeated
    // group-three banker only once when checking the size of the number pool.
    shapes.retain(|shape| {
        shape.specs.iter().zip(&before.zones).all(|(spec, zone)| {
            let distinct = zone.fixed.iter().collect::<BTreeSet<_>>().len();
            spec.fixed <= zone.fixed.len()
                && spec.total - spec.fixed + adaptive::distinct_bankers(spec, shape.kind)
                    >= distinct + zone.pool.len()
        })
    });
    shapes.sort_by_key(|shape| {
        shape
            .specs
            .iter()
            .zip(&after.zones)
            .map(|(spec, z)| {
                spec.fixed.abs_diff(z.fixed.len())
                    + (spec.total - spec.fixed).abs_diff(z.pool.len())
            })
            .sum::<usize>()
    });
    if shapes.is_empty() {
        return Ok(None);
    }
    let reference = if game == Game::Kl8 {
        Some(forms::reference_plan(request)?)
    } else {
        None
    };
    let schema = manual::schema(game, &high.play, high.form)?;
    for shape in shapes {
        let mut structure = after.clone();
        let mut evidence = Vec::new();
        for (i, spec) in shape.specs.iter().enumerate() {
            let old = &before.zones[i];
            let new = &mut structure.zones[i];
            evidence.push(fill_zone(
                new,
                old,
                spec,
                shape.kind,
                &high.trace.pool_evidence[i],
                &low.trace.pool_evidence[i],
                reference.as_ref(),
            ));
        }
        let numbers = structure
            .zones
            .iter()
            .map(|z| EntryNumbers {
                fixed: z.fixed.clone(),
                pool: z.pool.clone(),
            })
            .collect();
        let tickets = schema.tickets(game, high.form, numbers)?;
        let set: BTreeSet<_> = tickets.iter().collect();
        if tickets.len() != high.tickets.len()
            || set.len() != tickets.len()
            || tickets.len() as Money * schema.unit_cost != high.cost
            || !low.tickets.iter().all(|t| set.contains(t))
        {
            continue;
        }
        return Ok(Some(retained_plan(
            high, low, game, structure, tickets, evidence,
        )));
    }
    Ok(None)
}

fn fill_zone(
    new: &mut NumberZone,
    old: &NumberZone,
    spec: &ZoneSpec,
    kind: StructureKind,
    candidates: &PoolEvidence,
    previous: &PoolEvidence,
    reference: Option<&Plan>,
) -> PoolEvidence {
    let mut ranked = Vec::new();
    let mut seen = BTreeSet::new();
    if let Some(plan) = reference {
        ranked.extend(adaptive::rank(plan, spec, kind).into_iter().map(|(n, _)| n));
    }
    ranked.extend(candidates.picks.iter().map(|p| p.number));
    ranked.extend(previous.picks.iter().map(|p| p.number));
    ranked.extend(&candidates.reference);
    ranked.extend(spec.min..=spec.max);
    ranked.retain(|&n| seen.insert(n));

    let mut fixed: Vec<_> = ranked
        .iter()
        .copied()
        .filter(|n| old.fixed.contains(n))
        .take(adaptive::distinct_bankers(spec, kind))
        .collect();
    if fixed.len() < spec.fixed && kind == StructureKind::Group3 {
        fixed.push(fixed[0]);
    }
    let mut pool: Vec<_> = ranked
        .iter()
        .copied()
        .filter(|n| !fixed.contains(n))
        .collect();
    pool.sort_by_key(|n| (!old.fixed.contains(n), !old.pool.contains(n)));
    pool.truncate(spec.total - spec.fixed);
    let picks = fixed
        .iter()
        .chain(&pool)
        .map(|&number| {
            let banker = fixed.contains(&number);
            let source = if banker {
                "保留低档胆码"
            } else if old.fixed.contains(&number) {
                "低档胆码转为拖码"
            } else if old.pool.contains(&number) {
                "保留低档号码"
            } else {
                "按本档候选顺序补入"
            };
            PoolPick {
                number,
                banker,
                source: source.into(),
            }
        })
        .collect();
    let mut order: Vec<_> = fixed.iter().chain(&pool).copied().collect();
    order.extend(
        ranked
            .into_iter()
            .filter(|n| !fixed.contains(n) && !pool.contains(n)),
    );
    order.dedup();
    let evidence = PoolEvidence {
        label: new.label.clone(),
        picks,
        reference: order,
        capped: vec![],
    };
    fixed.sort_unstable();
    pool.sort_unstable();
    new.fixed = fixed;
    new.pool = pool;
    new.take = spec.take;
    evidence
}

fn retained_plan(
    high: &Plan,
    low: &Plan,
    game: Game,
    structure: TicketStructure,
    tickets: Vec<Ticket>,
    evidence: Vec<PoolEvidence>,
) -> Plan {
    let changed = high
        .structure
        .as_ref()
        .unwrap()
        .zones
        .iter()
        .zip(&structure.zones)
        .any(|(a, b)| a.fixed.len() != b.fixed.len() || a.pool.len() != b.pool.len());
    let mut plan = high.clone();
    plan.name.push_str(" · 保留低档组合");
    plan.version.push_str("-retain-v1");
    plan.reasons = vec![
        format!(
            "完整保留相邻低档独立方案的 {} 注，再增加 {} 注，成本与本档独立方案相同。",
            low.tickets.len(),
            tickets.len() - low.tickets.len()
        ),
        if changed {
            "原规格无法完整保留，已在相同注数下调整各区个数。"
        } else {
            "沿用本档独立方案的各区个数。"
        }
        .into(),
    ];
    plan.trace = Trace {
        pool_evidence: evidence,
        selection_order: vec![
            "从同成本的合法规格中，优先选择各区个数与本档独立方案最接近的规格。".into(),
            if game == Game::Kl8 {
                "按 12 注参考票的出现频次降序排列，同频按首次出现顺序，再按号码升序。"
            } else {
                "按本档入选顺序、低档入选顺序和本档参考顺序去重，不足时按号码升序补齐。"
            }
            .into(),
            "如需胆码，只从低档胆码中选取。其余原胆码先转入拖码，再保留原号码池，最后补入新号。"
                .into(),
            "按票型重新展开，逐注核对低档组合、注数与成本。".into(),
        ],
        ..Trace::default()
    };
    plan.ticket_reasons = tickets
        .iter()
        .map(|t| {
            if low.tickets.contains(t) {
                "保留自相邻低档独立方案的原注。"
            } else {
                "按本档号码组展开得到的新增组合。"
            }
            .into()
        })
        .collect();
    plan.tickets = tickets;
    plan.structure = Some(structure);
    plan.retention = None;
    plan
}

// Computed on read for old archives as well. Never synthesize a frozen alternative.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier {
    cost: Money,
    count: usize,
    kept: usize,
    zones: Vec<NumberZone>,
    settlement: Option<LowerSettlement>,
}

#[derive(Serialize)]
struct LowerSettlement {
    prize: Option<Money>,
    lost: Vec<LostTicket>,
}

#[derive(Serialize)]
struct LostTicket {
    ticket: Ticket,
    outcome: Outcome,
}

pub fn compare(low: &Plan, high: &Plan, result: Option<&PlanResult>) -> Option<Tier> {
    let missing = difference(low, high);
    Some(Tier {
        cost: low.cost,
        count: low.tickets.len(),
        kept: low.tickets.len() - missing.len(),
        zones: low.structure.as_ref()?.zones.clone(),
        settlement: result.map(|r| LowerSettlement {
            prize: r.prize,
            lost: missing
                .into_iter()
                .filter_map(|(index, t)| {
                    let outcome = r.outcomes.get(index)?;
                    outcome.grade.as_ref()?;
                    Some(LostTicket {
                        ticket: t.clone(),
                        outcome: outcome.clone(),
                    })
                })
                .collect(),
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Draw, games};

    #[test]
    fn pick_ten_keeps_the_four_original_tickets_without_using_the_draw() -> anyhow::Result<()> {
        let game = Game::Kl8;
        let request = Request {
            game,
            issue: "2026334",
            play: "pick10",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: &[],
        };
        let budgets = budgets::list(game, request.play, Form::Dantuo)?;
        let generate = |i: usize| budgets[i].resolve(&request)?.generate(&request);
        let low = generate(0)?;
        let mut high = generate(1)?;
        let original = serde_json::to_value(&high)?;
        assert!(original.get("retention").is_none());
        attach(&request, &low, &mut high)?;
        let pair = high.retention.as_ref().unwrap();
        assert_eq!((pair.lower_count, pair.kept), (4, 0));
        let alt = pair.alternative.as_ref().unwrap();
        let zone = &alt.structure.as_ref().unwrap().zones[0];
        assert_eq!(zone.fixed, [38, 48, 66]);
        assert_eq!(zone.pool, [4, 6, 32, 53, 55, 57, 61, 76]);
        assert!(
            low.tickets
                .iter()
                .all(|ticket| alt.tickets.contains(ticket))
        );
        assert_eq!(alt.cost, 1600);
        let mut larger = generate(2)?;
        attach(&request, &high, &mut larger)?;
        assert_eq!(larger.tickets.len(), 16);
        assert!(larger.retention.unwrap().alternative.is_none());

        let mut draw = Draw {
            game,
            issue: request.issue.into(),
            date: "2026-12-14".parse()?,
            main: vec![
                4, 5, 6, 7, 12, 17, 29, 33, 37, 38, 41, 44, 61, 64, 65, 71, 74, 75, 76, 77,
            ],
            extra: vec![],
            special: None,
            prizes: Default::default(),
            source: "fixture".into(),
            pool: None,
        };
        let pending = games::settle(game, &high, &draw);
        assert_eq!(pending.prize, Some(0));
        assert_eq!(pending.retention.unwrap().alternative.unwrap().prize, None);
        draw.prizes.insert("x10z5".into(), 300);
        let first = games::settle(game, &low, &draw);
        let second = games::settle(game, &high, &draw);
        let changed = second.retention.unwrap().alternative.unwrap();
        assert_eq!(
            (first.prize, second.prize, changed.prize),
            (Some(900), Some(0), Some(1200))
        );
        let legacy: Plan = serde_json::from_value(original)?;
        let tier = compare(&low, &legacy, Some(&first)).unwrap();
        assert_eq!(tier.kept, 0);
        assert_eq!(tier.settlement.unwrap().lost.len(), 3);
        assert!(legacy.retention.is_none());
        assert!(
            compare(&low, alt, Some(&first))
                .unwrap()
                .settlement
                .unwrap()
                .lost
                .is_empty()
        );
        Ok(())
    }

    #[test]
    fn positional_tickets_can_change_shape_at_the_same_cost() -> anyhow::Result<()> {
        let request = Request {
            game: Game::Fc3d,
            issue: "2026333",
            play: "direct",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: &[],
        };
        let plan = |sizes| {
            let selection =
                super::super::prepare(request.game, request.play, Form::Multiple, sizes)?;
            forms::generate_sized(&request, &selection, forms::SizingMode::Budget)
        };
        let low = plan("0:2,0:5,0:1")?;
        let mut high = plan("0:2,0:2,0:4")?;
        attach(&request, &low, &mut high)?;
        let mut other = *high.retention.unwrap().alternative.unwrap();
        assert_eq!(other.cost, 3200);
        assert!(
            low.tickets
                .iter()
                .all(|ticket| other.tickets.contains(ticket))
        );
        attach(&request, &low, &mut other)?;
        let pair = other.retention.unwrap();
        assert_eq!((pair.kept, pair.lower_count), (10, 10));
        assert!(pair.alternative.is_none());
        Ok(())
    }
}
