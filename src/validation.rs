use crate::{
    domain::{Draw, PlanResult, Role},
    games::{self, Request, forms::sizing::budgets::ResolvedBudget},
};
use serde::Serialize;

const RANDOM_RUNS: u8 = 16;

pub fn observe(
    request: &Request<'_>,
    budget: &ResolvedBudget<'_>,
    draw: &Draw,
    results: &[PlanResult; 3],
) -> anyhow::Result<ReplayPoint> {
    let [primary, challenger, baseline] = results;
    let cost = baseline.cost;
    anyhow::ensure!(
        primary.cost == cost && challenger.cost == cost,
        "策略成本不一致"
    );

    let mut random_wins = u8::from(baseline.wins > 0);
    let mut random_break_evens = u8::from(baseline.prize.is_some_and(|prize| prize >= cost));
    let mut random_prize = baseline.prize.map(u128::from);
    for sample in 1..RANDOM_RUNS {
        let plan = budget.generate(&Request { sample, ..*request })?;
        anyhow::ensure!(plan.cost == cost, "随机对照成本不一致");
        let mut won = false;
        let prize: Option<u128> = plan
            .tickets
            .iter()
            .map(|ticket| {
                let outcome = games::settle_ticket(draw.game, &plan.play, ticket, draw);
                won |= outcome.grade.is_some();
                outcome.prize.map(u128::from)
            })
            .fold(Some(0), |total, amount| {
                total.zip(amount).map(|(a, b)| a + b)
            });
        random_wins += u8::from(won);
        random_break_evens += u8::from(prize.is_some_and(|prize| prize >= u128::from(cost)));
        random_prize = random_prize.zip(prize).map(|(a, b)| a + b);
    }
    // Stakes match within each issue, so the paired prize difference is also the net difference.
    let payout = random_prize.zip(primary.prize.zip(challenger.prize)).map(
        |(total, (primary, challenger))| {
            let random = total as f64 / f64::from(RANDOM_RUNS);
            Payout {
                net_deltas: [primary as f64 - random, challenger as f64 - random],
                break_even: [primary >= cost, challenger >= cost],
                random_break_even_rate: f64::from(random_break_evens) / f64::from(RANDOM_RUNS),
            }
        },
    );
    Ok(ReplayPoint {
        issue: draw.issue.clone(),
        random_win_rate: f64::from(random_wins) / f64::from(RANDOM_RUNS),
        wins: [primary.wins > 0, challenger.wins > 0],
        payout,
    })
}

pub struct ReplayPoint {
    issue: String,
    random_win_rate: f64,
    wins: [bool; 2],
    payout: Option<Payout>,
}

