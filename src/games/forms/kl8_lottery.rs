// KL8 compound rotation and drag ranking from lottery 3a71ec9, with
// separate banker selection for the lab. This path only chooses
// numbers. The lab still resolves the ticket shape before comparing roles.
mod bankers;
pub(super) use bankers::take_ranked;
mod scores;

use super::{Draw, ZoneSpec, manual};
use scores::{Stats, ranked};

pub const HISTORY: usize = 1030;
pub(super) const MIN_ROTATION: usize = 100;
const TRANSITIONS: usize = 360;
const ROTATION: &str = "compound-rotation-v1-20261012";

pub(super) struct Selection {
    pub order: Vec<(u8, String)>,
    pub capped: Vec<u8>,
    pub skipped_banker: Option<u8>,
    pub steps: Vec<String>,
}

// For each candidate, average its smoothed rate after each of the latest
// draw's numbers, then subtract its own rate over the same target draws.
fn transition(history: &[Draw]) -> Vec<u8> {
    let draws = &history[history.len().saturating_sub(TRANSITIONS + 1)..];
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
        order, capped: vec![], skipped_banker: None,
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

fn select_bankers(
    history: &[Draw],
    count: usize,
    steps: &mut Vec<String>,
    order: &mut Vec<(u8, String)>,
) -> Option<u8> {
    if let Some((numbers, window)) = bankers::select(history, count) {
        steps.push(format!("在验证期之前选定 {window} 期窗口，近 120 期的胆码全中表现通过筛选，采用该窗口的频次排序。"));
        order.extend(
            numbers
                .into_iter()
                .map(|n| (n, format!("{window} 期频次筛选"))),
        );
        return None;
    }

    let label = if history.len() < 2 {
        steps.push("不足两期开奖，暂按分段加权排名取胆。".into());
        "分段加权"
    } else {
        if count <= 2 {
            steps.push(if history.len() < bankers::MIN_HISTORY {
                "历史不足 240 期，暂不启用单胆或双胆频次筛选。".into()
            } else {
                "先从 240、120、60 期窗口中选出一个，再用后续 120 期检验胆码全中表现。频次候选未通过筛选，采用转移排名。".into()
            });
        }
        let pairs = (history.len() - 1).min(TRANSITIONS);
        steps.push(format!("查看最近 {pairs} 对相邻开奖。对上期的每个号码，统计它开出后下一期各候选号码的出现频率。平滑后取平均，减去候选自身的同期频率，按差值从高到低取胆。上期开出、连续开出均不另加分。"));
        "转移排名"
    };
    let ranked = bankers::ranked_bankers(history, count);
    if let Some(n) = ranked.skipped {
        steps.push(format!("本期初选与上期按相同规则重算的初选整组相同。跳过其中排名最低的上期开奖号 {n:02}，按原排名补足胆码。该号仍可入选拖码。"));
    }
    order.extend(
        ranked
            .picks
            .into_iter()
            .map(|(n, rank)| (n, format!("{label}第 {rank} 名"))),
    );
    ranked.skipped
}

pub(super) fn select(history: &[Draw], spec: ZoneSpec) -> Selection {
    let history = &history[history.len().saturating_sub(HISTORY)..];
    let stats = Stats::new(history);
    if spec.fixed == 0 && history.len() >= MIN_ROTATION {
        return rotation(history, &stats);
    }

    let mut steps = Vec::new();
    let mut skipped_banker = None;
    let mut order = Vec::with_capacity(80);
    let large = spec.fixed + spec.take >= 7;
    let (ranking, label) = if spec.fixed == 0 {
        steps.push("历史不足 100 期，暂用 lottery 普通复式的综合加权排名。".into());
        (stats.weighted(None), "综合加权")
    } else {
        skipped_banker = select_bankers(history, spec.fixed, &mut steps, &mut order);
        (stats.weighted(Some(large)), "拖码综合评分")
    };

    let latest = history.last().map_or(&[][..], |d| d.main.as_slice());
    let mut repeats = order.iter().filter(|(n, _)| latest.contains(n)).count();
    if spec.fixed > 0 {
        if spec.fixed == 1 {
            steps.push("单胆允许选取上期开奖号。".into());
        } else {
            let maximum = bankers::repeat_limit(spec.fixed);
            steps.push(format!(
                "{} 个胆码中最多 {maximum} 个来自上期开奖，初选有 {repeats} 个。超过上限的号码仍可参与拖码排序。",
                spec.fixed
            ));
        }
        steps.push("排除胆码后，按近 1–10、11–30、31–120 期分段加权，结合分区、遗漏、重号和邻号排序选拖码。".into());
    }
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
        skipped_banker,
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
    fn transition_bankers_and_weighted_drags_respect_the_joint_pool_limit() {
        let history = fixture();
        for (width, fixed, expected) in [
            (5, 2, vec![1, 14, 60, 62, 47, 8, 55, 34, 68]),
            (6, 1, vec![1, 60, 62, 47, 8, 55, 34, 68, 53, 42, 14]),
            (10, 2, vec![1, 14, 60, 62, 55, 53, 68, 47, 8, 42, 12, 66]),
            (
                10,
                5,
                vec![1, 14, 27, 40, 53, 60, 62, 55, 68, 47, 8, 42, 12, 66, 34],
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
                assert_eq!(selection.capped, [21, 75]);
            }
        }
    }

    #[test]
    fn fewer_than_two_draws_use_weighted_bankers_with_the_same_repeat_limit() {
        let history = fixture();
        for draws in [&history[..0], &history[..1]] {
            let out = select(draws, set("号码", Field::Main, 80, 5, 6, 2));
            let fixed = &out.order[..2];
            assert!(
                fixed
                    .iter()
                    .all(|(_, source)| source.starts_with("分段加权"))
            );
            if let Some(latest) = draws.last() {
                assert!(fixed.iter().any(|(n, _)| !latest.main.contains(n)));
            }
        }
    }

    #[test]
    fn transition_ranking_caps_repeats_before_selecting_drags() {
        let mut history = fixture();
        // End with four identical draws after rotating the other 60 numbers.
        // The latest 20 have positive lift and take the first 20 ranks.
        history.truncate(10);
        for (i, draw) in history.iter_mut().enumerate() {
            let first = if i < 6 { 21 + (i as u8 % 3) * 20 } else { 1 };
            draw.main = (first..first + 20).collect();
        }
        for (count, max) in [(1, 1), (2, 1), (3, 1), (4, 2), (5, 2)] {
            let picks = bankers::ranked_bankers(&history, count).picks;
            assert_eq!(picks.len(), count);
            assert_eq!(picks.iter().filter(|(n, _)| *n <= 20).count(), max);
        }
        let four = bankers::ranked_bankers(&history, 4);
        assert_eq!(four.skipped, Some(2));
        assert_eq!(four.picks, [(1, 1), (3, 3), (21, 21), (22, 22)]);
        let out = select(&history, set("号码", Field::Main, 80, 5, 9, 2));
        assert_eq!(out.order[0].0, 2);
        assert!(out.steps.iter().any(|s| s.contains("上期开奖号 01")));
        assert_eq!(out.order[1].0, 21);
        assert!(out.order[1].1.contains("第 21 名"));
        assert!(out.order[2..9].iter().any(|(n, _)| *n <= 20));
    }

    #[test]
    fn a_successful_screen_can_replace_one_or_two_but_never_more_bankers() {
        let mut history = fixture();
        // Inject frequent co-occurrence independent of the preceding draw.
        let mut state = 1_u64;
        let mut next = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as u32
        };
        for draw in &mut history {
            let mut main = if next() % 2 == 0 { vec![1, 2] } else { vec![] };
            while main.len() < 20 {
                let n = 3 + (next() % 78) as u8;
                if !main.contains(&n) {
                    main.push(n);
                }
            }
            main.sort_unstable();
            draw.main = main;
        }
        assert_eq!(bankers::select(&history[..239], 2), None);
        assert_eq!(bankers::select(&history, 1), Some((vec![1], 240)));
        assert_eq!(bankers::select(&history, 2), Some((vec![1, 2], 240)));
        assert_eq!(bankers::select(&history, 3), None);
    }
}
