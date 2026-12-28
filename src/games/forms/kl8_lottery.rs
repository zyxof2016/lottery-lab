// KL8 recommendation defaults from lottery 3a71ec9. This path only chooses
// numbers. The lab still resolves the ticket shape before comparing roles.
mod bankers;
mod scores;

use super::{Draw, ZoneSpec, manual};
use scores::{Stats, ranked};

pub const HISTORY: usize = 1030;
pub(super) const MIN_ROTATION: usize = 100;
const ROTATION: &str = "compound-rotation-v1-20261012";

pub(super) struct Selection {
    pub order: Vec<(u8, String)>,
    pub capped: Vec<u8>,
    pub steps: Vec<String>,
}

fn transition(history: &[Draw]) -> Vec<u8> {
    let draws = &history[history.len().saturating_sub(361)..];
    let mut after = [0.0; 81];
    let mut targets = [0.0; 81];
    let mut joint = vec![[0.0; 81]; 81];
    for pair in draws.windows(2) {
        for &n in &pair[1].main {
            targets[n as usize] += 1.0;
        }
        for &m in &pair[0].main {
            after[m as usize] += 1.0;
            for &n in &pair[1].main {
                joint[m as usize][n as usize] += 1.0;
            }
        }
    }
    let latest = &draws.last().unwrap().main;
    let mut scores = [0.0; 81];
    for n in 1..=80 {
        let conditional = latest
            .iter()
            .map(|&m| (joint[m as usize][n] + 5.0) / (after[m as usize] + 20.0))
            .sum::<f64>()
            / latest.len() as f64;
        scores[n] = conditional - (targets[n] + 5.0) / ((draws.len() - 1) as f64 + 20.0);
    }
    ranked(&scores)
}

fn rotation(history: &[Draw], stats: &Stats<'_>) -> Selection {
    // All compound widths share the reference project's pick-10 rankings.
    let (hot, missing) = stats.hot_and_missing();
    let mut models = Vec::new();
    for (label, ranking) in [
        ("综合加权", stats.weighted(None)),
        ("彩种专家", stats.weighted(Some(true))),
        ("高频热号", hot),
        ("遗漏回补", missing),
        ("期号分桶", stats.modulo()),
        ("上期转移", transition(history)),
    ] {
        if !models.iter().any(|(_, prior)| *prior == ranking) {
            models.push((label, ranking));
        }
    }
    let salt = format!("{ROTATION}:kl8:{}:0", history.last().unwrap().issue);
    let hash = salt.bytes().fold(2166136261u32, |h, byte| {
        (h ^ u32::from(byte)).wrapping_mul(16777619)
    });
    let offset = hash as usize % models.len();
    models.rotate_left(offset);
    let mut seen = [false; 81];
    let mut order = Vec::with_capacity(80);
    for (i, (label, ranking)) in models.iter().cycle().take(80).enumerate() {
        let round = i / models.len() + 1;
        let (rank, &n) = ranking
            .iter()
            .enumerate()
            .find(|&(_, &n)| !seen[n as usize])
            .unwrap();
        seen[n as usize] = true;
        order.push((n, format!("第 {round} 轮 · {label}第 {} 名", rank + 1)));
    }
    Selection {
        order, capped: vec![],
        steps: vec![
            "按综合加权、彩种专家、高频热号、遗漏回补、期号分桶和上期转移分别给 80 个号码排序。完整排名相同的只保留第一份。".into(),
            format!("根据上期期号确定起点，本期从{}开始。每轮由 {} 个模型依次取排名最靠前的未选号码，取足本档为止。", models[0].0, models.len()),
        ],
    }
}

// Exact 97.5th percentile of the overlap with the latest 20 numbers.
fn repeat_limit(size: usize) -> usize {
    let total = manual::combinations(80, size);
    let mut cumulative = 0;
    for hits in size.saturating_sub(60)..=20.min(size) {
        cumulative += manual::combinations(20, hits) * manual::combinations(60, size - hits);
        if cumulative * 40 >= total * 39 {
            return hits;
        }
    }
    unreachable!()
}

