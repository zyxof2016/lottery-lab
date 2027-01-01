// lottery's predict/bankers.rs, specialized to KL8. Tune on 60 draws,
// freeze the window, then test on a separate 120 draws.
use super::{Draw, scores::Stats, transition};

// A repeat is eligible for a single banker. For two or more bankers at
// most half can come from the latest draw, regardless of pool capacity.
pub(super) fn repeat_limit(count: usize) -> usize {
    (count / 2).max(1)
}

pub(super) struct RankedBankers {
    pub picks: Vec<(u8, usize)>,
    pub skipped: Option<u8>,
}

pub(in crate::games::forms) fn take_ranked(
    ranking: &[u8],
    latest: &[u8],
    count: usize,
    skip: Option<u8>,
) -> Vec<(u8, usize)> {
    let mut repeats = 0;
    ranking
        .iter()
        .enumerate()
        .filter_map(|(rank, &n)| {
            if Some(n) == skip {
                return None;
            }
            if latest.contains(&n) {
                if repeats >= repeat_limit(count) {
                    return None;
                }
                repeats += 1;
            }
            Some((n, rank + 1))
        })
        .take(count)
        .collect()
}

// Compute each transfer ranking once for all five prefixes. Only the shortlists
// are count-specific. The comparison never reads a previously frozen ticket.
pub(super) struct Ranks<'a> {
    latest: &'a [u8],
    current: Vec<u8>,
    prior: Option<(&'a [u8], Vec<u8>)>,
}

impl<'a> Ranks<'a> {
    pub(super) fn new(history: &'a [Draw]) -> Self {
        let current = if history.len() < 2 {
            Stats::new(history).weighted(None)
        } else {
            transition(history)
        };
        let latest = history.last().map_or(&[][..], |d| d.main.as_slice());
        let prior = (history.len() >= 3).then(|| {
            let prior = &history[..history.len() - 1];
            (prior.last().unwrap().main.as_slice(), transition(prior))
        });
        Self {
            current,
            latest,
            prior,
        }
    }

    pub(super) fn at(&self, count: usize, excluded: Option<u8>) -> RankedBankers {
        let mut picks = take_ranked(&self.current, self.latest, count, excluded);
        let mut skipped = excluded;
        if excluded.is_none()
            && let Some((previous_draw, prior)) = &self.prior
            && let Some(&(n, _)) = picks.iter().rev().find(|(n, _)| self.latest.contains(n))
        {
            let previous = take_ranked(prior, previous_draw, count, None);
            if picks
                .iter()
                .all(|(a, _)| previous.iter().any(|(b, _)| a == b))
            {
                skipped = Some(n);
                picks = take_ranked(&self.current, self.latest, count, skipped);
            }
        }
        RankedBankers { picks, skipped }
    }
}

pub(super) fn ranked_bankers(history: &[Draw], count: usize) -> RankedBankers {
    Ranks::new(history).at(count, None)
}

// The scores for a given issue are independent of the size of the ticket.
pub(super) fn lift(history: &[Draw]) -> [i32; 81] {
    let mut scores = [0; 81];
    let latest = &history.last().unwrap().main;
    let mut counts = [0; 81];
    let mut total = 0;
    // Enumerate adjacent draws only. Center the weights using the
    // same 89 target draws so a constant overlap gives a zero score.
    for pair in history.windows(2) {
        let weight = pair[0].main.iter().filter(|n| latest.contains(n)).count() as i32;
        total += weight;
        for &n in &pair[1].main {
            counts[n as usize] += 1;
            scores[n as usize] += weight;
        }
    }
    for (score, count) in scores.iter_mut().zip(counts) {
        *score = *score * (history.len() as i32 - 1) - total * count;
    }

    scores
}

const WINDOWS: [usize; 3] = [240, 120, 60];
const ALPHA: f64 = 0.05 / 24.0;
const VALIDATION: usize = 120;
const TUNING: usize = 60;
pub(super) const MIN_HISTORY: usize = 60 + TUNING + VALIDATION;

fn random_rate(count: usize) -> f64 {
    if count == 1 {
        0.25
    } else {
        20.0 * 19.0 / (80.0 * 79.0)
    }
}

// Rolling frequencies keep the 300 prefix evaluations per screen inexpensive.
struct Frequencies {
    singles: [usize; 81],
    pairs: Vec<[usize; 81]>,
}

impl Frequencies {
    fn update(&mut self, draw: &Draw, add: bool) {
        let change = |v: &mut usize| if add { *v += 1 } else { *v -= 1 };
        for (i, &a) in draw.main.iter().enumerate() {
            change(&mut self.singles[a as usize]);
            if !self.pairs.is_empty() {
                for &b in &draw.main[..i] {
                    change(&mut self.pairs[a.min(b) as usize][a.max(b) as usize]);
                }
            }
        }
    }

