use super::{Request, baseline, digit_hits};
use crate::domain::{Diagnosis, Draw, Outcome, Plan, Role, Ticket, Trace, amount};

fn digits(value: u16) -> Vec<u8> {
    vec![
        (value / 100) as u8,
        (value / 10 % 10) as u8,
        (value % 10) as u8,
    ]
}

fn shape(digits: &[u8]) -> u32 {
    digits
        .iter()
        .fold(0_u16, |seen, &n| seen | (1 << n))
        .count_ones()
}

fn group_shape(play: &str) -> Option<u32> {
    match play {
        "group3" => Some(2),
        "group6" => Some(3),
        _ => None,
    }
}

fn code(digits: &[u8]) -> String {
    digits.iter().map(|&n| char::from(b'0' + n)).collect()
}

fn sum(digits: &[u8]) -> u8 {
    digits.iter().sum()
}

pub fn generate(request: &Request<'_>) -> Plan {
    let expected_shape = group_shape(request.play);
    let legal: Vec<_> = (0..1000)
        .map(digits)
        .filter(|numbers| {
            expected_shape.is_none_or(|expected| {
                shape(numbers) == expected && numbers.windows(2).all(|pair| pair[0] <= pair[1])
            })
        })
        .collect();

    if request.role == Role::Baseline {
        return baseline(request, |rng| {
            Ticket::new(legal[rng.index(legal.len())].clone(), vec![])
        });
    }

    let mut rng = request.rng("sum-spread");
    let recent: Vec<_> = request
        .history
        .iter()
        .rev()
        .filter(|draw| expected_shape.is_none_or(|expected| shape(&draw.main) == expected))
        .take(24)
        .collect();
    let mut observed_sums: Vec<_> = recent.iter().map(|draw| sum(&draw.main)).collect();
    observed_sums.sort_unstable();
    let median = observed_sums
        .get(observed_sums.len() / 2)
        .copied()
        .unwrap_or(13);
    let challenger = request.role == Role::Challenger;
    let mut ranked: Vec<_> = legal
        .into_iter()
        .map(|numbers| {
            let total = sum(&numbers);
            let span = numbers.iter().max().unwrap() - numbers.iter().min().unwrap();
            let tie = rng.next();
            (numbers, total, span, tie)
        })
        .collect();
    ranked.sort_by_key(|(_, sum, span, tie)| (sum.abs_diff(median), 9 - *span, *tie));

    let mut tickets = Vec::new();
    let mut reasons = Vec::new();
    let mut sum_uses = [0_usize; 28];
    for _ in 0..request.count {
        let (numbers, total, span, _) = ranked
            .iter()
            .filter(|(numbers, _, _, _)| {
                !tickets
                    .iter()
                    .any(|ticket: &Ticket| &ticket.main == numbers)
            })
            .min_by_key(|(_, sum, _, _)| {
                if challenger {
                    sum_uses[*sum as usize]
                } else {
                    0
                }
            })
            .unwrap();
        let explanation = if challenger {
            format!(
                "本注和值 {total} 在此前入选票组中出现 {} 次，优先补上较少出现的和值。",
                sum_uses[*total as usize]
            )
        } else {
            format!(
                "本注和值 {total} 与参考和值相差 {}，跨度 {span}。",
                total.abs_diff(median)
            )
        };
        sum_uses[*total as usize] += 1;
        reasons.push(explanation);
        tickets.push(Ticket::new(numbers.clone(), vec![]));
    }

    request.plan(
        if challenger {
            "和值分散"
        } else {
            "和值与跨度"
        },
        if challenger {
            "sum-spread-v1"
        } else {
            "sum-span-v1"
        },
        tickets,
        vec![
            format!(
                "参考和值 {median} 来自最近 {} 期符合本玩法的样本；无样本时使用 13。",
                recent.len()
            ),
            if challenger {
                "逐注优先补充出现次数较少的和值，按和值距离和跨度破同分。".into()
            } else {
                "优先选择和值接近参考值的候选，距离相同时优先较大的数字跨度。".into()
            },
        ],
        reasons,
        Trace {
            candidate_count: Some(ranked.len()),
            ranked_codes: ranked
                .iter()
                .map(|(numbers, _, _, _)| code(numbers))
                .collect(),
            ..Trace::default()
        },
    )
}

pub fn settle(ticket: &Ticket, play: &str, draw: &Draw) -> Outcome {
    let hits = if group_shape(play).is_some() {
        (0..=9)
            .map(|digit| {
                ticket
                    .main
                    .iter()
                    .filter(|&&n| n == digit)
                    .count()
                    .min(draw.main.iter().filter(|&&n| n == digit).count())
            })
            .sum()
    } else {
        digit_hits(&ticket.main, &draw.main)
    };
    let (grade, nominal) = match play {
        "group3" => ("组选3", 34_600),
        "group6" => ("组选6", 17_300),
        _ => ("直选", 104_000),
    };
    Outcome::new(
        hits,
        0,
        (hits == 3).then_some(grade),
        amount(&draw.prizes, grade).or(Some(nominal)),
    )
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut numbers = draw.main.clone();
    if let Some(expected) = group_shape(&plan.play) {
        if shape(&numbers) != expected {
            return vec![Diagnosis::new(
                None,
                "玩法形态不适用",
                format!("开奖结果 {} 不符合所选的组选形态。", code(&numbers)),
            )];
        }
        numbers.sort_unstable();
    }
    if plan.tickets.iter().any(|ticket| ticket.main == numbers) {
        return vec![];
    }
    let target = code(&numbers);
    let (stage, explanation) = if let Some(index) = plan
        .trace
        .ranked_codes
        .iter()
        .position(|value| value == &target)
    {
        let suffix = if plan.role == Role::Challenger {
            "实验策略还根据各和值的入选次数逐注调整。"
        } else {
            ""
        };
        (
            "未进入最终票组",
            format!(
                "组合 {target} 在和值与跨度的基础排序中为第 {}，没有进入实际票组。{suffix}",
                index + 1
            ),
        )
    } else {
        ("抽样未覆盖", format!("随机对照没有抽到组合 {target}。"))
    };
    vec![Diagnosis::new(None, stage, explanation)]
}