pub(super) fn select(history: &[Draw], spec: ZoneSpec) -> Selection {
    let history = &history[history.len().saturating_sub(HISTORY)..];
    let stats = Stats::new(history);
    if spec.fixed == 0 && history.len() >= MIN_ROTATION {
        return rotation(history, &stats);
    }

    let mut steps = Vec::new();
    let mut order = Vec::with_capacity(80);
    let large = spec.fixed + spec.take >= 7;
    let (ranking, label) = if spec.fixed == 0 {
        steps.push("历史不足 100 期，暂用 lottery 普通复式的综合加权排名。".into());
        (stats.weighted(None), "综合加权")
    } else {
        if let Some((numbers, window)) = bankers::select(history, spec.fixed, large) {
            steps.push(format!("在验证期之前选定 {window} 期窗口，近 120 期的胆码全中表现通过筛选，采用该窗口的频次排序。"));
            order.extend(
                numbers
                    .into_iter()
                    .map(|n| (n, format!("{window} 期频次筛选"))),
            );
        } else {
            steps.push(if spec.fixed > 2 {
                "超过两胆，按 lottery 的多窗口加权排名依次取胆，不做单胆或双胆筛选。".into()
            } else if history.len() < bankers::MIN_HISTORY {
                "历史不足 240 期，按多窗口加权排名取胆。".into()
            } else {
                "先从 240、120、60 期窗口中选出一个，再用后续 120 期检验胆码全中表现。频次候选未通过筛选，保留多窗口加权排名。".into()
            });
            order.extend(
                stats
                    .legacy(large)
                    .into_iter()
                    .take(spec.fixed)
                    .enumerate()
                    .map(|(i, n)| (n, format!("多窗口加权第 {} 名", i + 1))),
            );
        }
        steps.push("排除胆码后，按近 1–10、11–30、31–120 期分段加权，结合分区、遗漏、重号和邻号排序选拖码。".into());
        (stats.weighted(Some(large)), "拖码综合评分")
    };

    let latest = history.last().map_or(&[][..], |d| d.main.as_slice());
    let mut repeats = order.iter().filter(|(n, _)| latest.contains(n)).count();
    let limit = repeat_limit(spec.total).max(repeats);
    steps.push(format!(
        "全池最多保留 {limit} 个上期号码，按随机重号分布的 97.5% 分位确定，已选胆码计入上限。"
    ));
    let mut deferred = Vec::new();
    for (i, n) in ranking.into_iter().enumerate() {
        if order[..spec.fixed].iter().any(|&(v, _)| v == n) {
            continue;
        }
        let item = (n, format!("{label}第 {} 名", i + 1));
        if order.len() < spec.total && latest.contains(&n) {
            if repeats >= limit {
                deferred.push(item);
                continue;
            }
            repeats += 1;
        }
        order.push(item);
    }
    let capped = deferred
        .iter()
        .skip(spec.total.saturating_sub(order.len()))
        .map(|&(n, _)| n)
        .collect();
    order.extend(deferred);
    Selection {
        order,
        capped,
        steps,
    }
}

#[cfg(test)]
pub(super) fn fixture() -> Vec<Draw> {
    (0..300)
        .map(|i: usize| {
            let mut main: Vec<_> = (0..20)
                .map(|k| 1 + ((i * i * 31 + i * 17 + 13 * k + 27) % 80) as u8)
                .collect();
            main.sort_unstable();
            Draw {
                game: crate::domain::Game::Kl8,
                issue: (2026000 + i).to_string(),
                date: "2026-01-01".parse().unwrap(),
                main,
                extra: vec![],
                special: None,
                prizes: Default::default(),
                source: "fixture".into(),
                pool: None,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::{Field, set};
    use super::*;

    // Golden orders from lottery 3a71ec9 for the same 300 synthetic draws.
    // Assert selection order as well as the set, since smaller tiers take a prefix.
    #[test]
    fn rotation_matches_lottery_for_every_pick_width() {
        let history = fixture();
        for width in 1..=10 {
            let selection = select(&history, set("号码", Field::Main, 80, width, width + 1, 0));
            let prefix: Vec<_> = selection.order.iter().take(12).map(|x| x.0).collect();
            assert_eq!(prefix, [1, 75, 60, 58, 59, 3, 14, 62, 55, 17, 5, 18]);
            assert!(selection.order[0].1.contains("上期转移"));
            assert!(selection.order[6].1.contains("第 2 轮"));
            assert!(selection.capped.is_empty());
        }
    }

    #[test]
    fn banker_and_drag_orders_match_lottery_including_repeat_limit() {
        let history = fixture();
        for (width, fixed, expected) in [
            (5, 2, vec![58, 17, 60, 62, 47, 55, 68, 53, 42]),
            (6, 1, vec![58, 60, 62, 47, 8, 55, 68, 53, 42, 14, 12]),
            (10, 2, vec![58, 17, 60, 62, 55, 53, 68, 47, 8, 14, 42, 12]),
            (
                10,
                5,
                vec![58, 17, 19, 43, 4, 60, 62, 55, 53, 68, 14, 42, 12, 66, 1],
            ),
        ] {
            let size = expected.len();
            let selection = select(&history, set("号码", Field::Main, 80, width, size, fixed));
            let selected: Vec<_> = selection.order[..size].iter().map(|x| x.0).collect();
            assert_eq!(selected, expected);
            assert!(
                selected
                    .iter()
                    .filter(|n| history.last().unwrap().main.contains(n))
                    .count()
                    <= repeat_limit(size)
            );
            if width == 5 {
                assert!(selection.capped.contains(&8));
            }
        }
    }

    #[test]
    fn a_successful_screen_can_replace_one_or_two_but_never_more_bankers() {
        let mut history = fixture();
        for (i, draw) in history.iter_mut().enumerate() {
            let low = 3 + (i % 3) as u8 * 20;
            draw.main = if i % 2 == 0 { vec![1, 2] } else { vec![] };
            draw.main.extend(low..low + 20 - draw.main.len() as u8);
        }
        assert_eq!(bankers::select(&history[..239], 2, false), None);
        assert_eq!(bankers::select(&history, 1, false), Some((vec![1], 240)));
        assert_eq!(bankers::select(&history, 2, false), Some((vec![1, 2], 240)));
        assert_eq!(bankers::select(&history, 3, false), None);
    }
}
