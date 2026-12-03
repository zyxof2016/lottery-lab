use super::{PoolRanking, Request};
use std::cmp::Reverse;

const HALF: usize = 30;
pub(super) const HISTORY: usize = 2 * HALF;
const FIRST_HALF: u64 = (1 << HALF) - 1;
const SAMPLE_MASK: u64 = (1 << HISTORY) - 1;
const LATEST_DRAW: u64 = 1 << (HISTORY - 1);
const PRIOR_HITS: u32 = 4;
const PRIOR_ISSUES: u32 = 16;

pub(super) fn ranking(request: &Request<'_>, total: usize, latest_limit: usize) -> PoolRanking {
    let history = &request.history[request.history.len() - HISTORY..];
    let mut appearances = [0_u64; 81];
    for (index, draw) in history.iter().enumerate() {
        for &number in &draw.main {
            appearances[usize::from(number)] |= 1 << index;
        }
    }

    let mut rng = request.rng("pick3-triple-coverage-v1");
    let tie_breaks: [u64; 81] = std::array::from_fn(|_| rng.next());
    let mut selected = [false; 81];
    let mut repeats = 0;
    let mut numbers = Vec::with_capacity(80);
    // Each bit marks a historical draw that the current pool hits at least once, twice or three times.
    let (mut once, mut twice, mut three) = (0, 0, 0);

    for index in 0..=total {
        let threshold = (index + 1).min(3);
        let eligible = match threshold {
            1 => SAMPLE_MASK,
            2 => once & !twice,
            _ => twice & !three,
        };
        let windows = [eligible & FIRST_HALF, eligible & !FIRST_HALF];
        let opportunities = windows.map(u64::count_ones);
        let mut candidates: Vec<_> = (1_u8..=80)
            .filter(|&number| {
                let n = usize::from(number);
                !selected[n] && (repeats < latest_limit || appearances[n] & LATEST_DRAW == 0)
            })
            .map(|number| {
                let n = usize::from(number);
                let hits = windows.map(|window| (window & appearances[n]).count_ones());
                let rates = [0, 1].map(|half| {
                    1000 * (hits[half] + PRIOR_HITS) / (opportunities[half] + PRIOR_ISSUES)
                });
                (
                    (rates[0].min(rates[1]), hits[0] + hits[1], tie_breaks[n]),
                    number,
                    hits,
                )
            })
            .collect();
        candidates.sort_unstable_by_key(|&(rank, _, _)| Reverse(rank));
        if index == total {
            numbers.extend(
                candidates
                    .into_iter()
                    .map(|(_, number, _)| (number, String::new())),
            );
            break;
        }

        let (_, number, [earlier, later]) = candidates[0];
        let n = usize::from(number);
        selected[n] = true;
        repeats += usize::from(appearances[n] & LATEST_DRAW != 0);
        three |= twice & appearances[n];
        twice |= once & appearances[n];
        once |= appearances[n];
        numbers.push((number, format!(
            "第 {} 个入池。补入后新增达到 {threshold} 码命中，较早 {HALF} 期 {earlier}/{}，最近 {HALF} 期 {later}/{}。分母为补号前距门槛只差一码的期数。",
            index + 1, opportunities[0], opportunities[1]
        )));
    }

    let capped = if repeats == latest_limit {
        history[HISTORY - 1]
            .main
            .iter()
            .copied()
            .filter(|&number| !selected[usize::from(number)])
            .collect()
    } else {
        Vec::new()
    };
    PoolRanking {
        name: "三号命中实验",
        version: "triple-coverage-v1",
        sample_size: HISTORY,
        order: vec![
            format!("只用目标期前 {HISTORY} 期开奖，两段各 {HALF} 期。逐个补足号码池，先形成二号覆盖，再比较哪些候选能让只中两码的历史期次达到中三码。"),
            "优先比较两段中较低的新增达标比例。每段加 16 个基准样本（其中 4 个命中）平滑小样本。同分优先新增达标期数较多的号码，再按期次种子排序。".into(),
            format!("最多保留 {latest_limit} 个上期号码。取满后，余号按当前号码池再补一号的顺序列作复盘参考。"),
        ],
        numbers,
        capped,
    }
}
