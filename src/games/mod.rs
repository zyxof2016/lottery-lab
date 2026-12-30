mod dlt;
mod evidence;
mod fc3d;
pub mod forms;
pub(crate) mod kl8;
mod pl3;
mod pl5;
mod qlc;
mod qxc;
mod ssq;

use crate::domain::{Diagnosis, Draw, Form, Game, Outcome, Plan, PlanResult, Role, Ticket, Trace};
pub use evidence::legacy_order;
use sha2::{Digest, Sha256};
pub use ssq::HISTORY as SSQ_HISTORY;
use std::collections::{BTreeSet, HashSet};

pub const ARCHIVE_TICKETS: usize = 8;

fn unit_cost(game: Game, play: &str) -> u64 {
    if game == Game::Dlt && play == "add" {
        300
    } else {
        200
    }
}

pub struct Request<'a> {
    pub game: Game,
    pub issue: &'a str,
    pub play: &'a str,
    pub count: usize,
    pub role: Role,
    pub sample: u8,
    pub history: &'a [Draw],
}

impl Request<'_> {
    fn validate(&self) -> anyhow::Result<()> {
        anyhow::ensure!((1..=12).contains(&self.count), "注数应为 1 至 12");
        anyhow::ensure!(
            self.game.plays().iter().any(|(id, _)| id == self.play),
            "该彩种不支持这个玩法"
        );
        anyhow::ensure!(
            self.history
                .iter()
                .all(|draw| draw.game == self.game && draw.issue.as_str() < self.issue),
            "开奖样本跨彩种或超出期次"
        );
        Ok(())
    }
    fn rng(&self, context: &str) -> Random {
        let play = match (self.game, self.play) {
            (Game::Dlt, "add") => "standard",
            (_, play) => play,
        };
        let mut seed = format!(
            "lottery-lab/v1/{}/{}/{play}/{}/{context}",
            self.game,
            self.issue,
            self.role.code()
        );
        if self.sample != 0 {
            seed.push_str(&format!("/sample/{}", self.sample));
        }
        Random::new(&seed)
    }

    fn plan(
        &self,
        name: &str,
        version: &str,
        tickets: Vec<Ticket>,
        reasons: Vec<String>,
        ticket_reasons: Vec<String>,
        mut trace: Trace,
    ) -> Plan {
        trace.selection_order = evidence::single_order(self.game, self.play, self.role, version);
        Plan {
            play: self.play.into(),
            form: Form::Single,
            structure: None,
            role: self.role,
            name: name.into(),
            version: format!("{}-{version}", self.game),
            cost: tickets.len() as u64 * unit_cost(self.game, self.play),
            extra_budget: false,
            budget_limits: vec![],
            preset_label: None,
            tickets,
            reasons,
            ticket_reasons,
            trace,
            retention: None,
            base_count: None,
        }
    }
}

pub fn generate(request: &Request<'_>) -> anyhow::Result<Plan> {
    request.validate()?;
    Ok(match request.game {
        Game::Ssq => ssq::generate(request),
        Game::Dlt => dlt::generate(request),
        Game::Fc3d => fc3d::generate(request),
        Game::Kl8 => kl8::generate(request),
        Game::Qlc => qlc::generate(request),
        Game::Qxc => qxc::generate(request),
        Game::Pl5 => pl5::generate(request),
        Game::Pl3 => pl3::generate(request),
    })
}

pub fn settle_ticket(game: Game, play: &str, ticket: &Ticket, draw: &Draw) -> Outcome {
    match game {
        Game::Ssq => ssq::settle(ticket, draw),
        Game::Dlt => dlt::settle(ticket, play, draw),
        Game::Fc3d => fc3d::settle(ticket, play, draw),
        Game::Kl8 => kl8::settle(ticket, draw),
        Game::Qlc => qlc::settle(ticket, draw),
        Game::Qxc => qxc::settle(ticket, draw),
        Game::Pl5 => pl5::settle(ticket, draw),
        Game::Pl3 => pl3::settle(ticket, play, draw),
    }
}

