//! Read-only comparisons between complete plans. Older archives may include a split plan.
use super::budgets;
use crate::{
    domain::{Form, Money, NumberZone, Outcome, Plan, PlanResult, Ticket},
    games::Request,
};
use serde::Serialize;
use std::collections::BTreeSet;

pub fn previous(request: &Request<'_>, plan: &Plan) -> anyhow::Result<Option<Plan>> {
    if plan.form == Form::Single {
        return Ok(None);
    }
    budgets::list(request.game, request.play, plan.form)?
        .into_iter()
        .rev()
        .find(|b| b.option.cost < plan.cost)
        .map(|budget| budget.resolve(request)?.generate(request))
        .transpose()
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

// Computed on read for old archives as well. Never synthesize a frozen alternative.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Tier {
    cost: Money,
    count: usize,
    kept: usize,
    zones: Vec<NumberZone>,
    settlement: Option<LowerSettlement>,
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
