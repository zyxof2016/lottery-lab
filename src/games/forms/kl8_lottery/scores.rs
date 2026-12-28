// KL8 branches of lottery/apps/api/src/predict.rs and predict/expert.rs.
// Keep the upstream order of floating point operations, including tie breaks.
use super::Draw;

pub(super) type Scores = [f64; 81];

pub(super) fn ranked(scores: &Scores) -> Vec<u8> {
    let mut numbers: Vec<_> = (1..=80).collect();
    numbers.sort_by(|&a, &b| {
        scores[b as usize]
            .total_cmp(&scores[a as usize])
            .then(a.cmp(&b))
    });
    numbers
}

pub(super) struct Stats<'a> {
    draws: &'a [Draw],
    hits: [[usize; 81]; 5],
    missing: [usize; 81],
    gap: Scores,
    pressure: [f64; 8],
}

impl<'a> Stats<'a> {
    pub fn new(draws: &'a [Draw]) -> Self {
        let mut hits = [[0; 81]; 5];
        let mut first = [0; 81];
        let mut last = [0; 81];
        let mut count = [0; 81];
        for (i, draw) in draws.iter().enumerate() {
            for &n in &draw.main {
                let n = n as usize;
                if count[n] == 0 {
                    first[n] = i;
                }
                last[n] = i + 1;
                count[n] += 1;
                if draws.len() - i > 120 {
                    continue;
                }
                for (row, window) in hits.iter_mut().zip([10, 20, 30, 60, 120]) {
                    if draws.len() - i <= window {
                        row[n] += 1;
                    }
                }
            }
        }
        let missing = last.map(|i| draws.len() - i);
        let gap = std::array::from_fn(|n| {
            if count[n] >= 2 {
                (last[n] - 1 - first[n]) as f64 / (count[n] - 1) as f64
            } else {
                4.0
            }
        });
        let expected = draws.len().min(30) as f64 * 2.5;
        let pressure = std::array::from_fn(|i| {
            let actual = hits[2][i * 10 + 1..=i * 10 + 10].iter().sum::<usize>();
            ((expected - actual as f64) / expected.sqrt().max(1.0)).clamp(-1.5, 1.5)
        });
        Self {
            draws,
            hits,
            missing,
            gap,
            pressure,
        }
    }

    fn neighbor(&self, n: usize) -> bool {
        self.draws
            .last()
            .is_some_and(|d| d.main.iter().any(|&m| n.abs_diff(m as usize) == 1))
    }

    fn expert(&self, n: usize, large: bool) -> f64 {
        if self.draws.is_empty() {
            return 0.0;
        }
        let ratio = self.missing[n] as f64 / self.gap[n];
        let sweet = if (0.5..=1.8).contains(&ratio) {
            4.0 * (1.0 - ((ratio - 1.15).abs() / 0.65).min(1.0))
        } else {
            0.0
        };
        let repeat = if self.missing[n] == 0 { 2.2 } else { 0.0 };
        let neighbor = if self.neighbor(n) { 1.8 } else { 0.0 };
        let tail = match (large, self.hits[0][n]) {
            (true, 0) => 2.0,
            (true, 4..) => -2.5,
            _ => 0.0,
        };
        self.pressure[(n - 1) / 10] * if large { 8.0 } else { 5.0 }
            + sweet
            + (repeat + neighbor)
            + tail
            - ((ratio - 2.2) * 6.0).clamp(0.0, 12.0)
    }

    fn tie(&self, n: usize) -> f64 {
        (n as f64 * 12.9898 + self.draws.len() as f64 * 78.233).sin() * 0.00001
    }