struct Payout {
    net_deltas: [f64; 2],
    break_even: [bool; 2],
    random_break_even_rate: f64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayValidation {
    random_runs: u8,
    overall: Segment,
    earlier: Option<Segment>,
    later: Option<Segment>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    issues: usize,
    first_issue: String,
    last_issue: String,
    payout_issues: usize,
    random_win_rate: f64,
    random_break_even_rate: Option<f64>,
    strategies: [Strategy; 2],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Strategy {
    role: Role,
    win_rate: f64,
    win_rate_delta: f64,
    break_even_rate: Option<f64>,
    break_even_rate_delta: Option<f64>,
    mean_net_delta: Option<f64>,
    net_delta_without_largest: Option<f64>,
    largest_impact: Option<Impact>,
}

#[derive(Serialize)]
struct Impact {
    issue: String,
    delta: f64,
}

pub fn summarize(points: &[ReplayPoint]) -> Option<ReplayValidation> {
    let overall = segment(points)?;
    let (earlier, later) = points.split_at(points.len() / 2);
    Some(ReplayValidation {
        random_runs: RANDOM_RUNS,
        overall,
        earlier: segment(earlier),
        later: if earlier.is_empty() {
            None
        } else {
            segment(later)
        },
    })
}

fn segment(points: &[ReplayPoint]) -> Option<Segment> {
    let first_issue = points.first()?.issue.clone();
    let last_issue = points.last()?.issue.clone();
    let issues = points.len();
    let random_win_rate = 100.0
        * points
            .iter()
            .map(|point| point.random_win_rate)
            .sum::<f64>()
        / issues as f64;
    let payouts = points.iter().filter_map(|point| point.payout.as_ref());
    let payout_issues = payouts.clone().count();
    let random_break_even_rate = (payout_issues > 0).then(|| {
        100.0
            * payouts
                .clone()
                .map(|point| point.random_break_even_rate)
                .sum::<f64>()
            / payout_issues as f64
    });
    let strategies = [Role::Primary, Role::Challenger].map(|role| {
        let index = usize::from(role == Role::Challenger);
        let win_rate =
            100.0 * points.iter().filter(|point| point.wins[index]).count() as f64 / issues as f64;
        let break_even_rate = (payout_issues > 0).then(|| {
            100.0
                * payouts
                    .clone()
                    .filter(|point| point.break_even[index])
                    .count() as f64
                / payout_issues as f64
        });
        let deltas = points.iter().filter_map(|point| {
            point
                .payout
                .as_ref()
                .map(|payout| (point.issue.as_str(), payout.net_deltas[index]))
        });
        let total: f64 = deltas.clone().map(|(_, delta)| delta).sum();
        let largest_impact = deltas
            .filter(|(_, delta)| *delta != 0.0)
            .max_by(|(_, a), (_, b)| a.abs().total_cmp(&b.abs()))
            .map(|(issue, delta)| Impact {
                issue: issue.into(),
                delta,
            });
        let net_delta_without_largest = largest_impact.as_ref().and_then(|impact| {
            (payout_issues > 1).then(|| (total - impact.delta) / (payout_issues - 1) as f64)
        });
        Strategy {
            role,
            win_rate,
            win_rate_delta: win_rate - random_win_rate,
            break_even_rate,
            break_even_rate_delta: break_even_rate
                .zip(random_break_even_rate)
                .map(|(actual, random)| actual - random),
            mean_net_delta: (payout_issues > 0).then(|| total / payout_issues as f64),
            net_delta_without_largest,
            largest_impact,
        }
    });
    Some(Segment {
        issues,
        first_issue,
        last_issue,
        payout_issues,
        random_win_rate,
        random_break_even_rate,
        strategies,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_chronologically_and_counts_pending_wins_without_counting_pending_prizes() {
        let points = [
            ("1", 0.25, [true, false], Some([900.0, 0.0])),
            ("2", 0.50, [false, true], Some([-100.0, 100.0])),
            ("3", 0.00, [true, false], None),
            ("4", 0.75, [false, true], Some([-200.0, 200.0])),
        ]
        .map(|(issue, random_win_rate, wins, net_deltas)| ReplayPoint {
            issue: issue.into(),
            random_win_rate,
            wins,
            payout: net_deltas.map(|net_deltas| Payout {
                net_deltas,
                break_even: [issue == "1", false],
                random_break_even_rate: 0.25,
            }),
        });
        let summary = summarize(&points).unwrap();
        let primary = &summary.overall.strategies[0];
        assert_eq!(summary.earlier.unwrap().last_issue, "2");
        let later = summary.later.unwrap();
        assert_eq!(later.first_issue, "3");
        assert_eq!(later.payout_issues, 1);
        assert_eq!(later.strategies[0].mean_net_delta, Some(-200.0));
        assert_eq!(later.strategies[0].net_delta_without_largest, None);
        assert_eq!(summary.overall.random_win_rate, 37.5);
        assert_eq!(summary.overall.random_break_even_rate, Some(25.0));
        assert_eq!(primary.break_even_rate, Some(100.0 / 3.0));
        assert_eq!(primary.break_even_rate_delta, Some(100.0 / 3.0 - 25.0));
        assert_eq!(primary.win_rate_delta, 12.5);
        assert_eq!(primary.mean_net_delta, Some(200.0));
        assert_eq!(primary.net_delta_without_largest, Some(-150.0));
        assert_eq!(primary.largest_impact.as_ref().unwrap().issue, "1");
    }
}