pub fn settle(game: Game, plan: &Plan, draw: &Draw) -> PlanResult {
    settle_with_lower(game, plan, draw, None)
}

pub fn settle_with_lower(game: Game, plan: &Plan, draw: &Draw, lower: Option<&Plan>) -> PlanResult {
    let outcomes: Vec<_> = plan
        .tickets
        .iter()
        .map(|ticket| settle_ticket(game, &plan.play, ticket, draw))
        .collect();

    let best = outcomes
        .iter()
        .max_by_key(|outcome| (outcome.main, outcome.extra));
    let main_union: HashSet<_> = plan
        .tickets
        .iter()
        .flat_map(|ticket| ticket.main.iter().copied())
        .collect();
    let extra_union: HashSet<_> = plan
        .tickets
        .iter()
        .flat_map(|ticket| ticket.extra.iter().copied())
        .collect();
    let covered_main = if game.positional() {
        best.map_or(0, |outcome| outcome.main)
    } else {
        draw.main.iter().filter(|n| main_union.contains(n)).count()
    };
    let covered_extra = if game == Game::Qlc {
        usize::from(draw.special.is_some_and(|n| main_union.contains(&n)))
    } else {
        draw.extra
            .iter()
            .filter(|n| extra_union.contains(n))
            .count()
    };

    let diagnoses = diagnose(plan, draw);
    let lower_result = lower.map(|low| {
        let mut wins = 0;
        let mut prize = Some(0);
        for ticket in &low.tickets {
            let outcome = settle_ticket(game, &low.play, ticket, draw);
            wins += usize::from(outcome.grade.is_some());
            prize = prize.zip(outcome.prize).map(|(a, b)| a + b);
        }
        (wins, prize)
    });

    PlanResult {
        play: plan.play.clone(),
        form: plan.form,
        role: plan.role,
        version: plan.version.clone(),
        cost: plan.cost,
        extra_budget: plan.extra_budget,
        prize: outcomes.iter().map(|outcome| outcome.prize).sum(),
        banker_trial: forms::banker_trial::settle(plan, draw),
        bankers: plan
            .structure
            .as_ref()
            .filter(|_| plan.form.is_dantuo() && plan.base_count.is_none())
            .and_then(|structure| forms::banker_hits(structure, draw)),
        wins: outcomes
            .iter()
            .filter(|outcome| outcome.grade.is_some())
            .count(),
        covered_main,
        covered_extra,
        best_main: best.map_or(0, |outcome| outcome.main),
        best_extra: best.map_or(0, |outcome| outcome.extra),
        outcomes,
        diagnoses,
        lower_wins: lower_result.map(|(wins, _)| wins),
        lower_prize: lower_result.and_then(|(_, prize)| prize),
        retention: plan
            .retention
            .as_ref()
            .map(|pair| crate::domain::Retention {
                lower_count: pair.lower_count,
                kept: pair.kept,
                independent_kept: pair.independent_kept,
                alternative: pair
                    .alternative
                    .as_ref()
                    .map(|other| Box::new(settle(game, other, draw))),
            }),
    }
}

pub fn diagnose(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut rows = if let Some(base) = plan.base_count {
        let wins = |tickets: &[Ticket]| {
            tickets
                .iter()
                .filter(|t| {
                    settle_ticket(draw.game, &plan.play, t, draw)
                        .grade
                        .is_some()
                })
                .count()
        };
        let (original, singles) = plan.tickets.split_at(base);
        vec![Diagnosis::new(
            None,
            "分票结算",
            format!(
                "原号码组展开 {base} 注，见奖 {} 注。另列单式 {} 注，见奖 {} 注。胆码仅适用于原号码组。",
                wins(original),
                singles.len(),
                wins(singles)
            ),
        )]
    } else if let Some(structure) = &plan.structure {
        forms::diagnose(plan, draw, structure)
    } else {
        match draw.game {
            Game::Ssq => ssq::diagnose(plan, draw),
            Game::Dlt => dlt::diagnose(plan, draw),
            Game::Fc3d => fc3d::diagnose(plan, draw),
            Game::Kl8 => kl8::diagnose(plan, draw),
            Game::Qlc => qlc::diagnose(plan, draw),
            Game::Qxc => qxc::diagnose(plan, draw),
            Game::Pl5 => pl5::diagnose(plan, draw),
            Game::Pl3 => pl3::diagnose(plan, draw),
        }
    };
    evidence::append_coverage(plan, draw, &mut rows);
    rows
}

