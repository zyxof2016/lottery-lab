//! Choose the voters on earlier draws, then score this issue's 33 red balls.
use super::{Draw, RECENT_DRAWS, RECENT_WEIGHT, WINDOW};
use crate::games::Random;
use std::cmp::Reverse;

pub(super) const LOOKBACK: usize = 90;
const EVALUATION: usize = 156;
pub(super) const MIN_HISTORY: usize = LOOKBACK + 30;
pub const HISTORY: usize = LOOKBACK + EVALUATION;
const VOTERS: usize = 5;
const POOL: usize = 30;
const MODELS: [&str; 7] = [
    "近期加权",
    "近30期频次",
    "近90期频次",
    "近10期频次",
    "遗漏",
    "上期共现",
    "上期转移",
];

type Ranking = [u8; 33];

pub(super) struct Consensus {
    pub votes: [usize; 34],
    pub scores: [usize; 34],
    pub note: String,
}

fn rankings(history: &[Draw], target: &str) -> [Ranking; MODELS.len()] {
    debug_assert_eq!(history.len(), LOOKBACK);
    let mut scores = [[0usize; 34]; MODELS.len()];
    scores[4].fill(LOOKBACK);
    let last = &history[LOOKBACK - 1].main;
    let mut previous_overlap = 0;
    for (i, draw) in history.iter().enumerate() {
        let age = LOOKBACK - 1 - i;
        let overlap = draw.main.iter().filter(|n| last.contains(n)).count();
        for &number in &draw.main {
            let n = usize::from(number);
            if age < WINDOW {
                scores[0][n] += if age < RECENT_DRAWS { RECENT_WEIGHT } else { 1 };
                scores[1][n] += 1;
            }
            scores[2][n] += 1;
            scores[3][n] += usize::from(age < 10);
            scores[4][n] = age;
            scores[5][n] += overlap - usize::from(last.contains(&number));
            scores[6][n] += previous_overlap;
        }
        previous_overlap = overlap;
    }
    // Same tie order in every model, including when replaying an earlier target.
    let mut rng = Random::new(&format!("ssq/red-consensus/v1/{target}"));
    let ties: [u64; 34] = std::array::from_fn(|_| rng.next());
    scores.map(|score| {
        let mut numbers: Ranking = std::array::from_fn(|i| (i + 1) as u8);
        numbers.sort_unstable_by_key(|&n| (Reverse(score[n as usize]), ties[n as usize]));
        numbers
    })
}

fn pool(order: &Ranking) -> u64 {
    order[..POOL].iter().fold(0, |mask, n| mask | (1u64 << n))
}

fn select(orders: &[Ranking; MODELS.len()], hits: [usize; MODELS.len()]) -> Vec<usize> {
    let mut priority: [_; MODELS.len()] = std::array::from_fn(|i| i);
    priority.sort_by_key(|&i| Reverse(hits[i]));
    let mut seen = Vec::new();
    priority
        .into_iter()
        .filter(|&i| {
            let mask = pool(&orders[i]);
            if seen.contains(&mask) {
                return false;
            }
            seen.push(mask);
            true
        })
        .take(VOTERS)
        .collect()
}

pub(super) fn rank(history: &[Draw], target: &str, shortlist: &[u8]) -> Consensus {
    let history = &history[history.len().saturating_sub(HISTORY)..];
    let mut hits = [0; MODELS.len()];
    for window in history.windows(LOOKBACK + 1) {
        let draw = &window[LOOKBACK];
        let winning = draw.main.iter().fold(0, |mask, n| mask | (1u64 << n));
        for (i, order) in rankings(&window[..LOOKBACK], &draw.issue)
            .iter()
            .enumerate()
        {
            hits[i] += usize::from(winning & pool(order) == winning);
        }
    }
    let orders = rankings(&history[history.len() - LOOKBACK..], target);
    let selected = select(&orders, hits);
    let mut votes = [0; 34];
    let mut scores = [0; 34];
    // One more vote beats the largest possible difference in rank points.
    let vote_points = 32 * selected.len() + 1;
    for &index in &selected {
        for (rank, &number) in orders[index].iter().enumerate() {
            let n = number as usize;
            let support = usize::from(rank < POOL);
            votes[n] += support;
            scores[n] += vote_points * support + 32 - rank;
        }
    }
    // Keep the frequency cut independent of the vote. A wide banker ticket
    // can still use the remaining numbers, in the same voting order.
    let priority = (vote_points + 32) * selected.len() + 1;
    for &n in shortlist {
        scores[n as usize] += priority;
    }
    let names = selected
        .iter()
        .map(|&i| format!("{} {} 期", MODELS[i], hits[i]))
        .collect::<Vec<_>>()
        .join("、");
    let common = votes.iter().filter(|&&v| v == selected.len()).count();
    let note = format!(
        "近 {} 期，各模型的 30 红池全包开奖红球的记录为{names}。本期入选的 {} 个池共有 {common} 个红球。频次前 24 名加 {priority} 分，每票计 {vote_points} 分。",
        history.len() - LOOKBACK,
        selected.len()
    );
    Consensus {
        votes,
        scores,
        note,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_pools_cast_only_one_vote_even_with_different_orders() {
        let mut orders: [Ranking; 7] = std::array::from_fn(|i| {
            let mut order = std::array::from_fn(|n| (n + 1) as u8);
            order.rotate_left(i);
            order
        });
        orders[2] = orders[0];
        orders[2][..POOL].reverse();
        assert_eq!(select(&orders, [8, 10, 9, 7, 7, 7, 6]), [1, 2, 3, 4, 5]);
    }
}
