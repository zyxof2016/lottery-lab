use super::{Request, baseline, digit_hits, position_diagnoses};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};
use std::{cmp::Reverse, collections::BTreeSet};

pub(super) const FRONT: &str = "front-coverage-sample-ties-v1";
pub(super) const LAST: &str = "last-spread-sample-ties-v1";

pub fn generate(request: &Request<'_>) -> Plan {
    let sample = |rng: &mut super::Random| {
        Ticket::new(
            (0..6).map(|_| rng.index(10) as u8).collect(),
            vec![rng.index(15) as u8],
        )
    };
    if request.role == Role::Baseline {
        return baseline(request, sample);
    }

    let mut rng = request.rng("last-position");
    let mut seen = BTreeSet::new();
    let candidates: Vec<_> = (0..480)
        .map(|_| sample(&mut rng))
        .filter(|ticket| seen.insert(ticket.clone()))
        .collect();
    let challenger = request.role == Role::Challenger;
    let mut end_uses = [0_usize; 15];
    let mut digit_uses = [[0_usize; 10]; 6];
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut reasons = Vec::new();
    while tickets.len() < request.count {
        let (ticket, _, new_positions, overlap) = candidates
            .iter()
            .filter(|ticket| !tickets.contains(ticket))
            .map(|ticket| {
                let new_positions = ticket
                    .main
                    .iter()
                    .enumerate()
                    .filter(|&(i, n)| digit_uses[i][*n as usize] == 0)
                    .count();
                let overlap = tickets
                    .iter()
                    .map(|old| digit_hits(&old.main, &ticket.main))
                    .max()
                    .unwrap_or(0);
                let used_end = end_uses[ticket.extra[0] as usize];
                let score = if challenger {
                    (new_positions, 6 - overlap, usize::MAX - used_end)
                } else {
                    (usize::MAX - used_end, 6 - overlap, new_positions)
                };
                (ticket, score, new_positions, overlap)
            })
            .min_by_key(|(_, score, _, _)| Reverse(*score))
            .unwrap();
        let end = ticket.extra[0];
        let uses = end_uses[end as usize];
        end_uses[end as usize] += 1;
        for (position, &digit) in ticket.main.iter().enumerate() {
            digit_uses[position][digit as usize] += 1;
        }
        reasons.push(format!("末位 {end} 此前使用 {uses} 次；前六位新增 {new_positions} 个位置与数字的搭配，与任一已选注最多有 {overlap} 位相同。"));
        tickets.push(ticket.clone());
    }
    request.plan(
        if challenger {
            "前位覆盖"
        } else {
            "末位分散"
        },
        if challenger { FRONT } else { LAST },
        tickets,
        vec![
            format!(
                "比较 {} 个合法候选，分别核对前六位的顺序和第七位 0–14 的范围。",
                candidates.len()
            ),
            if challenger {
                "优先增加前六位的位置与数字覆盖，再比较注间同位重叠和末位使用次数。".into()
            } else {
                "优先选择此前使用较少的末位，再降低前六位的同位重叠。".into()
            },
        ],
        reasons,
        Trace {
            candidate_count: Some(candidates.len()),
            sampled: candidates,
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, draw: &Draw) -> Outcome {
    let front = digit_hits(&ticket.main, &draw.main);
    let last = usize::from(ticket.extra == draw.extra);
    let grade = match (front, last) {
        (6, 1) => Some("一等奖"),
        (6, 0) => Some("二等奖"),
        (5, 1) => Some("三等奖"),
        (5, 0) | (4, 1) => Some("四等奖"),
        (4, 0) | (3, 1) => Some("五等奖"),
        (3, 0) | (0..=2, 1) => Some("六等奖"),
        _ => None,
    };
    Outcome::new(
        front,
        last,
        grade,
        grade.and_then(|name| amount(&draw.prizes, name)),
    )
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut results = position_diagnoses(plan, draw);
    let last = draw.extra[0];
    if !plan
        .tickets
        .iter()
        .any(|ticket| ticket.extra.contains(&last))
    {
        results.push(Diagnosis::new(
            Some(last),
            "末位未覆盖",
            format!(
                "开奖号码末位 {last} 在票组中出现 0 次。{}",
                super::evidence::sample_note(plan, last, true)
            ),
        ));
    } else if plan.tickets.iter().any(|ticket| ticket.main == draw.main)
        && !plan
            .tickets
            .iter()
            .any(|ticket| ticket.main == draw.main && ticket.extra == draw.extra)
    {
        results.push(Diagnosis::new(
            None,
            "前后位置分散",
            "前六位整组与末位在票组中分别命中，分布于不同注。",
        ));
    }
    results
}
