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

pub fn previous(game: Game, play: &str, form: Form, cost: Money) -> anyhow::Result<Vec<Budget>> {
    if form == Form::Single {
        return Ok(Vec::new());
    }
    Ok(budgets::list(game, play, form)?
        .into_iter()
        .take_while(|b| b.option.cost < cost)
        .collect())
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
    let independent_kept = lower_count - difference(low, high).len();
    let version = format!("{}-grow-v2", high.version);
    let alternative = if independent_kept == lower_count {
        None
    } else {
        let combined = if low.base_count.is_none() {
            build(request, low, high)?
        } else {
            None
        };
        let combined = match combined {
            Some(plan) => plan,
            None => split(request, low, high)?,
        };
        Some(Box::new(std::mem::replace(high, combined)))
    };
    let unit = manual::schema(request.game, request.play, high.form)?.unit_cost;
    anyhow::ensure!(
        high.cost <= forms::MAX_RECOMMENDED_COST
            && high.cost == high.tickets.len() as Money * unit
            && high.tickets.iter().collect::<BTreeSet<_>>().len() == high.tickets.len()
            && difference(low, high).is_empty(),
        "加码方案未通过原注、去重或成本核验"
    );
    high.version = version;
    high.retention = Some(Retention {
        lower_count,
        kept: lower_count,
        independent_kept: Some(independent_kept),
        alternative,
    });
    Ok(())
}

// A single legal structure cannot always contain the previous tier. Keep its entire
// expansion, then alternate close and diverse candidates from the same play.
fn split(request: &Request<'_>, low: &Plan, high: &Plan) -> anyhow::Result<Plan> {
    let game = request.game;
    let mut plan = high.clone();
    plan.name.push_str(" · 原票加单式");
    plan.structure.clone_from(&low.structure);
    plan.base_count = Some(low.base_count.unwrap_or(low.tickets.len()));
    plan.tickets.clone_from(&low.tickets);
    plan.trace = Trace {
        selection_order: vec![
            "保留上一档全部原注。合并本档独立方案和同一玩法的 12 注主策略单式，剔除重复组合。"
                .into(),
            "交替选取与原注重合最多的组合、与已选注最大重合最少的组合。同分按候选顺序。".into(),
            "定位玩法按同一位置比较，其余玩法按区比较相同号码，重号按实际次数计算。".into(),
        ],
        ..Trace::default()
    };
    plan.ticket_reasons = vec!["沿用上一档原注。".into(); low.tickets.len()];
    let positional = game.positional() && !matches!(high.play.as_str(), "group3" | "group6");
    let overlap = |a: &Ticket, b: &Ticket| {
        let hits = |x: &[u8], y: &[u8]| {
            if positional {
                x.iter().zip(y).filter(|(p, q)| p == q).count()
            } else {
                x.iter()
                    .enumerate()
                    .filter(|&(i, n)| {
                        x[..i].iter().filter(|&v| v == n).count()
                            < y.iter().filter(|&v| v == n).count()
                    })
                    .count()
            }
        };
        hits(&a.main, &b.main) + hits(&a.extra, &b.extra)
    };
    let singles = crate::games::generate(&Request {
        count: adaptive::REFERENCE_TICKETS,
        ..*request
    })?;
    // KL8 pick N from N+1: removing each number once enumerates the whole pool.
    // Put unused lines first among ties to reinforce the existing group.
    let mut close = Vec::new();
    if game == Game::Kl8 {
        let pool: BTreeSet<_> = low
            .tickets
            .iter()
            .flat_map(|t| t.main.iter().copied())
            .collect();
        if pool.len() == low.tickets[0].main.len() + 1 {
            for skip in &pool {
                close.push(Ticket::new(
                    pool.iter().filter(|n| *n != skip).copied().collect(),
                    vec![],
                ));
            }
            plan.trace.selection_order.insert(
                1,
                "低档号码池比每注多一个号码，依次去掉一个号码得到的未选组合在同分时优先。".into(),
            );
        }
    }
    let mut seen: BTreeSet<_> = low.tickets.iter().collect();
    let mut candidates: Vec<_> = close
        .iter()
        .chain(&high.tickets)
        .chain(&singles.tickets)
        .filter(|t| seen.insert(*t))
        .map(|t| {
            let common = low
                .tickets
                .iter()
                .map(|old| overlap(t, old))
                .max()
                .unwrap_or(0);
            (t, common, common)
        })
        .collect();
    let added = high.tickets.len() - low.tickets.len();
    for i in 0..added {
        let near = i % 2 == 0;
        let index = (0..candidates.len())
            .min_by_key(|&j| {
                let (_, old, current) = candidates[j];
                if near { usize::MAX - old } else { current }
            })
            .ok_or_else(|| anyhow::anyhow!("缺少足够的不重复单式"))?;
        let (ticket, old, current) = candidates.remove(index);
        for (other, _, max) in &mut candidates {
            *max = (*max).max(overlap(ticket, other));
        }
        plan.tickets.push(ticket.clone());
        plan.ticket_reasons.push(if near {
            format!("新增单式，与原注最多重合 {old} 个，优先补充相近组合。")
        } else {
            format!("新增单式，与已选注最多重合 {current} 个，优先分散覆盖。")
        });
    }
    plan.reasons = vec![
        format!(
            "完整保留上一档 {} 注，另列 {added} 注不同的单式。",
            low.tickets.len()
        ),
        "本档分票列出。原号码组只覆盖基础部分，单式按清单逐注核对。".into(),
    ];
    Ok(plan)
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
    #[serde(skip_serializing_if = "Vec::is_empty")]
    added_indices: Vec<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    independent: Option<Box<Tier>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    lower_split: bool,
}

#[derive(Serialize)]
struct LowerSettlement {
    wins: usize,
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
        lower_split: low.base_count.is_some(),
        added_indices: if missing.is_empty() {
            difference(high, low).into_iter().map(|(i, _)| i).collect()
        } else {
            vec![]
        },
        independent: high
            .retention
            .as_ref()
            .filter(|pair| pair.independent_kept.is_some())
            .and_then(|pair| pair.alternative.as_ref())
            .and_then(|other| compare(low, other, result))
            .map(Box::new),
        settlement: result.map(|r| LowerSettlement {
            wins: r.wins,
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
        assert_eq!(
            (pair.lower_count, pair.kept, pair.independent_kept),
            (4, 4, Some(0))
        );
        let alt = &high;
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
        assert_eq!(larger.base_count, Some(8));
        assert!(larger.tickets.starts_with(&high.tickets));
        assert_eq!(larger.tickets.iter().collect::<BTreeSet<_>>().len(), 16);
        let change = compare(&high, &larger, None).unwrap();
        assert_eq!(change.added_indices, (8..16).collect::<Vec<_>>());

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
        assert_eq!(pending.prize, None);
        assert_eq!(
            pending.retention.unwrap().alternative.unwrap().prize,
            Some(0)
        );
        draw.prizes.insert("x10z5".into(), 300);
        let first = games::settle(game, &low, &draw);
        let second = games::settle(game, &high, &draw);
        let changed = second.retention.unwrap().alternative.unwrap();
        assert_eq!(
            (first.prize, second.prize, changed.prize),
            (Some(900), Some(1200), Some(0))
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
        let mut other = high;
        assert!(other.retention.take().unwrap().alternative.is_some());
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