    fn best(&self, size: usize, latest: &[u8]) -> Vec<u8> {
        if self.pairs.is_empty() {
            let n = (1..=80)
                .min_by_key(|&n| std::cmp::Reverse(self.singles[n]))
                .unwrap();
            return vec![n as u8];
        }
        let denominator = size as f64 + 120.0;
        let marginal = self
            .singles
            .map(|v| (v as f64 + 120.0 * random_rate(1)) / denominator);
        // Joint posterior has a common prior and denominator for every pair.
        let mut best = (0, 0);
        let mut score = (0, 0.0);
        for a in 1..80 {
            for b in a + 1..=80 {
                let next = (self.pairs[a][b], marginal[a] + marginal[b]);
                // Apply the same two-banker constraint in tuning, validation and delivery.
                if next > score && !(latest.contains(&(a as u8)) && latest.contains(&(b as u8))) {
                    score = next;
                    best = (a as u8, b as u8);
                }
            }
        }
        vec![best.0, best.1]
    }
}

// Return the all-banker hits for the held-out suffix and a pick for the next issue.
fn trial(history: &[Draw], periods: usize, count: usize, window: usize) -> (Vec<bool>, Vec<u8>) {
    let mut freq = Frequencies {
        singles: [0; 81],
        pairs: if count == 2 {
            vec![[0; 81]; 81]
        } else {
            Vec::new()
        },
    };
    let start = history.len() - periods;
    for draw in &history[start.saturating_sub(window)..start] {
        freq.update(draw, true);
    }
    let mut hits = Vec::with_capacity(periods);
    for i in start..history.len() {
        let pick = freq.best(i.min(window), &history[i - 1].main);
        hits.push(pick.iter().all(|n| history[i].main.contains(n)));
        if i >= window {
            freq.update(&history[i - window], false);
        }
        freq.update(&history[i], true);
    }
    (
        hits,
        freq.best(history.len().min(window), &history.last().unwrap().main),
    )
}

fn select_window(training: &[Draw], count: usize) -> usize {
    let mut best = WINDOWS[0];
    let mut score = f64::NEG_INFINITY;
    for window in WINDOWS {
        let (hits, _) = trial(training, TUNING, count, window);
        let mut folds = [0.0_f64; 3];
        for (i, hit) in hits.into_iter().enumerate() {
            folds[i / 20] += f64::from(hit) / 20.0;
        }
        let mean = folds.iter().sum::<f64>() / 3.0;
        let sd = (folds.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / 3.0).sqrt();
        let next = mean - 0.5 * sd;
        if next > score + 1e-12 {
            best = window;
            score = next;
        }
    }
    best
}

fn tail(n: usize, hits: usize, p: f64) -> f64 {
    let mut mass = (1.0 - p).powi(n as i32);
    let mut sum = 0.0;
    for k in 0..=n {
        if k >= hits {
            sum += mass;
        }
        mass *= (n - k) as f64 / (k + 1) as f64 * p / (1.0 - p);
    }
    sum
}

pub(super) fn select(history: &[Draw], count: usize) -> Option<(Vec<u8>, usize)> {
    if count > 2 || history.len() < MIN_HISTORY {
        return None;
    }
    let start = history.len() - VALIDATION;
    let window = select_window(&history[..start], count);
    let (hits, next) = trial(history, VALIDATION, count, window);
    // Reject before computing the transition rankings when the random-rate
    // test alone already rules out promotion.
    if tail(
        VALIDATION,
        hits.iter().filter(|&&v| v).count(),
        random_rate(count),
    ) > ALPHA
    {
        return None;
    }
    let (mut wins, mut losses) = (0, 0);
    let mut blocks = [0; 3];
    for (offset, hit) in hits.into_iter().enumerate() {
        let i = start + offset;
        let old_hit = ranked_bankers(&history[..i], count)
            .picks
            .iter()
            .all(|(n, _)| history[i].main.contains(n));
        if hit && !old_hit {
            wins += 1;
            blocks[offset / 40] += 1;
        } else if !hit && old_hit {
            losses += 1;
            blocks[offset / 40] -= 1;
        }
    }
    (wins > losses
        && tail(wins + losses, wins, 0.5) <= ALPHA
        && blocks.iter().filter(|&&v| v > 0).count() >= 2)
        .then_some((next, window))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frequency_screen_skips_a_top_pair_when_both_are_repeats() {
        let mut freq = Frequencies {
            singles: [0; 81],
            pairs: vec![[0; 81]; 81],
        };
        freq.pairs[1][2] = 30;
        freq.pairs[2][3] = 25;
        assert_eq!(freq.best(60, &[1]), [1, 2]);
        assert_eq!(freq.best(60, &[1, 2]), [2, 3]);
    }
}
