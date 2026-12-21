use super::{Request, add_spread_diagnosis, baseline, combinations, overlap, uncovered};
use crate::domain::{Diagnosis, Draw, Game, Outcome, Plan, Role, Ticket, Trace, amount};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashSet},
};

pub(super) const OVERLAP: &str = "overlap-sample-ties-v1";
pub(super) const OVERLAP_ADD: &str = "overlap-add-sample-ties-v1";
pub(super) const JOINT: &str = "joint-sample-ties-v1";
pub(super) const JOINT_ADD: &str = "joint-add-sample-ties-v1";

pub fn generate(request: &Request<'_>) -> Plan {
    let front: Vec<_> = (1..=35).collect();
    let back: Vec<_> = (1..=12).collect();
    let added = request.play == "add";
    if request.role == Role::Baseline {
        let mut plan = baseline(request, |rng| {
            Ticket::new(rng.sample(&front, 5), rng.sample(&back, 2))
        });
        if added {
            plan.version = "dlt-uniform-v2".into();
        }
        return plan;
    }

    let mut rng = request.rng("joint-zones");
    let mut seen = BTreeSet::new();
    let candidates: Vec<_> = (0..512)
        .map(|_| Ticket::new(rng.sample(&front, 5), rng.sample(&back, 2)))
        .filter(|ticket| seen.insert(ticket.clone()))
        .collect();
    let challenger = request.role == Role::Challenger;
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut reasons = Vec::new();
    let mut combinations_seen = HashSet::new();
    let mut pairings_seen = HashSet::new();

    while tickets.len() < request.count {
        let (candidate, _, new_pairs, new_pairings, worst_overlap) = candidates
            .iter()
            .filter(|ticket| !tickets.contains(ticket))
            .map(|ticket| {
                let new_pairs = combinations(&ticket.main, 2)
                    .iter()
                    .filter(|pair| !combinations_seen.contains(*pair))
                    .count();
                let new_pairings = ticket
                    .main
                    .iter()
                    .flat_map(|a| ticket.extra.iter().map(move |b| (*a, *b)))
                    .filter(|pair| !pairings_seen.contains(pair))
                    .count();
                let worst_overlap = tickets
                    .iter()
                    .map(|other| {
                        overlap(&ticket.main, &other.main) + overlap(&ticket.extra, &other.extra)
                    })
                    .max()
                    .unwrap_or(0);
                let score = if challenger {
                    (new_pairings, new_pairs, 7 - worst_overlap)
                } else {
                    (7 - worst_overlap, new_pairs, new_pairings)
                };
                (ticket, score, new_pairs, new_pairings, worst_overlap)
            })
            .min_by_key(|(_, score, _, _, _)| Reverse(*score))
            .unwrap();
        combinations_seen.extend(combinations(&candidate.main, 2));
        pairings_seen.extend(
            candidate
                .main
                .iter()
                .flat_map(|a| candidate.extra.iter().map(move |b| (*a, *b))),
        );
        tickets.push(candidate.clone());
        reasons.push(format!(
            "入选前与任一已选注最多重叠 {worst_overlap} 个号码，新增 {new_pairs} 对前区号码和 {new_pairings} 对前后区搭配。"
        ));
    }

    let size = candidates.len();
    request.plan(
        if challenger {
            "双区搭配扩展"
        } else {
            "双区低重叠"
        },
        match (challenger, added) {
            (true, true) => JOINT_ADD,
            (true, false) => JOINT,
            (false, true) => OVERLAP_ADD,
            (false, false) => OVERLAP,
        },
        tickets,
        vec![
            format!("从 {size} 个合法的 5＋2 候选中逐注选择，同时评估前区和后区。"),
            if challenger {
                "优先增加此前未覆盖的前后区搭配。".into()
            } else {
                "优先降低与已选注的最大重叠，再比较新增号码搭配。".into()
            },
        ],
        reasons,
        Trace {
            candidate_count: Some(size),
            sampled: candidates,
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, play: &str, draw: &Draw) -> Outcome {
    let front = overlap(&ticket.main, &draw.main);
    let back = overlap(&ticket.extra, &draw.extra);
    let grade = if Game::Dlt.version(&draw.issue) == "dlt-26014" {
        match (front, back) {
            (5, 2) => Some("一等奖"),
            (5, 1) => Some("二等奖"),
            (5, 0) | (4, 2) => Some("三等奖"),
            (4, 1) => Some("四等奖"),
            (4, 0) | (3, 2) => Some("五等奖"),
            (3, 1) | (2, 2) => Some("六等奖"),
            (3, 0) | (2, 1) | (1, 2) | (0, 2) => Some("七等奖"),
            _ => None,
        }
    } else {
        match (front, back) {
            (5, 2) => Some("一等奖"),
            (5, 1) => Some("二等奖"),
            (5, 0) => Some("三等奖"),
            (4, 2) => Some("四等奖"),
            (4, 1) => Some("五等奖"),
            (3, 2) => Some("六等奖"),
            (4, 0) => Some("七等奖"),
            (3, 1) | (2, 2) => Some("八等奖"),
            (3, 0) | (2, 1) | (1, 2) | (0, 2) => Some("九等奖"),
            _ => None,
        }
    };
    let prize = grade.and_then(|value| {
        let base = amount(&draw.prizes, value)?;
        if play == "add" && matches!(value, "一等奖" | "二等奖") {
            return base.checked_add(amount(&draw.prizes, &format!("{value}(追加)"))?);
        }
        Some(base)
    });
    Outcome::new(front, back, grade, prize)
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut diagnoses = uncovered(plan, draw, "前区未覆盖", |number| {
        format!(
            "前区 {number:02} 在票组中出现 0 次。{}",
            super::evidence::sample_note(plan, number, false)
        )
    });
    for &number in &draw.extra {
        if !plan
            .tickets
            .iter()
            .any(|ticket| ticket.extra.contains(&number))
        {
            diagnoses.push(Diagnosis::new(
                Some(number),
                "后区未覆盖",
                format!(
                    "后区 {number:02} 在票组中出现 0 次。{}",
                    super::evidence::sample_note(plan, number, true)
                ),
            ));
        }
    }
    add_spread_diagnosis(&mut diagnoses, plan, draw);
    diagnoses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::games::forms;

    #[test]
    fn added_play_keeps_ticket_numbers_for_every_form_and_strategy() -> anyhow::Result<()> {
        for (form, _) in forms::options(Game::Dlt, "add") {
            for role in Role::ALL {
                let request = Request {
                    game: Game::Dlt,
                    issue: "26138",
                    play: "standard",
                    count: 8,
                    role,
                    sample: 0,
                    history: &[],
                };
                let basic = forms::generate_form(&request, form)?;
                let added = forms::generate_form(
                    &Request {
                        play: "add",
                        ..request
                    },
                    form,
                )?;
                assert_eq!(basic.tickets, added.tickets);
                assert_eq!(
                    serde_json::to_value(&basic.structure)?,
                    serde_json::to_value(&added.structure)?
                );
                assert_eq!(basic.cost * 3, added.cost * 2);
                assert_ne!(basic.version, added.version);
            }
        }
        Ok(())
    }
}
