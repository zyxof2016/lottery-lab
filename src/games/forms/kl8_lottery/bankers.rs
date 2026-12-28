// lottery's predict/bankers.rs, specialized to KL8. Tune on 60 draws,
// freeze the window, then test on a separate 120 draws.
use super::{Draw, scores::Stats};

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

    fn best(&self, size: usize) -> Vec<u8> {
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
                if next > score {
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
        let pick = freq.best(i.min(window));
        hits.push(pick.iter().all(|n| history[i].main.contains(n)));
        if i >= window {
            freq.update(&history[i - window], false);
        }
        freq.update(&history[i], true);
    }
    (hits, freq.best(history.len().min(window)))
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

pub(super) fn select(history: &[Draw], count: usize, large: bool) -> Option<(Vec<u8>, usize)> {
    if count > 2 || history.len() < MIN_HISTORY {
        return None;
    }
    let start = history.len() - VALIDATION;
    let window = select_window(&history[..start], count);
    let (hits, next) = trial(history, VALIDATION, count, window);
    // Reject before computing the legacy scores when the random-rate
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
        let legacy = Stats::new(&history[..i]).legacy(large);
        let old_hit = legacy[..count].iter().all(|n| history[i].main.contains(n));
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