    // kl8-disjoint-frequency-v1. The optional expert layer uses different
    // bucket and tail weights for picks 7–10.
    pub fn weighted(&self, expert: Option<bool>) -> Vec<u8> {
        let mut scores = [0.0; 81];
        for (n, score) in scores.iter_mut().enumerate().skip(1) {
            let band = |near, far, hits: usize, weight| {
                let len = self.draws.len().min(far).saturating_sub(near);
                if len == 0 {
                    return 0.0;
                }
                let expected = len as f64 * 0.25;
                let z = (hits as f64 - expected) / (expected * 0.75).sqrt();
                z.clamp(-2.0, 2.0) / 2.0 * weight * if expert.is_some() { 0.95 } else { 1.0 }
            };
            *score = band(0, 10, self.hits[0][n], 15.0)
                + band(10, 30, self.hits[2][n] - self.hits[0][n], 25.0)
                + band(30, 120, self.hits[4][n] - self.hits[2][n], 60.0)
                + expert.map_or(0.0, |large| self.expert(n, large).clamp(-5.0, 5.0))
                + self.tie(n);
        }
        ranked(&scores)
    }

    pub fn hot_and_missing(&self) -> (Vec<u8>, Vec<u8>) {
        let mut hot = [0.0; 81];
        let mut missing = [0.0; 81];
        for n in 1..=80 {
            let bonus = self.expert(n, true) * 0.25;
            hot[n] = self.hits[1][n] as f64 + bonus;
            missing[n] = self.missing[n] as f64 + bonus;
        }
        (ranked(&hot), ranked(&missing))
    }

    pub fn modulo(&self) -> Vec<u8> {
        let mut scores = [0.0; 81];
        let Some(issue) = self.draws.last().and_then(|d| d.issue.parse::<i64>().ok()) else {
            return ranked(&scores);
        };
        let mut total = 0;
        for d in self.draws {
            if d.issue
                .parse::<i64>()
                .is_ok_and(|i| i % 7 == (issue + 1) % 7)
            {
                total += 1;
                for &n in &d.main {
                    scores[n as usize] += 1.0;
                }
            }
        }
        for (n, score) in scores.iter_mut().enumerate().skip(1) {
            *score = (*score + 1.0) / (total as f64 + 4.0) * 100.0 + self.hits[3][n] as f64 * 0.15;
        }
        ranked(&scores)
    }

    // Legacy "hn" score used for bankers only. Accumulate all 80 numbers
    // together so the exponential weights are computed once per window.
    pub fn legacy(&self, large: bool) -> Vec<u8> {
        let mut scores = [0.0; 81];
        for (window, factor) in [
            (5, 10.0),
            (10, 10.0),
            (20, 5.0),
            (30, 5.0),
            (60, 1.0),
            (120, 1.0),
        ] {
            let mut weights = [0.0; 81];
            let mut sum = 0.0;
            let draws = &self.draws[self.draws.len().saturating_sub(window)..];
            for (i, draw) in draws.iter().enumerate() {
                let weight = (-2.0 / window as f64 * (draws.len() - 1 - i) as f64).exp();
                sum += weight;
                for &n in &draw.main {
                    weights[n as usize] += weight;
                }
            }
            let expected = sum * 0.25;
            if expected > 0.1 {
                for n in 1..=80 {
                    scores[n] += (weights[n] - expected) / expected.sqrt() * factor;
                }
            }
        }
        for (n, score) in scores.iter_mut().enumerate().skip(1) {
            *score += match self.missing[n] {
                0 => 8.0,
                1 => 5.0,
                2 => 3.0,
                9.. => -6.5,
                _ => 0.0,
            };
            let hits = |k| {
                self.draws
                    .iter()
                    .rev()
                    .take(k)
                    .filter(|d| d.main.contains(&(n as u8)))
                    .count()
            };
            let mut trend = 0.0;
            if self.hits[0][n] == 0 && self.hits[2][n] > 0 {
                trend += 5.0;
            }
            if hits(3) == 3 {
                trend -= 3.0;
            }
            if self.draws.len() >= 5 && hits(5) == 2 {
                trend += 2.5;
            }
            *score += trend;
            if self.missing[n] == 0 {
                *score += 10.0;
            }
            if self.neighbor(n) {
                *score += 5.5;
            }
            *score += self.expert(n, large);
            *score += self.tie(n);
        }
        ranked(&scores)
    }
}