fn overlap(a: &[u8], b: &[u8]) -> usize {
    a.iter().filter(|n| b.contains(n)).count()
}

fn digit_hits(a: &[u8], b: &[u8]) -> usize {
    a.iter()
        .zip(b)
        .filter(|(left, right)| left == right)
        .count()
}

fn position_diagnoses(plan: &Plan, draw: &Draw) -> Vec<Diagnosis> {
    let mut uncovered: Vec<_> = draw
        .main
        .iter()
        .copied()
        .enumerate()
        .filter(|&(i, digit)| !plan.tickets.iter().any(|ticket| ticket.main[i] == digit))
        .map(|(i, digit)| {
            let counts = plan.tickets.iter().filter(|ticket| ticket.main.iter().enumerate().any(|(position, &value)| position != i && value == digit)).count();
            let evidence = if let Some(ranking) = plan.trace.position_scores.get(i) {
                ranking.iter().enumerate().find(|(_, row)| row.digit == digit).map(|(index, row)| {
                    let metric = if plan.role == Role::Challenger { "遗漏计分" } else { "出现次数" };
                    format!("该位排第 {}，{metric} {}。轮换时没有取到这个名次。", index + 1, row.score)
                }).unwrap_or_default()
            } else if plan.structure.is_some() {
                forms::pool_note(plan, i, digit)
            } else if !plan.trace.sampled.is_empty() {
                let sampled = plan.trace.sampled.iter().filter(|ticket| ticket.main[i] == digit).count();
                format!("候选样本中有 {sampled} 注在该位含此数字。")
            } else {
                String::new()
            };
            Diagnosis::new(
                Some(digit),
                "位置未覆盖",
                format!(
                    "开奖第 {} 位为 {digit}，票组同位出现 0 次，另有 {counts} 注在其他位置出现该数字。{evidence}",
                    i + 1,
                ),
            )
        })
        .collect();
    let best = plan
        .tickets
        .iter()
        .map(|ticket| digit_hits(&ticket.main, &draw.main))
        .max()
        .unwrap_or(0);
    let covered = draw.main.len() - uncovered.len();
    if covered > best {
        uncovered.push(Diagnosis::new(
            None,
            "命中分布在多注",
            format!("对应位置共覆盖 {covered} 位，最佳单注匹配 {best} 位。"),
        ));
    }
    uncovered
}

fn combinations(values: &[u8], count: usize) -> Vec<(u8, u8)> {
    debug_assert_eq!(count, 2);
    let mut pairs = Vec::new();
    for (i, &a) in values.iter().enumerate() {
        pairs.extend(values[i + 1..].iter().map(|&b| (a, b)));
    }
    pairs
}

fn uncovered(
    plan: &Plan,
    draw: &Draw,
    stage: &str,
    make_message: impl Fn(u8) -> String,
) -> Vec<Diagnosis> {
    let present: BTreeSet<_> = plan
        .tickets
        .iter()
        .flat_map(|ticket| ticket.main.iter().copied())
        .collect();
    draw.main
        .iter()
        .filter(|n| !present.contains(n))
        .map(|&number| Diagnosis::new(Some(number), stage, make_message(number)))
        .collect()
}

