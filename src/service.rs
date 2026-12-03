use crate::{
    domain::{Capture, Draw, Form, Game, Issue, Money, Plan, PlanResult, Role, digest},
    games::{
        self, ARCHIVE_TICKETS, Request,
        forms::sizing::{
            Selection,
            budgets::{self, Budget, ResolvedBudget},
        },
    },
    official::Official,
    store::{RecordedDraw, Store},
    validation::{self, ReplayValidation},
};
use anyhow::Context;
use chrono::{DateTime, Datelike, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

const PLAN_HISTORY: usize = 90;
const MIN_REPLAY_HISTORY: usize = 10;

#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatus {
    pub attempted_at: Option<DateTime<Utc>>,
    pub succeeded_at: Option<DateTime<Utc>>,
    pub error: Option<String>,
    pub changes: usize,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Calendar {
    #[serde(default)]
    closed_dates: BTreeSet<NaiveDate>,
    #[serde(default)]
    overrides: Vec<CalendarOverride>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CalendarOverride {
    game: Game,
    issue: String,
    date: NaiveDate,
}

impl Calendar {
    fn load(path: &Path) -> anyhow::Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        Ok(serde_json::from_slice(&std::fs::read(path)?)?)
    }

    fn next(&self, latest: &Draw) -> Option<Issue> {
        let game = latest.game;
        let override_date = self
            .overrides
            .iter()
            .filter(|row| row.game == game && row.issue > latest.issue && row.date > latest.date)
            .min_by(|a, b| a.issue.cmp(&b.issue));
        let last_index: u32 = latest
            .issue
            .get(latest.issue.len().checked_sub(3)?..)?
            .parse()
            .ok()?;
        let day = (1..=60)
            .filter_map(|offset| latest.date.checked_add_days(chrono::Days::new(offset)))
            .find(|date| game.draw_day(*date) && !self.closed_dates.contains(date))?;
        let issue = game.issue_for(
            day.year(),
            if day.year() == latest.date.year() {
                last_index + 1
            } else {
                1
            },
        );
        if let Some(row) = override_date.filter(|row| row.issue <= issue) {
            return Some(Issue::new(game, row.issue.clone(), row.date));
        }
        Some(Issue::new(game, issue, day))
    }
}

pub struct Lab {
    store: Mutex<Store>,
    official: Official,
    calendar: Calendar,
    statuses: Mutex<BTreeMap<Game, SyncStatus>>,
    sync_lock: tokio::sync::Mutex<()>,
}

impl Lab {
    pub fn new(data_dir: &Path) -> anyhow::Result<Arc<Self>> {
        std::fs::create_dir_all(data_dir)?;
        Ok(Arc::new(Self {
            store: Mutex::new(Store::open(&data_dir.join("lottery.sqlite3"))?),
            official: Official::new()?,
            calendar: Calendar::load(&data_dir.join("calendar.json"))?,
            statuses: Mutex::new(BTreeMap::new()),
            sync_lock: tokio::sync::Mutex::new(()),
        }))
    }

    pub fn store(&self) -> anyhow::Result<MutexGuard<'_, Store>> {
        self.store
            .lock()
            .map_err(|_| anyhow::anyhow!("本地数据库暂不可用"))
    }

    pub fn start_scheduler(self: &Arc<Self>) {
        let lab = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(300));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                lab.refresh().await;
            }
        });

        let lab = self.clone();
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(Duration::from_secs(20));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                interval.tick().await;
                let lab = lab.clone();
                match tokio::task::spawn_blocking(move || lab.freeze_due(Utc::now)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(error)) => eprintln!("自动留档失败: {error:#}"),
                    Err(error) => eprintln!("留档任务中断: {error}"),
                }
            }
        });
    }

    pub async fn refresh(self: &Arc<Self>) -> bool {
        let Ok(_guard) = self.sync_lock.try_lock() else {
            return false;
        };
        let now = Utc::now();
        let recently = self.statuses.lock().unwrap().values().any(|status| {
            status
                .attempted_at
                .is_some_and(|last| now.signed_duration_since(last).num_seconds() < 30)
        });
        if recently {
            return false;
        }

        let mut tasks = tokio::task::JoinSet::new();
        for game in Game::ALL {
            let lab = self.clone();
            tasks.spawn(async move {
                let count = if lab
                    .store()
                    .ok()
                    .and_then(|db| db.draw_counts(game).ok())
                    .unwrap_or_default()
                    .0
                    < 100
                {
                    120
                } else {
                    35
                };
                let result = lab
                    .official
                    .history(game, count)
                    .await
                    .and_then(|draws| lab.store()?.ingest(&draws, Utc::now()));
                let mut statuses = lab.statuses.lock().unwrap();
                let status = statuses.entry(game).or_default();
                status.attempted_at = Some(now);
                match result {
                    Ok(changes) => {
                        status.changes = changes;
                        status.error = None;
                        status.succeeded_at = Some(Utc::now());
                    }
                    Err(error) => {
                        eprintln!("{} 同步失败: {error:#}", game);
                        status.changes = 0;
                        status.error =
                            Some("官方数据暂不可用，页面继续使用上次同步的开奖。".into());
                    }
                }
            });
        }
        while let Some(result) = tasks.join_next().await {
            if let Err(error) = result {
                eprintln!("开奖同步任务中断: {error}");
            }
        }
        true
    }

    pub fn overview(&self, now: DateTime<Utc>) -> anyhow::Result<Overview> {
        let store = self.store()?;
        let statuses = self.statuses.lock().unwrap();
        let mut games = Vec::new();
        for game in Game::ALL {
            let latest = store.history(game, 1)?.pop();
            let (draw_count, draw_revision_count) = store.draw_counts(game)?;
            let next = latest
                .as_ref()
                .and_then(|row| self.calendar.next(&row.draw));
            let phase = if let Some(issue) = &next {
                if store.already_frozen(game, &issue.issue)? {
                    "frozen"
                } else if now >= issue.cutoff_at {
                    "missed"
                } else {
                    "scheduled"
                }
            } else {
                "no-data"
            };
            games.push(GameOverview {
                game,
                name: game.name(),
                source: game.source(),
                schedule: game.schedule_text(),
                latest,
                next,
                phase,
                plays: game
                    .plays()
                    .into_iter()
                    .map(|(id, label)| {
                        let forms = games::forms::options(game, &id)
                            .into_iter()
                            .map(|(id, label)| FormOption { id, label })
                            .collect();
                        PlayOption { id, label, forms }
                    })
                    .collect(),
                default_play: game.default_play(),
                draw_count,
                draw_revision_count,
                archive_count: store.archive_count(game)?,
                sync: statuses.get(&game).cloned().unwrap_or_default(),
            });
        }
        Ok(Overview { now, games })
    }

    pub fn preview(
        &self,
        game: Game,
        play: &str,
        form: Form,
        count: usize,
        role: Role,
        sizing: PreviewSizing<'_>,
    ) -> anyhow::Result<Option<Preview>> {
        let history = self.history(game, PLAN_HISTORY)?;
        let Some(latest) = history.last() else {
            return Ok(None);
        };
        let issue = self.calendar.next(latest).context("没有可用的下一期日程")?;
        let cost = match sizing {
            PreviewSizing::Budget(budget) => Some(budget.option.cost),
            _ => None,
        };
        if !matches!(sizing, PreviewSizing::Custom(_))
            && (count == ARCHIVE_TICKETS || form != Form::Single)
            && let Some(detail) = self.store()?.archive(game, &issue.issue)?
        {
            let capture = detail.archive.capture;
            if let Some(plan) = capture.plans.into_iter().find(|plan| {
                plan.play == play
                    && plan.form == form
                    && plan.role == role
                    && cost.map_or(!plan.extra_budget, |cost| cost == plan.cost)
            }) {
                return Ok(Some(Preview {
                    input_issue: capture.input_issue,
                    issue: capture.issue,
                    plan,
                    frozen: true,
                }));
            }
        }
        let request = Request {
            game,
            issue: &issue.issue,
            play,
            count,
            role,
            sample: 0,
            history: &history,
        };
        let plan = match sizing {
            PreviewSizing::Custom(selection) => {
                games::forms::generate_sized(&request, selection, games::forms::SizingMode::Custom)
            }
            PreviewSizing::Budget(budget) => budget.resolve(&request)?.generate(&request),
            PreviewSizing::Default if form != Form::Single => {
                let budget = budgets::list(game, play, form)?
                    .into_iter()
                    .find(|budget| budget.option.is_default)
                    .context("缺少默认成本档")?;
                budget.resolve(&request)?.generate(&request)
            }
            PreviewSizing::Default => games::forms::generate_form(&request, form),
        }?;
        Ok(Some(Preview {
            input_issue: latest.issue.clone(),
            issue,
            plan,
            frozen: false,
        }))
    }

    fn freeze_due(&self, now: impl Fn() -> DateTime<Utc>) -> anyhow::Result<()> {
        let mut first_error = None;
        for game in Game::ALL {
            if let Err(error) = self.freeze_game(game, &now) {
                eprintln!("{game} 留档失败: {error:#}");
                first_error.get_or_insert(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    fn freeze_game(&self, game: Game, now: impl Fn() -> DateTime<Utc>) -> anyhow::Result<()> {
        let at = now();
        let records = self.store()?.history(game, PLAN_HISTORY)?;
        let input_revisions = records
            .iter()
            .map(|row| (row.draw.issue.clone(), row.revision))
            .collect();
        let history: Vec<_> = records.into_iter().rev().map(|row| row.draw).collect();
        let Some(latest) = history.last() else {
            return Ok(());
        };
        let Some(issue) = self.calendar.next(latest) else {
            return Ok(());
        };
        if at < issue.freeze_at
            || at >= issue.cutoff_at
            || self.store()?.already_frozen(game, &issue.issue)?
        {
            return Ok(());
        }

        let mut plans = Vec::new();
        for (play, _) in game.plays() {
            for (form, _) in games::forms::options(game, &play) {
                for budget in budgets::list(game, &play, form)? {
                    let request = Request {
                        game,
                        issue: &issue.issue,
                        play: &play,
                        count: ARCHIVE_TICKETS,
                        role: Role::Primary,
                        sample: 0,
                        history: &history,
                    };
                    let budget = budget.resolve(&request)?;
                    for role in Role::ALL {
                        plans.push(budget.generate(&Request { role, ..request })?);
                    }
                }
            }
        }
        let rule_version = game.version(&issue.issue).into();
        let capture = Capture {
            issue,
            frozen_at: at,
            input_issue: latest.issue.clone(),
            input_digest: digest(&serde_json::to_vec(&history)?),
            input_revisions,
            rule_version,
            plans,
        };
        self.store()?.freeze(capture, now())?;
        Ok(())
    }

    fn history(&self, game: Game, limit: usize) -> anyhow::Result<Vec<Draw>> {
        Ok(self
            .store()?
            .history(game, limit)?
            .into_iter()
            .rev()
            .map(|row| row.draw)
            .collect())
    }

    pub fn compare(
        &self,
        game: Game,
        play: &str,
        scope: ReviewScope,
        limit: usize,
    ) -> anyhow::Result<Comparison> {
        let mut rows = Vec::new();
        let mut replay_points = Vec::new();
        let historical = matches!(&scope, ReviewScope::Historical(_));
        match scope {
            ReviewScope::Historical(budget) => {
                let history = self.history(game, limit + PLAN_HISTORY)?;
                let first = history.len().saturating_sub(limit).max(MIN_REPLAY_HISTORY);
                for index in first..history.len() {
                    let draw = &history[index];
                    let start = index.saturating_sub(PLAN_HISTORY);
                    let request =
                        replay_request(play, Role::Baseline, draw, &history[start..index]);
                    let budget = budget.resolve(&request)?;
                    let resolve = |role| {
                        replay_plan(&Request { role, ..request }, &budget, draw)
                            .map(|(_, result)| result)
                    };
                    let results = [
                        resolve(Role::Primary)?,
                        resolve(Role::Challenger)?,
                        resolve(Role::Baseline)?,
                    ];
                    replay_points.push(validation::observe(&request, &budget, draw, &results)?);
                    rows.push(ComparisonRow::new(draw, results));
                }
            }
            ReviewScope::Archived { form, cost } => {
                let records = self
                    .store()?
                    .archive_results(game, play, form, cost, limit)?;
                for (draw, results) in records {
                    if let [primary, challenger, baseline] = results.as_slice()
                        && [primary.role, challenger.role, baseline.role] == Role::ALL
                        && primary.cost == baseline.cost
                        && challenger.cost == baseline.cost
                    {
                        rows.push(ComparisonRow::new(&draw, results));
                    }
                }
            }
        }

        let variants: BTreeSet<_> = rows
            .iter()
            .map(|row| {
                row.results
                    .iter()
                    .map(|result| (&result.version, result.cost))
                    .collect::<Vec<_>>()
            })
            .collect();
        // Do not combine incompatible versions when a strategy is upgraded.
        let metrics = if variants.len() < 2 {
            summarize(&rows)
        } else {
            vec![]
        };
        let qualified = rows
            .iter()
            .filter(|row| row.results.iter().all(|item| item.prize.is_some()))
            .count();
        Ok(Comparison {
            historical,
            qualified,
            mixed_versions: variants.len() > 1,
            rows,
            metrics,
            validation: validation::summarize(&replay_points),
        })
    }

    pub fn replay(
        &self,
        game: Game,
        issue: &str,
        play: &str,
        budget: &Budget,
        role: Role,
        limit: usize,
    ) -> anyhow::Result<Option<ReplayDetail>> {
        let mut records = self.store()?.history(game, limit + PLAN_HISTORY)?;
        records.reverse();
        let first = records.len().saturating_sub(limit).max(MIN_REPLAY_HISTORY);
        let Some(index) = (first..records.len()).find(|&i| records[i].draw.issue == issue) else {
            return Ok(None);
        };
        let draw = records[index].clone();
        let history: Vec<_> = records
            .into_iter()
            .take(index)
            .skip(index.saturating_sub(PLAN_HISTORY))
            .map(|row| row.draw)
            .collect();
        let request = replay_request(play, role, &draw.draw, &history);
        let (plan, result) = replay_plan(&request, &budget.resolve(&request)?, &draw.draw)?;
        Ok(Some(ReplayDetail {
            input_issue: history.last().unwrap().issue.clone(),
            guide: crate::calculator::guide(game, play, Some(&draw.draw)),
            draw,
            plan,
            result,
        }))
    }
}

fn replay_request<'a>(
    play: &'a str,
    role: Role,
    draw: &'a Draw,
    history: &'a [Draw],
) -> Request<'a> {
    Request {
        game: draw.game,
        issue: &draw.issue,
        play,
        count: ARCHIVE_TICKETS,
        role,
        sample: 0,
        history,
    }
}

fn replay_plan(
    request: &Request<'_>,
    budget: &ResolvedBudget<'_>,
    draw: &Draw,
) -> anyhow::Result<(Plan, PlanResult)> {
    let plan = budget.generate(request)?;
    let result = games::settle(draw.game, &plan, draw);
    Ok((plan, result))
}

pub enum ReviewScope {
    Historical(Budget),
    Archived { form: Form, cost: Option<Money> },
}

pub enum PreviewSizing<'a> {
    Default,
    Custom(&'a Selection),
    Budget(&'a Budget),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Overview {
    pub now: DateTime<Utc>,
    pub games: Vec<GameOverview>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameOverview {
    pub game: Game,
    pub name: &'static str,
    pub source: &'static str,
    pub schedule: &'static str,
    pub latest: Option<RecordedDraw>,
    pub next: Option<Issue>,
    pub phase: &'static str,
    pub default_play: &'static str,
    plays: Vec<PlayOption>,
    pub draw_count: usize,
    pub draw_revision_count: usize,
    pub archive_count: usize,
    pub sync: SyncStatus,
}

#[derive(Serialize)]
struct PlayOption {
    id: String,
    label: String,
    forms: Vec<FormOption>,
}

#[derive(Serialize)]
struct FormOption {
    id: Form,
    label: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    pub issue: Issue,
    pub input_issue: String,
    pub plan: Plan,
    pub frozen: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayDetail {
    input_issue: String,
    draw: RecordedDraw,
    plan: Plan,
    result: PlanResult,
    guide: crate::calculator::Guide,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Comparison {
    historical: bool,
    qualified: usize,
    mixed_versions: bool,
    rows: Vec<ComparisonRow>,
    metrics: Vec<ComparisonMetrics>,
    #[serde(skip_serializing_if = "Option::is_none")]
    validation: Option<ReplayValidation>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComparisonRow {
    issue: String,
    date: NaiveDate,
    results: Vec<ComparisonValue>,
}

impl ComparisonRow {
    fn new(draw: &Draw, results: impl IntoIterator<Item = PlanResult>) -> Self {
        Self {
            issue: draw.issue.clone(),
            date: draw.date,
            results: results
                .into_iter()
                .map(|result| ComparisonValue {
                    role: result.role,
                    version: result.version,
                    wins: result.wins,
                    positive_wins: result
                        .outcomes
                        .iter()
                        .filter(|outcome| {
                            outcome.grade.is_some() && outcome.main + outcome.extra > 0
                        })
                        .count(),
                    largest_ticket_prize: result
                        .outcomes
                        .iter()
                        .filter_map(|outcome| outcome.prize)
                        .max()
                        .filter(|&prize| prize > 0),
                    cost: result.cost,
                    prize: result.prize,
                    best_main: result.best_main,
                    covered_main: result.covered_main,
                    ticket_count: result.outcomes.len(),
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComparisonValue {
    role: Role,
    version: String,
    wins: usize,
    positive_wins: usize,
    largest_ticket_prize: Option<Money>,
    cost: u64,
    prize: Option<u64>,
    best_main: usize,
    covered_main: usize,
    ticket_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComparisonMetrics {
    role: Role,
    version: String,
    draws: usize,
    win_issues: usize,
    zero_hit_issues: usize,
    positive_win_issues: usize,
    break_even_issues: usize,
    largest_period_prize: Option<PrizePeak>,
    largest_ticket_prize: Option<PrizePeak>,
    cost: u64,
    prize: u64,
    paired_mean_delta: Option<f64>,
    paired_interval: Option<[f64; 2]>,
}

#[derive(Serialize)]
struct PrizePeak {
    issue: String,
    prize: Money,
}

fn summarize(rows: &[ComparisonRow]) -> Vec<ComparisonMetrics> {
    let complete: Vec<_> = rows
        .iter()
        .filter(|row| row.results.len() == 3 && row.results.iter().all(|item| item.prize.is_some()))
        .collect();
    if complete.is_empty() {
        return vec![];
    }
    Role::ALL
        .into_iter()
        .enumerate()
        .map(|(i, role)| {
            let draws = complete.len();
            let values: Vec<_> = complete.iter().map(|row| &row.results[i]).collect();
            let diffs: Vec<_> = complete
                .iter()
                .map(|row| {
                    let value = &row.results[i];
                    let baseline = &row.results[2];
                    (value.prize.unwrap() as f64 - value.cost as f64)
                        - (baseline.prize.unwrap() as f64 - baseline.cost as f64)
                })
                .collect();
            let mean = diffs.iter().sum::<f64>() / draws as f64;
            let interval = if draws >= 10 && role != Role::Baseline {
                let variance = diffs
                    .iter()
                    .map(|&value| (value - mean).powi(2))
                    .sum::<f64>()
                    / (draws - 1) as f64;
                let error = 1.96 * (variance / draws as f64).sqrt();
                (error > 0.0).then_some([mean - error, mean + error])
            } else {
                None
            };
            ComparisonMetrics {
                role,
                version: values[0].version.clone(),
                draws,
                cost: values.iter().map(|value| value.cost).sum(),
                prize: values.iter().map(|value| value.prize.unwrap()).sum(),
                win_issues: values.iter().filter(|value| value.wins > 0).count(),
                zero_hit_issues: values
                    .iter()
                    .filter(|value| value.covered_main == 0)
                    .count(),
                positive_win_issues: values
                    .iter()
                    .filter(|value| value.positive_wins > 0)
                    .count(),
                break_even_issues: values
                    .iter()
                    .filter(|value| value.prize.unwrap() >= value.cost)
                    .count(),
                largest_period_prize: peak(&complete, i, |value| value.prize),
                largest_ticket_prize: peak(&complete, i, |value| value.largest_ticket_prize),
                paired_mean_delta: (role != Role::Baseline).then_some(mean),
                paired_interval: interval,
            }
        })
        .collect()
}

fn peak(
    rows: &[&ComparisonRow],
    index: usize,
    value: impl Fn(&ComparisonValue) -> Option<Money>,
) -> Option<PrizePeak> {
    rows.iter()
        .filter_map(|row| value(&row.results[index]).map(|prize| (&row.issue, prize)))
        .filter(|(_, prize)| *prize > 0)
        .max_by_key(|&(_, prize)| prize)
        .map(|(issue, prize)| PrizePeak {
            issue: issue.clone(),
            prize,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lab_fixture() -> anyhow::Result<Lab> {
        Ok(Lab {
            store: Mutex::new(Store::in_memory()?),
            official: Official::new()?,
            calendar: Calendar::default(),
            statuses: Mutex::new(BTreeMap::new()),
            sync_lock: tokio::sync::Mutex::new(()),
        })
    }

    #[test]
    fn scheduler_freezes_three_roles_and_feeds_the_live_review() -> anyhow::Result<()> {
        let lab = lab_fixture()?;
        let game = Game::Ssq;
        let prior = Draw {
            game,
            issue: "2026137".into(),
            date: "2026-11-29".parse()?,
            main: vec![1, 2, 3, 4, 5, 6],
            extra: vec![1],
            special: None,
            prizes: [
                ("一等奖".into(), 500_000_000),
                ("二等奖".into(), 1_000_000),
                ("三等奖".into(), 300_000),
                ("四等奖".into(), 20_000),
                ("五等奖".into(), 1_000),
                ("六等奖".into(), 500),
            ]
            .into_iter()
            .collect(),
            source: "fixture".into(),
            pool: None,
        };
        let next = lab.calendar.next(&prior).unwrap();
        lab.store()?
            .ingest(std::slice::from_ref(&prior), next.freeze_at)?;
        lab.freeze_due(|| next.cutoff_at)?;
        assert_eq!(lab.store()?.archive_count(game)?, 0);
        lab.freeze_due(|| next.freeze_at)?;
        lab.freeze_due(|| next.freeze_at)?;

        let preview = lab
            .preview(
                game,
                game.default_play(),
                Form::Single,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Default,
            )?
            .unwrap();
        assert!(preview.frozen);
        let dantuo = lab
            .preview(
                game,
                game.default_play(),
                Form::DantuoBoth,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Default,
            )?
            .unwrap();
        assert!(dantuo.frozen);
        assert_eq!(dantuo.plan.tickets.len(), 8);
        assert!(dantuo.plan.structure.is_some());
        assert!(dantuo.plan.version.ends_with("-adaptive-v1"));
        let sizing =
            games::forms::sizing::prepare(game, game.default_play(), Form::DantuoBoth, "3:5,0:2")?;
        let custom = lab
            .preview(
                game,
                game.default_play(),
                Form::DantuoBoth,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Custom(&sizing),
            )?
            .unwrap();
        assert!(!custom.frozen);
        assert_eq!(custom.issue.issue, dantuo.issue.issue);
        assert_eq!(custom.plan.tickets.len(), 20);
        assert_eq!(custom.plan.cost, 4000);
        let snapshot = lab.store()?.archive(game, &next.issue)?.unwrap();
        let under_fifty: Vec<_> = snapshot
            .archive
            .capture
            .plans
            .iter()
            .filter(|plan| plan.form == Form::MultipleBoth && plan.budget_limits.contains(&5000))
            .collect();
        assert_eq!(under_fifty.len(), Role::ALL.len());
        assert!(
            under_fifty
                .iter()
                .all(|plan| plan.cost == 4200 && plan.tickets.len() == 21)
        );
        let tiers = budgets::list(game, game.default_play(), Form::DantuoBoth)?;
        let alternate = tiers
            .iter()
            .find(|budget| !budget.option.is_default)
            .unwrap();
        let preview_at_cost = lab
            .preview(
                game,
                game.default_play(),
                Form::DantuoBoth,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Budget(alternate),
            )?
            .unwrap();
        assert!(preview_at_cost.frozen);
        let frozen_plan = snapshot
            .archive
            .capture
            .plans
            .iter()
            .find(|plan| {
                plan.form == Form::DantuoBoth
                    && plan.role == Role::Primary
                    && plan.cost == alternate.option.cost
            })
            .unwrap();
        assert_eq!(preview_at_cost.plan.tickets, frozen_plan.tickets);
        assert_eq!(
            snapshot.archive.capture.input_revisions.get("2026137"),
            Some(&1)
        );
        assert_eq!(
            snapshot.archive.capture.plans.len(),
            3 * games::forms::options(game, game.default_play())
                .into_iter()
                .map(|(form, _)| budgets::list(game, game.default_play(), form)
                    .map(|plans| plans.len()))
                .collect::<anyhow::Result<Vec<_>>>()?
                .into_iter()
                .sum::<usize>()
        );
        assert_eq!(lab.store()?.archive_count(Game::Dlt)?, 0);

        let ticket = &preview.plan.tickets[0];
        let result = Draw {
            issue: next.issue.clone(),
            date: next.date,
            main: ticket.main.clone(),
            extra: ticket.extra.clone(),
            ..prior
        };
        lab.store()?.ingest(&[result], next.draw_at)?;
        let live = lab.compare(
            game,
            game.default_play(),
            ReviewScope::Archived {
                form: Form::Single,
                cost: None,
            },
            20,
        )?;
        assert_eq!(live.qualified, 1);
        assert_eq!(live.metrics.len(), 3);
        assert_eq!(live.metrics[0].win_issues, 1);
        let form = Form::DantuoBoth;
        let structured = lab.compare(
            game,
            game.default_play(),
            ReviewScope::Archived { form, cost: None },
            20,
        )?;
        assert_eq!(structured.rows.len(), 1);
        assert!(
            structured.rows[0]
                .results
                .iter()
                .all(|result| result.ticket_count == 8 && result.cost == 1600)
        );
        let options = budgets::list(game, game.default_play(), form)?;
        for budget in options.iter().filter(|budget| !budget.option.is_default) {
            let cost = budget.option.cost;
            let comparison = lab.compare(
                game,
                game.default_play(),
                ReviewScope::Archived {
                    form,
                    cost: Some(cost),
                },
                20,
            )?;
            assert_eq!(comparison.rows.len(), 1);
            for (index, result) in comparison.rows[0].results.iter().enumerate() {
                assert_eq!(result.role, Role::ALL[index]);
                assert_eq!(result.cost, cost);
                assert_eq!(result.ticket_count, budget.option.ticket_count);
            }
        }
        let no_match = lab.compare(
            game,
            game.default_play(),
            ReviewScope::Archived {
                form,
                cost: Some(1),
            },
            20,
        )?;
        assert!(no_match.rows.is_empty());
        assert_eq!(
            lab.store()?.archive_rows(game, 20)?[0].frozen_at,
            next.freeze_at
        );
        let default = budgets::list(game, game.default_play(), Form::Single)?.remove(0);
        assert!(
            lab.compare(
                game,
                game.default_play(),
                ReviewScope::Historical(default),
                20
            )?
            .rows
            .is_empty()
        );
        assert_eq!(
            lab.store()?
                .archive(game, &next.issue)?
                .unwrap()
                .archive
                .digest,
            snapshot.archive.digest
        );
        Ok(())
    }

    #[test]
    fn the_four_new_games_freeze_and_settle_under_their_own_rules() -> anyhow::Result<()> {
        let lab = lab_fixture()?;
        let samples = [
            (
                Game::Pl3,
                "26319",
                "2026-11-29",
                vec![9, 7, 2],
                vec![],
                None,
                "直选",
            ),
            (
                Game::Pl5,
                "26319",
                "2026-11-29",
                vec![9, 7, 2, 7, 7],
                vec![],
                None,
                "一等奖",
            ),
            (
                Game::Qxc,
                "26137",
                "2026-11-29",
                vec![1, 7, 5, 3, 3, 4],
                vec![12],
                None,
                "一等奖",
            ),
            (
                Game::Qlc,
                "2026137",
                "2026-11-27",
                vec![2, 5, 6, 8, 16, 19, 28],
                vec![],
                Some(25),
                "一等奖",
            ),
        ];
        for (game, label, date, main, extra, special, grade) in samples {
            let prior = Draw {
                game,
                issue: label.into(),
                date: date.parse()?,
                main,
                extra,
                special,
                prizes: [(grade.into(), 50_000)].into_iter().collect(),
                pool: None,
                source: "fixture".into(),
            };
            let issue = lab.calendar.next(&prior).unwrap();
            lab.store()?
                .ingest(std::slice::from_ref(&prior), issue.freeze_at)?;
            lab.freeze_game(game, || issue.freeze_at)?;
            let play = game.default_play();
            let preview = lab
                .preview(
                    game,
                    play,
                    Form::Single,
                    ARCHIVE_TICKETS,
                    Role::Primary,
                    PreviewSizing::Default,
                )?
                .unwrap();
            assert!(preview.frozen);
            let ticket = &preview.plan.tickets[0];
            let special = if game == Game::Qlc {
                (1..=30).find(|n| !ticket.main.contains(n))
            } else {
                None
            };
            let draw = Draw {
                issue: issue.issue.clone(),
                date: issue.date,
                main: ticket.main.clone(),
                extra: ticket.extra.clone(),
                special,
                ..prior
            };
            lab.store()?.ingest(&[draw], issue.draw_at)?;
            let detail = lab.store()?.archive(game, &issue.issue)?.unwrap();
            assert_eq!(
                detail.archive.capture.rule_version,
                game.version(&issue.issue)
            );
            let result = detail
                .results
                .iter()
                .find(|outcome| {
                    outcome.play == play
                        && outcome.form == Form::Single
                        && outcome.role == Role::Primary
                })
                .unwrap();
            assert_eq!(result.outcomes[0].grade.as_deref(), Some(grade));
            assert_eq!(result.outcomes[0].prize, Some(50_000));
        }
        assert_eq!(lab.store()?.archive_count(Game::Ssq)?, 0);
        Ok(())
    }
}
