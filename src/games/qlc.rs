use super::{Request, add_spread_diagnosis, baseline, overlap, uncovered};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};

fn number_mask(numbers: &[u8]) -> u32 {
    numbers
        .iter()
        .fold(0, |mask, &number| mask | (1 << (number - 1)))
}

pub fn generate(request: &Request<'_>) -> Plan {
    let numbers: Vec<_> = (1..=30).collect();
    if request.role == Role::Baseline {
        return baseline(request, |rng| Ticket::new(rng.sample(&numbers, 7), vec![]));
    }

    let mut rng = request.rng("three-bands");
    let challenger = request.role == Role::Challenger;
    let segments = [&numbers[..10], &numbers[10..20], &numbers[20..]];
    let mut occurrences = [0_usize; 31];
    let mut tickets: Vec<Ticket> = Vec::new();
    let mut explanations = Vec::new();
    let mut segment_samples = Vec::new();
    for index in 0..request.count {
        let mut counts = [2_usize; 3];
        counts[index % 3] = if challenger { 4 } else { 3 };
        if challenger {
            counts[(index + 2) % 3] = 1;
        }
        let mut sampled = Vec::new();
        let candidate = (0..240)
            .map(|_| {
                segments
                    .iter()
                    .zip(counts)
                    .flat_map(|(segment, count)| rng.sample(segment, count))
                    .collect::<Vec<_>>()
            })
            .filter(|values| !tickets.iter().any(|t| t.main == *values))
            .inspect(|values| sampled.push(number_mask(values)))
            .min_by_key(|numbers| {
                let repeated = numbers
                    .iter()
                    .map(|&n| occurrences[n as usize])
                    .sum::<usize>();
                let max_overlap = tickets
                    .iter()
                    .map(|ticket| overlap(&ticket.main, numbers))
                    .max()
                    .unwrap_or(0);
                (repeated, max_overlap)
            })
            .unwrap();
        segment_samples.push(sampled);

        let new = candidate
            .iter()
            .filter(|&&n| occurrences[n as usize] == 0)
            .count();
        let repeated = candidate
            .iter()
            .map(|&number| occurrences[number as usize])
            .sum::<usize>();
        let max_overlap = tickets
            .iter()
            .map(|ticket| overlap(&ticket.main, &candidate))
            .max()
            .unwrap_or(0);
        for &number in &candidate {
            occurrences[number as usize] += 1;
        }
        tickets.push(Ticket::new(candidate, vec![]));
        explanations.push(format!(
            "三个号码段分别取 {}、{}、{} 个，此前入选次数之和为 {repeated}，与任一已选注最多重叠 {max_overlap} 个，新覆盖 {new} 个号码。",
            counts[0], counts[1], counts[2]
        ));
    }
    let coverage = occurrences.iter().filter(|&&count| count > 0).count();
    request.plan(
        if challenger {
            "三区轮换对照"
        } else {
            "三区均衡覆盖"
        },
        if challenger {
            "bands-421-v1"
        } else {
            "bands-322-v1"
        },
        tickets,
        vec![
            format!(
                "将 01–30 分为三个十号段，每注采用 {} 的配额并轮换重点号码段。",
                if challenger { "4＋2＋1" } else { "3＋2＋2" }
            ),
            format!("优先选择在本组中使用较少的号码，实际覆盖 {coverage} 个号码。"),
        ],
        explanations,
        Trace {
            segment_samples,
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, draw: &Draw) -> Outcome {
    let base = overlap(&ticket.main, &draw.main);
    let special = usize::from(draw.special.is_some_and(|n| ticket.main.contains(&n)));
    let grade = match (base, special) {
        (7, _) => Some("一等奖"),
        (6, 1) => Some("二等奖"),
        (6, 0) => Some("三等奖"),
        (5, 1) => Some("四等奖"),
        (5, 0) => Some("五等奖"),
        (4, 1) => Some("六等奖"),
        (4, 0) => Some("七等奖"),
        _ => None,
    };
    Outcome::new(
        base,
        special,
        grade,
        grade.and_then(|name| amount(&draw.prizes, name)),
    )
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut results = uncovered(plan, draw, "基本号码未覆盖", |number| {
        format!("基本号码 {number:02} 在封存票组中出现 0 次。")
    });
    if plan.role != Role::Baseline {
        let quotas = |numbers: &[u8]| {
            let mut values = [0_usize; 3];
            for &number in numbers {
                values[usize::from((number - 1) / 10)] += 1;
            }
            values
        };
        let actual = quotas(&draw.main);
        if !plan
            .tickets
            .iter()
            .any(|ticket| quotas(&ticket.main) == actual)
        {
            results.push(Diagnosis::new(None, "分段配额不覆盖", format!(
                "7 个基本开奖号码在 01–10、11–20、21–30 三段分别落入 {}、{}、{} 个，票组没有采用这个分布的注。",
                actual[0], actual[1], actual[2]
            )));
        } else if !plan.trace.segment_samples.is_empty()
            && !plan.tickets.iter().any(|ticket| ticket.main == draw.main)
        {
            let target = number_mask(&draw.main);
            let reached = plan
                .trace
                .segment_samples
                .iter()
                .filter(|round| round.contains(&target))
                .count();
            let (stage, detail) = if reached == 0 {
                (
                    "配额内未抽到全中组合",
                    "实际的七个基本号符合票组用过的分段配额，但各轮抽样都没有抽到这组号码。"
                        .to_owned(),
                )
            } else {
                (
                    "全中候选未组票",
                    format!(
                        "有 {reached} 轮抽到全部七个基本号，最终按此前入选次数之和、最大重叠和抽样先后选了其他候选。"
                    ),
                )
            };
            results.push(Diagnosis::new(None, stage, detail));
        }
    }
    if let Some(special) = draw.special
        && !plan
            .tickets
            .iter()
            .any(|ticket| ticket.main.contains(&special))
    {
        results.push(Diagnosis::new(
            Some(special),
            "特别号码未覆盖",
            format!("特别号码 {special:02} 没有进入封存票组的任何一注。"),
        ));
    }
    add_spread_diagnosis(&mut results, plan, draw);
    results
}