fn add_spread_diagnosis(diagnoses: &mut Vec<Diagnosis>, plan: &Plan, draw: &Draw) {
    let best = plan
        .tickets
        .iter()
        .map(|ticket| overlap(&ticket.main, &draw.main))
        .max()
        .unwrap_or(0);
    let covered: BTreeSet<_> = plan
        .tickets
        .iter()
        .flat_map(|ticket| ticket.main.iter())
        .filter(|n| draw.main.contains(n))
        .collect();
    if covered.len() > best {
        diagnoses.push(Diagnosis::new(
            None,
            "分散在多注",
            format!(
                "主区命中覆盖 {} 个，最佳单注命中 {best} 个。",
                covered.len()
            ),
        ));
    }
}

fn baseline(request: &Request<'_>, mut sample: impl FnMut(&mut Random) -> Ticket) -> Plan {
    let mut random = request.rng("uniform");
    let mut tickets = Vec::new();
    let mut seen = BTreeSet::new();
    while tickets.len() < request.count {
        let ticket = sample(&mut random);
        if seen.insert(ticket.clone()) {
            tickets.push(ticket);
        }
    }
    request.plan(
        "均匀随机",
        "uniform-v1",
        tickets,
        vec!["在本玩法合法单注空间中均匀抽取，排除重复注，按相同注数对照。".into()],
        (1..=request.count)
            .map(|i| format!("这是固定种子抽样后保留的第 {i} 个不同单式组合。"))
            .collect(),
        Trace::default(),
    )
}

struct Random(u64);

