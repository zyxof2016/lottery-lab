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

const BANKERS: usize = 5;
const CANDIDATES: usize = 11;
const SHORT_WINDOW: usize = 90;

// One consistent order for pick 3 through pick 10. Each new position keeps
// all previous positions, including when a repeat becomes eligible later.
fn banker_prefix(
    history: &[Draw],
    weighted: &[u8],
    steps: &mut Vec<String>,
) -> (Vec<(u8, String)>, Option<u8>) {
    let latest = history.last().map_or(&[][..], |d| d.main.as_slice());
    let ranks = bankers::Ranks::new(history);
    let lift = (history.len() >= SHORT_WINDOW)
        .then(|| bankers::lift(&history[history.len() - SHORT_WINDOW..]));
    let mut prefix: Vec<(u8, String)> = Vec::with_capacity(80);
    let mut excluded = None;
    let label = if history.len() < 2 {
        "分段加权"
    } else {
        "转移排名"
    };
    steps.push("选三至选十共用同一期的号码顺序。先逐个确定前五位，选几胆就取前几位，其后依次作拖码。加胆时保留已有胆码。".into());
    if history.len() >= 2 {
        let pairs = (history.len() - 1).min(TRANSITIONS);
        steps.push(format!("参考最近 {pairs} 对相邻开奖，对上期各号码的后续出现频率做平滑，取平均后减去候选自身的同期频率。单胆和双胆可用通过验证的频次结果，双胆必须包含第一胆。"));
    } else {
        steps.push("不足两期开奖，按分段加权顺序补足胆码。".into());
    }
    for count in 1..=BANKERS {
        let repeats = prefix.iter().filter(|(n, _)| latest.contains(n)).count();
        let allowed = |n: &u8| {
            !prefix.iter().any(|(v, _)| n == v)
                && (!latest.contains(n) || repeats < bankers::repeat_limit(count))
        };
        if let Some((numbers, window)) = bankers::select(history, count)
            && prefix.iter().all(|(n, _)| numbers.contains(n))
            && let Some(&n) = numbers.iter().find(|n| Some(**n) != excluded && allowed(n))
        {
            prefix.push((n, format!("{window} 期频次筛选")));
            steps.push(format!(
                "第 {count} 胆采用通过最近 120 期验证的 {window} 期频次候选。"
            ));
            continue;
        }
        let ranked = ranks.at(count, excluded);
        if let Some(n) = ranked.skipped
            && excluded.is_none()
            && !prefix.iter().any(|item| item.0 == n)
        {
            excluded = Some(n);
            steps.push(format!(
                "初选与上期相同，跳过未锁定的上期开奖号 {n:02}，该号仍可作拖码。"
            ));
        }
        let mut candidates: Vec<_> = ranked
            .picks
            .into_iter()
            .map(|(n, i)| (n, format!("{label}第 {i} 名")))
            .collect();
        if count >= 3
            && let Some(scores) = lift.as_ref()
        {
            // Use the same reference size as the minimum pick-10 pool at
            // every tier. Actual ticket width and cost never affect this vote.
            let mut repeats = candidates
                .iter()
                .filter(|(n, _)| latest.contains(n))
                .count();
            let cap = repeat_limit(CANDIDATES);
            for (i, &n) in weighted.iter().enumerate() {
                if candidates.iter().any(|v| v.0 == n) {
                    continue;
                }
                if latest.contains(&n) {
                    if repeats >= cap {
                        continue;
                    }
                    repeats += 1;
                }
                candidates.push((n, format!("综合评分第 {} 名", i + 1)));
                if candidates.len() == CANDIDATES {
                    break;
                }
            }
            candidates.sort_by_key(|v| std::cmp::Reverse(scores[v.0 as usize]));
        }
        // The initial capped shortlist already contains enough non-repeats
        // to extend every valid shorter prefix.
        let (n, mut source) = candidates
            .into_iter()
            .find(|(n, _)| Some(*n) != excluded && allowed(n))
            .unwrap();
        if count >= 3
            && let Some(scores) = lift.as_ref()
        {
            source = format!("近 90 期转移得分 {}，{source}", scores[n as usize]);
        }
        prefix.push((n, source));
    }
    if lift.is_some() {
        steps.push("第 3 至 5 位各按对应胆数初选，再用选十的综合评分补到 11 个候选。按近 90 期转移得分逐位补选，同分保留初选顺序。".into());
    }
    steps.push("单胆允许重号，双胆和三胆最多 1 个上期号，四胆和五胆最多 2 个。后续拖码统一按选十的分段加权、分区、遗漏、重号和邻号排序。".into());
    for (i, (_, source)) in prefix.iter_mut().enumerate() {
        *source = format!("共用顺序第 {} 位，{source}", i + 1);
    }
    (prefix, excluded)
}

