use crate::{
    domain::{BankerHits, Capture, Draw, Form, Game, Issue, Money, Plan, PlanResult, Role, digest},
    games::{
        self, ARCHIVE_TICKETS, Request,
        forms::sizing::{
            Selection, bankers,
            budgets::{self, Budget},
            retention, ssq,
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
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::Path,
    sync::{Arc, Mutex, MutexGuard},
    time::Duration,
};

pub const MAX_REPLAY: usize = 50;

fn plan_history(game: Game, form: Form) -> usize {
    match game {
        Game::Ssq | Game::Dlt | Game::Qlc if form.is_dantuo() => {
            games::forms::banker_trial::HISTORY
        }
        Game::Ssq => games::SSQ_HISTORY,
        Game::Kl8 if form != Form::Single => games::forms::KL8_HISTORY,
        _ => 90,
    }
}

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

#[derive(PartialEq)]
struct ComparisonKey {
    game: Game,
    play: String,
    form: Form,
    cost: Option<Money>,
    historical: bool,
    limit: usize,
    revisions: usize,
    archives: usize,
}

type ComparisonSlot = Arc<Mutex<Option<Arc<Comparison>>>>;

pub struct Lab {
    comparisons: Mutex<VecDeque<(ComparisonKey, ComparisonSlot)>>,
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
            comparisons: Mutex::default(),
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
                let result = lab.refresh_game(game).await;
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

    async fn refresh_game(self: &Arc<Self>, game: Game) -> anyhow::Result<usize> {
        let lab = self.clone();
        let (count, _) =
            tokio::task::spawn_blocking(move || lab.store()?.draw_counts(game)).await??;
        let regular = match (game, count < 100) {
            (Game::Qlc, true) => 100,
            (Game::Qlc, false) => 50,
            (_, true) => 120,
            (_, false) => 35,
        };
        let backfill = plan_history(game, Form::Dantuo) + MAX_REPLAY;
        let draws =
            if matches!(game, Game::Kl8 | Game::Ssq | Game::Dlt | Game::Qlc) && count < backfill {
                match self.official.history(game, backfill).await {
                    Ok(draws) => draws,
                    Err(error) => {
                        eprintln!("{}历史补录失败，继续同步近期数据 {error:#}", game.name());
                        self.official.history(game, regular).await?
                    }
                }
            } else {
                self.official.history(game, regular).await?
            };
        let lab = self.clone();
        tokio::task::spawn_blocking(move || lab.store()?.ingest(&draws, Utc::now())).await?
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
                            .map(|(form, label)| FormOption {
                                id: form,
                                label,
                                recommendation_block: games::forms::recommendation_block(
                                    game, &id, form,
                                ),
                            })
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
        if let Some(reason) = games::forms::recommendation_block(game, play, form) {
            anyhow::bail!(reason);
        }
        let history = self.history(game, plan_history(game, form))?;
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
            if let Some(index) = capture.plans.iter().position(|plan| {
                plan.play == play
                    && plan.form == form
                    && plan.role == role
                    && (form == Form::Single
                        || plan.version.ends_with(games::forms::STRUCTURED_VERSION))
                    && cost.map_or(!plan.extra_budget, |cost| cost == plan.cost)
            }) {
                let mut plans = capture.plans;
                let plan = plans.swap_remove(index);
                let tier = retention::adjacent(&plans, &plan)
                    .and_then(|low| retention::compare(low, &plan, None));
                return Ok(Some(Preview {
                    tier,
                    ssq_choices: vec![],
                    banker_choices: vec![],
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
        let tier = if matches!(sizing, PreviewSizing::Custom(_)) {
            None
        } else {
            retention::previous(&request, &plan)?
                .and_then(|low| retention::compare(&low, &plan, None))
        };
        Ok(Some(Preview {
            tier,
            banker_choices: bankers::choices(game, &plan)?,
            ssq_choices: if game == Game::Ssq && form != Form::Single {
                ssq::choices(&plan)?
            } else {
                vec![]
            },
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
        // Only load the full strategy history when a freeze is due.
        let Some(latest) = self.store()?.history(game, 1)?.pop() else {
            return Ok(());
        };
        let Some(issue) = self.calendar.next(&latest.draw) else {
            return Ok(());
        };
        if at < issue.freeze_at
            || at >= issue.cutoff_at
            || self.store()?.already_frozen(game, &issue.issue)?
        {
            return Ok(());
        }

        let records = self
            .store()?
            .history(game, plan_history(game, Form::Dantuo))?;
        if records
            .first()
            .is_none_or(|r| r.draw.issue != latest.draw.issue)
        {
            return Ok(());
        }
        let input_revisions = records
            .iter()
            .map(|row| (row.draw.issue.clone(), row.revision))
            .collect();
        let history: Vec<_> = records.into_iter().rev().map(|row| row.draw).collect();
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
                        history: &history[history.len().saturating_sub(plan_history(game, form))..],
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
            input_issue: latest.draw.issue,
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
    ) -> anyhow::Result<Arc<Comparison>> {
        let (form, cost, historical) = match &scope {
            ReviewScope::Historical(budget) => (budget.form, Some(budget.option.cost), true),
            ReviewScope::Archived { form, cost } => (*form, *cost, false),
        };
        // Draws and archives are append-only. A correction adds a revision even
        // when the latest issue number stays the same.
        let key = {
            let db = self.store()?;
            ComparisonKey {
                game,
                play: play.to_owned(),
                form,
                cost,
                historical,
                limit,
                revisions: db.draw_counts(game)?.1,
                archives: if historical {
                    0
                } else {
                    db.archive_count(game)?
                },
            }
        };
        let slot = {
            let mut cache = self.comparisons.lock().unwrap();
            if let Some((_, entry)) = cache.iter().find(|(k, _)| *k == key) {
                entry.clone()
            } else {
                let entry = ComparisonSlot::default();
                cache.push_front((key, entry.clone()));
                cache.truncate(64);
                entry
            }
        };
        // Coalesce identical requests without holding the database or global cache lock.
        let mut cached = slot.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(result) = cached.as_ref() {
            return Ok(result.clone());
        }
        let result = Arc::new(self.compute_comparison(game, play, scope, limit)?);
        *cached = Some(result.clone());
        Ok(result)
    }

    fn compute_comparison(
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
                let window = plan_history(game, budget.form);
                let history = self.history(game, limit + window)?;
                let first = history.len().saturating_sub(limit).max(MIN_REPLAY_HISTORY);
                for index in first..history.len() {
                    let draw = &history[index];
                    let start = index.saturating_sub(window);
                    let request =
                        replay_request(play, Role::Baseline, draw, &history[start..index]);
                    let budget = budget.resolve(&request)?;
                    let resolve = |role| {
                        let request = Request { role, ..request };
                        let plan = budget.generate(&request)?;
                        Ok::<_, anyhow::Error>(games::settle(game, &plan, draw))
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
        let window = plan_history(game, budget.form);
        let mut records = self.store()?.history(game, limit + window)?;
        records.reverse();
        let first = records.len().saturating_sub(limit).max(MIN_REPLAY_HISTORY);
        let Some(index) = (first..records.len()).find(|&i| records[i].draw.issue == issue) else {
            return Ok(None);
        };
        let draw = records[index].clone();
        let history: Vec<_> = records
            .into_iter()
            .take(index)
            .skip(index.saturating_sub(window))
            .map(|row| row.draw)
            .collect();
        let request = replay_request(play, role, &draw.draw, &history);
        let plan = budget.resolve(&request)?.generate(&request)?;
        let lower = retention::previous(&request, &plan)?;
        let result = games::settle(game, &plan, &draw.draw);
        let tier = lower.and_then(|low| {
            let settled = games::settle(game, &low, &draw.draw);
            retention::compare(&low, &plan, Some(&settled))
        });
        Ok(Some(ReplayDetail {
            tier,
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
#[serde(rename_all = "camelCase")]
struct FormOption {
    id: Form,
    #[serde(skip_serializing_if = "Option::is_none")]
    recommendation_block: Option<&'static str>,
    label: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub banker_choices: Vec<bankers::Choice>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ssq_choices: Vec<ssq::Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<retention::Tier>,
    pub issue: Issue,
    pub input_issue: String,
    pub plan: Plan,
    pub frozen: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplayDetail {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<retention::Tier>,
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
            results: results.into_iter().map(ComparisonValue::from).collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComparisonValue {
    #[serde(skip_serializing_if = "Option::is_none")]
    bankers: Option<BankerHits>,
    #[serde(skip_serializing_if = "Option::is_none")]
    banker_trial: Option<crate::domain::TrialResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lower_wins: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    lower_prize: Option<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retention: Option<crate::domain::Retention<ComparisonValue>>,
    role: Role,
    version: String,
    wins: usize,
    positive_wins: usize,
    largest_ticket_prize: Option<Money>,
    cost: u64,
    prize: Option<u64>,
    covered_main: usize,
    best_main: usize,
    best_extra: usize,
    ticket_count: usize,
}

impl From<PlanResult> for ComparisonValue {
    fn from(result: PlanResult) -> Self {
        Self {
            bankers: result.bankers,
            banker_trial: result.banker_trial,
            lower_wins: result.lower_wins,
            lower_prize: result.lower_prize,
            retention: result.retention.map(|pair| crate::domain::Retention {
                lower_count: pair.lower_count,
                kept: pair.kept,
                independent_kept: pair.independent_kept,
                alternative: pair.alternative.map(|alt| Box::new(Self::from(*alt))),
            }),
            role: result.role,
            version: result.version,
            wins: result.wins,
            positive_wins: result
                .outcomes
                .iter()
                .filter(|outcome| outcome.grade.is_some() && outcome.main + outcome.extra > 0)
                .count(),
            largest_ticket_prize: result
                .outcomes
                .iter()
                .filter_map(|outcome| outcome.prize)
                .max()
                .filter(|&prize| prize > 0),
            cost: result.cost,
            prize: result.prize,
            covered_main: result.covered_main,
            best_main: result.best_main,
            best_extra: result.best_extra,
            ticket_count: result.outcomes.len(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ComparisonMetrics {
    role: Role,
    version: String,
    draws: usize,
    win_issues: usize,
    positive_win_issues: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    bankers: Option<BankerMetrics>,
    break_even_issues: usize,
    largest_period_prize: Option<PrizePeak>,
    largest_ticket_prize: Option<PrizePeak>,
    cost: u64,
    prize: u64,
    paired_mean_delta: Option<f64>,
    paired_interval: Option<[f64; 2]>,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct BankerMetrics {
    draws: usize,
    total: usize,
    hits: usize,
    all_hit: usize,
    missed: usize,
    positive_wins: usize,
    zero_only_wins: usize,
    break_even: usize,
}

fn banker_metrics(values: &[&ComparisonValue]) -> Option<BankerMetrics> {
    let mut totals = BankerMetrics::default();
    for value in values {
        let Some(bankers) = value.bankers else {
            continue;
        };
        if bankers.total == 0 {
            continue;
        }
        totals.draws += 1;
        totals.total += bankers.total;
        totals.hits += bankers.hits;
        totals.all_hit += usize::from(bankers.hits == bankers.total);
        if bankers.hits == 0 {
            totals.missed += 1;
            totals.positive_wins += usize::from(value.positive_wins > 0);
            totals.zero_only_wins += usize::from(value.wins > 0 && value.positive_wins == 0);
            totals.break_even += usize::from(value.prize.is_some_and(|n| n >= value.cost));
        }
    }
    (totals.draws > 0).then_some(totals)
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
                bankers: banker_metrics(&values),
                version: values[0].version.clone(),
                draws,
                cost: values.iter().map(|value| value.cost).sum(),
                prize: values.iter().map(|value| value.prize.unwrap()).sum(),
                win_issues: values.iter().filter(|value| value.wins > 0).count(),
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
            comparisons: Mutex::default(),
        })
    }

    #[test]
    fn banker_misses_separate_zero_only_prizes_from_positive_hits() -> anyhow::Result<()> {
        let request = Request {
            game: Game::Kl8,
            issue: "2026340",
            play: "pick7",
            count: ARCHIVE_TICKETS,
            role: Role::Primary,
            sample: 0,
            history: &[],
        };
        let plan = games::forms::generate_form(&request, Form::Dantuo)?;
        let zone = &plan.structure.as_ref().unwrap().zones[0];
        let settle = |mut main: Vec<u8>| {
            main.extend(
                (1..=80)
                    .filter(|n| !zone.fixed.contains(n) && !zone.pool.contains(n))
                    .take(20 - main.len()),
            );
            main.sort_unstable();
            let draw = Draw {
                game: request.game,
                issue: request.issue.into(),
                date: "2026-12-20".parse().unwrap(),
                main,
                extra: vec![],
                special: None,
                pool: None,
                source: "fixture".into(),
                prizes: [("x7z0".into(), 200), ("x7z4".into(), 2000)]
                    .into_iter()
                    .collect(),
            };
            draw.validate().unwrap();
            ComparisonValue::from(games::settle(draw.game, &plan, &draw))
        };
        let zero_only = settle(vec![]);
        let positive = settle(zone.pool[..4].to_vec());
        let all_drag = settle(zone.pool.clone());
        assert_eq!((all_drag.covered_main, all_drag.best_main), (5, 4));
        let no_prize = settle(zone.pool[..2].to_vec());
        let hit = settle(zone.fixed.clone());
        let metrics = banker_metrics(&[&zero_only, &positive, &no_prize, &hit]).unwrap();
        assert_eq!((metrics.draws, metrics.missed), (4, 3));
        assert_eq!(metrics.all_hit, 1);
        assert_eq!(metrics.total, 4 * zone.fixed.len());
        assert_eq!(metrics.hits, zone.fixed.len());
        assert_eq!(
            (
                metrics.positive_wins,
                metrics.zero_only_wins,
                metrics.break_even
            ),
            (1, 1, 2)
        );
        Ok(())
    }

    #[test]
    fn comparisons_cache_by_scope_and_invalidate_on_corrections() -> anyhow::Result<()> {
        let lab = lab_fixture()?;
        let game = Game::Fc3d;
        let replay = |limit| {
            let budget = budgets::list(game, "direct", Form::Single)?.remove(0);
            lab.compare(game, "direct", ReviewScope::Historical(budget), limit)
        };
        let first = replay(20)?;
        assert!(Arc::ptr_eq(&first, &replay(20)?));
        assert!(!Arc::ptr_eq(&first, &replay(30)?));
        let mut draw = Draw {
            game,
            issue: "2026321".into(),
            date: "2026-12-01".parse()?,
            main: vec![1, 2, 3],
            extra: vec![],
            special: None,
            prizes: BTreeMap::new(),
            source: "fixture".into(),
            pool: None,
        };
        lab.store()?
            .ingest(std::slice::from_ref(&draw), Utc::now())?;
        let latest = replay(20)?;
        assert!(!Arc::ptr_eq(&first, &latest));
        draw.main.reverse();
        lab.store()?.ingest(&[draw], Utc::now())?;
        assert!(!Arc::ptr_eq(&latest, &replay(20)?));
        Ok(())
    }

    #[test]
    fn ssq_preview_freeze_and_replay_share_the_same_vote_window() -> anyhow::Result<()> {
        let lab = lab_fixture()?;
        let game = Game::Ssq;
        let end = NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let history: Vec<_> = (0..=games::forms::banker_trial::HISTORY as u64)
            .rev()
            .map(|offset| end - chrono::Days::new(offset))
            .map(|date| {
                let mut main: Vec<_> = (0..6)
                    .map(|i| (1 + (date.ordinal() + i * 5) % 33) as u8)
                    .collect();
                main.sort_unstable();
                Draw {
                    game,
                    issue: game.issue_for(date.year(), date.ordinal()),
                    date,
                    main,
                    extra: vec![(1 + date.ordinal() % 16) as u8],
                    special: None,
                    prizes: BTreeMap::new(),
                    source: "fixture".into(),
                    pool: None,
                }
            })
            .collect();
        let latest = history.last().unwrap();
        let next = lab.calendar.next(latest).unwrap();
        lab.store()?.ingest(&history, next.freeze_at)?;
        let preview = |form| {
            lab.preview(
                game,
                "standard",
                form,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Default,
            )
            .map(|value| value.unwrap())
        };
        let single = preview(Form::Single)?;
        let banker = preview(Form::DantuoBoth)?;
        assert!(single.plan.trace.banker_trial.is_none());
        assert!(banker.plan.trace.banker_trial.is_some());
        assert!(single.ssq_choices.is_empty());
        assert!(
            banker
                .ssq_choices
                .iter()
                .any(|c| c.form == Form::DantuoBoth && c.fixed == 3 && c.blues == 2 && !c.preset)
        );
        assert!(
            banker
                .ssq_choices
                .iter()
                .any(|c| c.form == Form::DantuoBoth && c.fixed == 5 && c.blues == 2 && c.preset)
        );
        assert_eq!(single.plan.trace.sample_size, Some(games::SSQ_HISTORY));
        assert_eq!(banker.plan.trace.sample_size, single.plan.trace.sample_size);
        assert!(
            single
                .plan
                .trace
                .main_ranks
                .iter()
                .all(|r| r.votes.is_some())
        );
        assert!(!single.frozen && !banker.frozen);
        lab.freeze_game(game, || next.freeze_at)?;
        let drawn = Draw {
            issue: next.issue.clone(),
            date: next.date,
            ..latest.clone()
        };
        let plans = [single.plan, banker.plan];
        for plan in &plans {
            let frozen = preview(plan.form)?;
            assert!(frozen.frozen);
            assert!(frozen.ssq_choices.is_empty());
            assert_eq!(
                serde_json::to_value(plan)?,
                serde_json::to_value(frozen.plan)?
            );
        }
        lab.store()?.ingest(&[drawn], next.draw_at)?;
        for plan in plans {
            let budget = budgets::list(game, "standard", plan.form)?
                .into_iter()
                .find(|b| b.option.is_default)
                .unwrap();
            let detail = lab
                .replay(game, &next.issue, "standard", &budget, Role::Primary, 10)?
                .unwrap();
            assert_eq!(
                serde_json::to_value(plan)?,
                serde_json::to_value(detail.plan)?
            );
        }
        Ok(())
    }

    #[test]
    fn preview_freeze_and_replay_match_for_kl8_singles_bankers_and_multiples() -> anyhow::Result<()>
    {
        let lab = lab_fixture()?;
        let game = Game::Kl8;
        let end = NaiveDate::from_ymd_opt(2026, 12, 13).unwrap();
        let history = (0..1031)
            .rev()
            .map(|offset| end - chrono::Days::new(offset))
            .map(|date| Draw {
                game,
                issue: game.issue_for(date.year(), date.ordinal()),
                date,
                main: {
                    let mut numbers: Vec<_> = (0..20)
                        .map(|k| 1 + ((date.ordinal() * 3 + k) % 80) as u8)
                        .collect();
                    numbers.sort_unstable();
                    numbers
                },
                extra: vec![],
                special: None,
                prizes: BTreeMap::new(),
                source: "fixture".into(),
                pool: None,
            })
            .collect::<Vec<_>>();
        let next = lab.calendar.next(history.last().unwrap()).unwrap();
        lab.store()?.ingest(&history, next.freeze_at)?;
        let single = |play: &str| {
            lab.preview(
                game,
                play,
                Form::Single,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Default,
            )
        };
        let nine = single("pick9")?.unwrap();
        let ten = single("pick10")?.unwrap();
        assert!(!nine.frozen && !ten.frozen);
        for (small, large) in nine.plan.tickets.iter().zip(&ten.plan.tickets) {
            assert!(small.main.iter().all(|n| large.main.contains(n)));
        }
        let budget = budgets::list(game, "pick10", Form::Dantuo)?.pop().unwrap();
        let preview = || {
            lab.preview(
                game,
                "pick10",
                Form::Dantuo,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Budget(&budget),
            )
        };
        let multiple = budgets::list(game, "pick5", Form::Multiple)?.remove(1);
        let rotation_preview = || {
            lab.preview(
                game,
                "pick5",
                Form::Multiple,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Budget(&multiple),
            )
        };
        let rotation = rotation_preview()?.unwrap();
        assert!(!rotation.frozen);
        assert_eq!(rotation.plan.trace.reverse_overlap, None);
        assert_eq!(rotation.plan.trace.sample_size, Some(1030));
        let experimental = lab
            .preview(
                game,
                "pick10",
                Form::Dantuo,
                ARCHIVE_TICKETS,
                Role::Challenger,
                PreviewSizing::Budget(&budget),
            )?
            .unwrap();
        assert!(
            experimental
                .plan
                .version
                .starts_with("kl8-bands-distinct-v3-")
        );
        assert_eq!(experimental.plan.trace.sample_size, None);
        assert!(
            rotation
                .plan
                .version
                .starts_with("kl8-lottery-rotation-v1-")
        );

        let live = preview()?.unwrap();
        assert!(!live.frozen);
        assert!(live.plan.version.starts_with("kl8-progressive-bankers-v1-"));
        assert_eq!(live.plan.trace.sample_size, Some(1030));
        assert!(live.tier.is_some());
        assert!(live.plan.base_count.is_none() && live.plan.retention.is_none());
        let request = Request {
            game,
            issue: &next.issue,
            play: "pick10",
            count: ARCHIVE_TICKETS,
            role: Role::Primary,
            sample: 0,
            history: &history,
        };
        let expected = serde_json::to_value(budget.resolve(&request)?.generate(&request)?)?;
        assert_eq!(serde_json::to_value(&live.plan)?, expected);
        lab.freeze_game(game, || next.freeze_at)?;
        for plan in [&nine.plan, &ten.plan] {
            let stored = single(&plan.play)?.unwrap();
            assert!(stored.frozen);
            assert_eq!(
                serde_json::to_value(&stored.plan)?,
                serde_json::to_value(plan)?
            );
        }
        let rotation_frozen = rotation_preview()?.unwrap();
        assert!(rotation_frozen.frozen);
        assert_eq!(rotation_frozen.plan.tickets, rotation.plan.tickets);
        assert_eq!(rotation_frozen.plan.trace.sample_size, Some(1030));
        let bankers = lab
            .preview(
                game,
                "pick10",
                Form::Dantuo,
                ARCHIVE_TICKETS,
                Role::Challenger,
                PreviewSizing::Budget(&budget),
            )?
            .unwrap();
        assert!(bankers.frozen);
        assert_eq!(bankers.plan.tickets, experimental.plan.tickets);
        let frozen = preview()?.unwrap();
        assert!(frozen.frozen);
        assert_eq!(serde_json::to_value(&frozen.plan)?, expected);
        assert_eq!(
            serde_json::to_value(live.tier)?,
            serde_json::to_value(frozen.tier)?
        );
        let capture = lab
            .store()?
            .archive(game, &next.issue)?
            .unwrap()
            .archive
            .capture;
        assert_eq!(capture.input_revisions.len(), 1030);
        assert!(capture.plans.iter().all(|p| p.base_count.is_none()
            && p.retention.is_none()
            && !(p.play == "pick2" && p.form.is_dantuo())));

        let mut main = frozen.plan.tickets[0].main.clone();
        for n in 1..=80 {
            if main.len() == 20 {
                break;
            }
            if !main.contains(&n) {
                main.push(n);
            }
        }
        main.sort_unstable();
        let mut draw = Draw {
            issue: next.issue.clone(),
            date: next.date,
            main,
            ..history[0].clone()
        };
        lab.store()?
            .ingest(std::slice::from_ref(&draw), next.draw_at)?;
        for plan in [&nine.plan, &ten.plan] {
            let single_budget = budgets::list(game, &plan.play, Form::Single)?
                .pop()
                .unwrap();
            let replay = lab
                .replay(
                    game,
                    &next.issue,
                    &plan.play,
                    &single_budget,
                    Role::Primary,
                    10,
                )?
                .unwrap();
            assert_eq!(
                serde_json::to_value(&replay.plan)?,
                serde_json::to_value(plan)?
            );
        }
        let scope = || ReviewScope::Archived {
            form: Form::Dantuo,
            cost: Some(budget.option.cost),
        };
        let replayed = lab
            .replay(game, &next.issue, "pick5", &multiple, Role::Primary, 10)?
            .unwrap();
        assert_eq!(replayed.plan.tickets, rotation.plan.tickets);
        let replayed_bankers = lab
            .replay(game, &next.issue, "pick10", &budget, Role::Challenger, 10)?
            .unwrap();
        assert_eq!(replayed_bankers.plan.tickets, experimental.plan.tickets);
        let paired = lab.compare(
            game,
            "pick5",
            ReviewScope::Archived {
                form: Form::Multiple,
                cost: Some(multiple.option.cost),
            },
            10,
        )?;
        assert_eq!(
            paired.rows[0].results[0].best_main,
            replayed.result.best_main
        );
        assert_eq!(paired.rows[0].results[0].version, rotation.plan.version);
        let pending = lab.compare(game, "pick10", scope(), 10)?;
        assert!(pending.rows[0].results[0].prize.is_none());
        draw.prizes = (0..=10).map(|hits| (format!("x10z{hits}"), 300)).collect();
        lab.store()?.ingest(&[draw], next.draw_at)?;
        let updated = lab.compare(game, "pick10", scope(), 10)?;
        let original = &updated.rows[0].results[0];
        assert!(original.banker_trial.is_some());
        assert_eq!(
            pending.rows[0].results[0].banker_trial,
            original.banker_trial
        );
        assert!(
            updated.rows[0].results[1..]
                .iter()
                .all(|r| r.banker_trial.is_none())
        );
        assert!(original.wins > 0);
        assert_eq!(original.prize, Some(original.wins as u64 * 300));
        assert!(original.retention.is_none());
        let replay = lab
            .replay(game, &next.issue, "pick10", &budget, Role::Primary, 10)?
            .unwrap();
        assert_eq!(serde_json::to_value(replay.plan)?, expected);
        assert_eq!(replay.result.banker_trial, original.banker_trial);
        assert_eq!(replay.result.prize, original.prize);
        let historical = lab.compare(game, "pick10", ReviewScope::Historical(budget), 10)?;
        assert_eq!(
            historical.rows.last().unwrap().results[0].banker_trial,
            original.banker_trial
        );
        assert_eq!(
            historical.rows.last().unwrap().results[0].prize,
            original.prize
        );
        Ok(())
    }

    #[test]
    fn legacy_split_archives_still_settle_but_do_not_replace_new_recommendations()
    -> anyhow::Result<()> {
        let lab = lab_fixture()?;
        let game = Game::Ssq;
        let play = "standard";
        let form = Form::MultipleBack;
        let prior = Draw {
            game,
            issue: "2026137".into(),
            date: "2026-11-29".parse()?,
            main: (1..=6).collect(),
            extra: vec![1],
            special: None,
            prizes: BTreeMap::new(),
            source: "fixture".into(),
            pool: None,
        };
        let next = lab.calendar.next(&prior).unwrap();
        lab.store()?
            .ingest(std::slice::from_ref(&prior), next.freeze_at)?;
        let budget = budgets::list(game, play, form)?
            .into_iter()
            .find(|b| b.option.ticket_count == 3)
            .unwrap();
        let preview = || {
            lab.preview(
                game,
                play,
                form,
                ARCHIVE_TICKETS,
                Role::Primary,
                PreviewSizing::Budget(&budget),
            )
        };
        let independent = preview()?.unwrap().plan;
        let mut split = independent.clone();
        split.version = "legacy-grow-v2".into();
        let blues = &mut split.structure.as_mut().unwrap().zones[1].pool;
        let other = (1..=16).find(|n| !blues.contains(n)).unwrap();
        blues.truncate(2);
        blues[0] = other;
        blues.sort_unstable();
        for (ticket, &blue) in split.tickets.iter_mut().zip(blues.iter()) {
            ticket.extra[0] = blue;
        }
        split.base_count = Some(2);
        split.retention = Some(crate::domain::Retention {
            lower_count: 2,
            kept: 2,
            independent_kept: Some(1),
            alternative: Some(Box::new(independent.clone())),
        });
        let draw = Draw {
            issue: next.issue.clone(),
            date: next.date,
            main: split.tickets[2].main.clone(),
            extra: split.tickets[2].extra.clone(),
            ..prior.clone()
        };
        let capture = Capture {
            issue: next.clone(),
            frozen_at: next.freeze_at,
            input_issue: prior.issue,
            input_digest: "fixture".into(),
            input_revisions: BTreeMap::new(),
            rule_version: game.version(&next.issue).into(),
            plans: vec![split],
        };
        assert!(lab.store()?.freeze(capture, next.freeze_at)?);
        let fresh = preview()?.unwrap();
        assert!(!fresh.frozen);
        assert_eq!(
            serde_json::to_value(fresh.plan)?,
            serde_json::to_value(independent)?
        );
        lab.store()?.ingest(&[draw], next.draw_at)?;
        let archived = lab.store()?.archive(game, &next.issue)?.unwrap();
        assert_eq!(archived.archive.capture.plans[0].base_count, Some(2));
        let result = &archived.results[0];
        assert_eq!(result.outcomes[2].grade.as_deref(), Some("一等奖"));
        assert!(result.retention.as_ref().unwrap().alternative.is_some());
        Ok(())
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
        assert!(dantuo.plan.version.ends_with("-adaptive-pool-v2"));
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
        let expanded: Vec<_> = snapshot
            .archive
            .capture
            .plans
            .iter()
            .filter(|plan| plan.form == Form::MultipleBoth && plan.cost == 4200)
            .collect();
        assert_eq!(expanded.len(), Role::ALL.len());
        assert!(
            expanded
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
        let mut compact = lab.store()?.archive(game, &next.issue)?.unwrap();
        let selection = crate::ArchiveQuery {
            compact: true,
            form: Some(Form::DantuoBoth),
            role: Some(Role::Challenger),
            cost: Some(alternate.option.cost),
            play: None,
        };
        let (menu, _) = crate::select_plan(&mut compact, &selection).ok().unwrap();
        assert_eq!(menu.len() * 3, snapshot.archive.capture.plans.len());
        assert_eq!(compact.archive.digest, snapshot.archive.digest);
        assert_eq!(compact.archive.capture.plans.len(), 1);
        assert_eq!(compact.results.len(), 1);
        assert_eq!(compact.results[0].role, Role::Challenger);
        assert_eq!(compact.results[0].cost, alternate.option.cost);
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