impl Random {
    fn new(seed: &str) -> Self {
        let hash = Sha256::digest(seed.as_bytes());
        Self(u64::from_le_bytes(hash[..8].try_into().unwrap()))
    }

    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e3779b97f4a7c15);
        let value = self.0;
        let value = (value ^ (value >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        let value = (value ^ (value >> 27)).wrapping_mul(0x94d049bb133111eb);
        value ^ (value >> 31)
    }

    fn index(&mut self, len: usize) -> usize {
        let width = len as u64;
        loop {
            let value = self.next();
            if value < u64::MAX - (u64::MAX % width) {
                return (value % width) as usize;
            }
        }
    }

    fn sample(&mut self, values: &[u8], count: usize) -> Vec<u8> {
        let mut values = values.to_vec();
        for i in 0..count {
            let other = i + self.index(values.len() - i);
            values.swap(i, other);
        }
        values.truncate(count);
        values.sort_unstable();
        values
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tied_dlt_and_qxc_scores_keep_the_first_drawn_candidate() -> anyhow::Result<()> {
        for game in [Game::Dlt, Game::Qxc] {
            for (play, _) in game.plays() {
                for role in [Role::Primary, Role::Challenger] {
                    let request = Request {
                        game,
                        issue: "26145",
                        play: &play,
                        count: 4,
                        role,
                        sample: 0,
                        history: &[],
                    };
                    let first = if game == Game::Dlt {
                        let mut rng = request.rng("joint-zones");
                        Ticket::new(
                            rng.sample(&(1..=35).collect::<Vec<_>>(), 5),
                            rng.sample(&(1..=12).collect::<Vec<_>>(), 2),
                        )
                    } else {
                        let mut rng = request.rng("last-position");
                        Ticket::new(
                            (0..6).map(|_| rng.index(10) as u8).collect(),
                            vec![rng.index(15) as u8],
                        )
                    };
                    let plan = generate(&request)?;
                    assert_eq!(plan.tickets[0], first);
                    assert_eq!(plan.trace.sampled[0], first);
                    assert!(
                        plan.trace
                            .selection_order
                            .iter()
                            .any(|s| s.contains("最先抽到"))
                    );
                    let compound = forms::generate_form(&request, Form::MultipleBoth)?;
                    let zone = &compound.structure.unwrap().zones[0];
                    if game == Game::Qxc {
                        assert!(zone.pool.contains(&first.main[0]));
                    } else {
                        assert!(first.main.iter().all(|n| zone.pool.contains(n)));
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn each_play_generates_deterministic_unique_tickets_at_equal_cost() -> anyhow::Result<()> {
        for game in Game::ALL {
            let issue = game.issue_for(2026, 123);
            let (width, maximum, extra_width, extra_max) = game.shape();
            for (play, _) in game.plays() {
                for role in Role::ALL {
                    let request = Request {
                        game,
                        issue: &issue,
                        play: &play,
                        count: ARCHIVE_TICKETS,
                        role,
                        sample: 0,
                        history: &[],
                    };
                    let plan = generate(&request)?;
                    assert_eq!(plan.tickets.len(), ARCHIVE_TICKETS);
                    if role == Role::Primary {
                        let small = generate(&Request {
                            count: 4,
                            ..request
                        })?;
                        let large = generate(&Request {
                            count: 12,
                            ..request
                        })?;
                        assert!(plan.tickets.starts_with(&small.tickets), "{game} {play}");
                        assert!(large.tickets.starts_with(&plan.tickets), "{game} {play}");
                    }
                    assert_eq!(
                        plan.cost,
                        ARCHIVE_TICKETS as u64 * if play == "add" { 300 } else { 200 }
                    );
                    assert_eq!(
                        plan.tickets.iter().collect::<BTreeSet<_>>().len(),
                        ARCHIVE_TICKETS
                    );
                    assert_eq!(plan.version.split('-').next(), Some(game.code()));
                    for ticket in &plan.tickets {
                        let game_width = if game == Game::Kl8 {
                            play[4..].parse()?
                        } else {
                            width
                        };
                        assert_eq!(ticket.main.len(), game_width);
                        assert_eq!(ticket.extra.len(), extra_width);
                        assert!(ticket.main.iter().all(|&n| n <= maximum));
                        assert!(
                            ticket
                                .extra
                                .iter()
                                .all(|&n| (game == Game::Qxc || n > 0) && n <= extra_max)
                        );
                        if !game.positional() {
                            assert!(ticket.main.iter().all(|&n| n > 0));
                            assert!(ticket.main.windows(2).all(|pair| pair[0] < pair[1]));
                        }
                        assert!(ticket.extra.windows(2).all(|pair| pair[0] < pair[1]));
                    }
                    if game == Game::Ssq || game == Game::Dlt {
                        assert_eq!(plan.tickets, generate(&request)?.tickets);
                    }
                }
            }
        }
        Ok(())
    }

    #[test]
    fn dlt_uses_issue_rules_and_adds_announced_prize() {
        let mut draw = Draw {
            game: Game::Dlt,
            issue: "26014".into(),
            date: "2026-02-02".parse().unwrap(),
            main: vec![1, 2, 3, 4, 5],
            extra: vec![1, 2],
            special: None,
            source: "fixture".into(),
            prizes: [("一等奖".into(), 100_000), ("一等奖(追加)".into(), 80_000)]
                .into_iter()
                .collect(),
            pool: None,
        };
        assert_eq!(
            dlt::settle(
                &Ticket::new(draw.main.clone(), draw.extra.clone()),
                "add",
                &draw
            )
            .prize,
            Some(180_000)
        );
        let ticket = Ticket::new(vec![1, 2, 3, 4, 9], vec![1, 2]);
        assert_eq!(
            dlt::settle(&ticket, "standard", &draw).grade.as_deref(),
            Some("三等奖")
        );
        draw.issue = "26013".into();
        assert_eq!(
            dlt::settle(&ticket, "standard", &draw).grade.as_deref(),
            Some("四等奖")
        );
    }

    #[test]
    fn fc3d_position_and_repetition_follow_play() {
        let draw = Draw {
            game: Game::Fc3d,
            issue: "2026320".into(),
            date: "2026-11-30".parse().unwrap(),
            main: vec![2, 0, 2],
            extra: vec![],
            special: None,
            prizes: Default::default(),
            source: "fixture".into(),
            pool: None,
        };
        let ticket = Ticket::new(vec![0, 2, 2], vec![]);
        assert_eq!(fc3d::settle(&ticket, "direct", &draw).prize, Some(0));
        assert_eq!(fc3d::settle(&ticket, "group3", &draw).prize, Some(34_600));
        assert_eq!(
            fc3d::settle(&Ticket::new(vec![0, 1, 2], vec![]), "group6", &draw).prize,
            Some(0)
        );
    }

    #[test]
    fn qxc_tiers_depend_on_positional_matches_and_the_last_digit() {
        let draw = Draw {
            game: Game::Qxc,
            issue: "26137".into(),
            date: "2026-11-29".parse().unwrap(),
            main: vec![0; 6],
            extra: vec![0],
            special: None,
            pool: None,
            prizes: Default::default(),
            source: "fixture".into(),
        };
        let grade = |front: usize, last: bool| {
            let mut main = vec![9; 6];
            main[..front].fill(0);
            qxc::settle(&Ticket::new(main, vec![if last { 0 } else { 14 }]), &draw).grade
        };
        assert_eq!(grade(6, true).as_deref(), Some("一等奖"));
        assert_eq!(grade(6, false).as_deref(), Some("二等奖"));
        assert_eq!(grade(5, true).as_deref(), Some("三等奖"));
        assert_eq!(grade(4, true).as_deref(), Some("四等奖"));
        assert_eq!(grade(3, true).as_deref(), Some("五等奖"));
        assert_eq!(grade(0, true).as_deref(), Some("六等奖"));
        assert_eq!(grade(3, false).as_deref(), Some("六等奖"));
        assert_eq!(grade(2, false), None);
    }

    #[test]
    fn qlc_special_determines_the_even_tier_only_at_its_threshold() {
        let draw = Draw {
            game: Game::Qlc,
            issue: "2026137".into(),
            date: "2026-11-27".parse().unwrap(),
            main: vec![1, 2, 3, 4, 5, 6, 7],
            extra: vec![],
            special: Some(8),
            pool: None,
            prizes: [("六等奖".into(), 1000)].into_iter().collect(),
            source: "fixture".into(),
        };
        let evaluation = qlc::settle(&Ticket::new(vec![1, 2, 3, 4, 8, 20, 21], vec![]), &draw);
        assert_eq!(evaluation.grade.as_deref(), Some("六等奖"));
        assert_eq!(
            (evaluation.main, evaluation.extra, evaluation.prize),
            (4, 1, Some(1000))
        );
        assert_eq!(
            qlc::settle(&Ticket::new(vec![1, 2, 3, 4, 5, 6, 9], vec![]), &draw)
                .grade
                .as_deref(),
            Some("三等奖")
        );
        assert_eq!(
            qlc::settle(&Ticket::new(vec![1, 2, 3, 8, 9, 10, 11], vec![]), &draw).grade,
            None
        );
    }

    #[test]
    fn pl5_rotates_twelve_unique_sequences_and_matches_every_position() -> anyhow::Result<()> {
        let draw = Draw {
            game: Game::Pl5,
            issue: "26319".into(),
            date: "2026-11-29".parse()?,
            main: vec![0, 7, 5, 3, 3],
            extra: vec![],
            special: None,
            pool: None,
            prizes: Default::default(),
            source: "fixture".into(),
        };
        draw.validate()?;
        let plan = generate(&Request {
            game: Game::Pl5,
            issue: "26320",
            play: "standard",
            count: 12,
            role: Role::Primary,
            sample: 0,
            history: std::slice::from_ref(&draw),
        })?;
        assert_eq!(plan.tickets.iter().collect::<BTreeSet<_>>().len(), 12);
        assert_eq!(
            pl5::settle(&Ticket::new(draw.main.clone(), vec![]), &draw).prize,
            Some(10_000_000)
        );
        assert_eq!(
            pl5::settle(&Ticket::new(vec![7, 0, 5, 3, 3], vec![]), &draw).prize,
            Some(0)
        );
        Ok(())
    }
}