pub(super) fn select(history: &[Draw], spec: ZoneSpec) -> Selection {
    let history = &history[history.len().saturating_sub(HISTORY)..];
    let stats = Stats::new(history);
    if spec.fixed == 0 && history.len() >= MIN_ROTATION {
        return rotation(history, &stats);
    }
    let mut steps = Vec::new();
    let dantuo = spec.fixed > 0;
    let ranking = stats.weighted(dantuo.then_some(true));
    let (mut order, skipped_banker) = if dantuo {
        banker_prefix(history, &ranking, &mut steps)
    } else {
        steps.push("历史不足 100 期，暂用 lottery 普通复式的综合加权排名。".into());
        (Vec::with_capacity(80), None)
    };
    let latest = history.last().map_or(&[][..], |d| d.main.as_slice());
    let mut repeats = order.iter().filter(|(n, _)| latest.contains(n)).count();
    let limit = repeat_limit(spec.total);
    steps.push(format!(
        "全池最多保留 {limit} 个上期号码，按随机重号分布的 97.5% 分位确定，已选胆码计入上限。"
    ));
    let label = if dantuo {
        "拖码综合评分"
    } else {
        "综合加权"
    };
    let mut remaining: Vec<_> = ranking
        .into_iter()
        .enumerate()
        .filter(|(_, n)| !order.iter().any(|v| v.0 == *n))
        .collect();
    let mut capped = Vec::new();
    while !remaining.is_empty() {
        let cap = if dantuo {
            repeat_limit(order.len() + 1)
        } else if order.len() < spec.total {
            limit
        } else {
            20
        };
        let index = if repeats < cap {
            0
        } else {
            remaining
                .iter()
                .position(|(_, n)| !latest.contains(n))
                .unwrap()
        };
        let (i, n) = remaining.remove(index);
        repeats += usize::from(latest.contains(&n));
        order.push((n, format!("{label}第 {} 名", i + 1)));
        if order.len() == spec.total {
            capped.extend(remaining.iter().take(index).map(|&(_, n)| n));
        }
    }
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
    fn progressive_order_is_shared_across_widths_and_respects_every_prefix_cap() {
        let history = fixture();
        let latest = &history.last().unwrap().main;
        let mut reference = None;
        for (width, size, fixed) in [
            (3, 4, 1),
            (5, 9, 2),
            (6, 11, 1),
            (7, 8, 3),
            (9, 11, 4),
            (10, 15, 5),
        ] {
            let selection = select(&history, set("号码", Field::Main, 80, width, size, fixed));
            let numbers: Vec<_> = selection.order.iter().map(|v| v.0).collect();
            assert_eq!(&numbers[..9], [1, 14, 27, 40, 53, 60, 62, 55, 68]);
            assert_eq!(reference.get_or_insert_with(|| numbers.clone()), &numbers);
            assert_eq!(numbers.len(), 80);
            assert!(
                selection
                    .capped
                    .iter()
                    .all(|n| latest.contains(n) && !numbers[..size].contains(n))
            );
            let mut repeats = 0;
            for (i, n) in numbers.iter().enumerate() {
                repeats += usize::from(latest.contains(n));
                assert!(repeats <= repeat_limit(i + 1));
                if i < BANKERS {
                    assert!(repeats <= bankers::repeat_limit(i + 1));
                    assert_ne!(Some(*n), selection.skipped_banker);
                }
            }
        }
    }

    #[test]
    fn kl8_transition_centers_on_the_same_successor_draws() {
        let mut history = fixture();
        history[0].main = (1..=20).collect();
        history[2].main = (1..=20).collect();
        history[1].main = (21..=40).collect();
        history[3].main = (41..=60).collect();
        let scores = bankers::lift(&history[..4]);
        assert_eq!(scores, [0; 81]);
        history[0].main = (41..=60).collect();
        let scores = bankers::lift(&history[..4]);
        assert_eq!(
            (scores[21], scores[1], scores[41], scores[61]),
            (40, -20, -20, 0)
        );
    }

    #[test]
    fn fewer_than_two_draws_use_weighted_bankers_with_the_same_repeat_limit() {
        let history = fixture();
        for draws in [&history[..0], &history[..1]] {
            let out = select(draws, set("号码", Field::Main, 80, 5, 6, 2));
            let fixed = &out.order[..2];
            assert!(fixed.iter().all(|(_, source)| source.contains("分段加权")));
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
        assert_eq!(out.skipped_banker, Some(1));
        assert!(out.order[..5].iter().all(|(n, _)| *n != 1));
        assert_eq!(out.order[..5].iter().filter(|(n, _)| *n <= 20).count(), 2);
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
        let selected = select(&history, set("号码", Field::Main, 80, 10, 11, 5));
        assert_eq!([selected.order[0].0, selected.order[1].0], [1, 2]);
    }
}
