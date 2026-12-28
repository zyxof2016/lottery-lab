mod calculator;
mod domain;
mod games;
mod ledger;
mod official;
mod service;
mod store;
mod validation;

use axum::{
    Json, Router,
    extract::{Path, Query, State},
    http::{StatusCode, Uri, header::CACHE_CONTROL},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use domain::{Diagnosis, Form, Game, Money, Plan, Role};
use games::forms::{
    manual::{self, EntryNumbers},
    sizing::{
        self,
        budgets::{self, Budget},
        retention,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use service::{Lab, PreviewSizing, ReviewScope};
use std::{collections::BTreeMap, net::SocketAddr, path::PathBuf, sync::Arc};
use tower_http::services::ServeDir;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let database =
        PathBuf::from(std::env::var("LOTTERY_DATA_DIR").unwrap_or_else(|_| "data".into()));
    let web = PathBuf::from(std::env::var("LOTTERY_WEB_DIR").unwrap_or_else(|_| "web/dist".into()));
    let bind: SocketAddr = std::env::var("LOTTERY_BIND")
        .unwrap_or_else(|_| "127.0.0.1:4174".into())
        .parse()?;
    let lab = Lab::new(&database)?;
    lab.start_scheduler();

    let api = Router::new()
        .route("/health", get(|| async { Json(json!({"ok": true})) }))
        .route("/overview", get(overview))
        .route("/draws", get(draws))
        .route("/calculator", get(calculator_options).post(calculate_prize))
        .route("/ledger/check", post(ledger_check))
        .route("/preview", get(preview))
        .route("/preview/sizing", get(preview_sizing))
        .route("/preview/kl8-coverage", get(kl8_coverage))
        .route("/archives", get(archives))
        .route("/archives/budgets", get(archive_budgets))
        .route("/archives/{game}/{issue}", get(archive))
        .route("/compare", get(comparison))
        .route("/replay/{game}/{issue}", get(replay))
        .route("/sync", post(sync))
        .with_state(lab);
    let app = Router::new()
        .fallback_service(ServeDir::new(web))
        .layer(axum::middleware::map_response(static_headers))
        .nest("/api", api);
    let listener = tokio::net::TcpListener::bind(bind).await?;
    println!("Lottery Lab · http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

async fn static_headers(uri: Uri, mut response: Response) -> Response {
    if response.status().is_success() || response.status() == StatusCode::NOT_MODIFIED {
        // Vite emits content-hashed bundles and fonts in /assets.
        let policy = if uri.path().starts_with("/assets/") {
            "public, max-age=31536000, immutable"
        } else {
            "no-cache"
        };
        response
            .headers_mut()
            .insert(CACHE_CONTROL, policy.parse().unwrap());
    }
    response
}

struct ApiError(StatusCode, String);
type ApiResult = Result<Response, ApiError>;

async fn blocking(work: impl FnOnce() -> ApiResult + Send + 'static) -> ApiResult {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(anyhow::Error::from)?
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

impl From<anyhow::Error> for ApiError {
    fn from(error: anyhow::Error) -> Self {
        eprintln!("API 错误: {error:#}");
        Self(
            StatusCode::INTERNAL_SERVER_ERROR,
            "处理失败，请稍后重试。".into(),
        )
    }
}

#[derive(Deserialize)]
struct GameQuery {
    game: Game,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct PlanQuery {
    game: Game,
    play: Option<String>,
    form: Option<Form>,
    count: Option<usize>,
    role: Option<Role>,
    sizes: Option<String>,
    cost: Option<Money>,
}

#[derive(Deserialize)]
struct SizingQuery {
    game: Game,
    play: Option<String>,
    form: Form,
}

#[derive(Deserialize)]
struct ArchiveBudgetQuery {
    #[serde(flatten)]
    sizing: SizingQuery,
    #[serde(default)]
    archived: bool,
}

#[derive(Deserialize)]
struct CompareQuery {
    game: Game,
    play: Option<String>,
    form: Option<Form>,
    cost: Option<Money>,
    historical: Option<bool>,
    limit: Option<usize>,
}

#[derive(Deserialize)]
struct ReplayQuery {
    play: Option<String>,
    form: Option<Form>,
    cost: Option<Money>,
    role: Option<Role>,
    limit: Option<usize>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveExplanation {
    play: String,
    form: Form,
    role: Role,
    cost: Money,
    selection_order: Vec<String>,
    diagnoses: Option<Vec<Diagnosis>>,
}

#[derive(Default, Deserialize)]
struct ArchiveQuery {
    #[serde(default)]
    compact: bool,
    play: Option<String>,
    form: Option<Form>,
    role: Option<Role>,
    cost: Option<Money>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ArchiveOption {
    play: String,
    form: Form,
    form_label: String,
    cost: Money,
    ticket_count: usize,
    is_default: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    budget_limits: Vec<Money>,
    #[serde(skip_serializing_if = "Option::is_none")]
    preset_label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    zone_label: Option<String>,
}

impl From<&Plan> for ArchiveOption {
    fn from(plan: &Plan) -> Self {
        let structure = plan.structure.as_ref();
        Self {
            play: plan.play.clone(),
            form: plan.form,
            form_label: structure.map_or_else(|| "单式".into(), |s| s.label.clone()),
            cost: plan.cost,
            ticket_count: plan.tickets.len(),
            is_default: !plan.extra_budget,
            budget_limits: plan.budget_limits.clone(),
            preset_label: plan.preset_label.clone(),
            zone_label: structure.filter(|_| plan.form.is_multiple()).map(|s| {
                if let Some(base) = plan.base_count {
                    return format!("原号码组 {base} 注 + 单式 {} 注", plan.tickets.len() - base);
                }
                s.zones
                    .iter()
                    .map(|z| format!("{} {} 个", z.label, z.pool.len()))
                    .collect::<Vec<_>>()
                    .join(" · ")
            }),
        }
    }
}

// Resolve filters against this issue's actual presets, including legacy archives.
fn select_plan(
    detail: &mut store::ArchiveDetail,
    query: &ArchiveQuery,
) -> Result<(Vec<ArchiveOption>, Option<retention::Tier>), ApiError> {
    let capture = &mut detail.archive.capture;
    let options: Vec<_> = capture
        .plans
        .iter()
        .filter(|p| p.role == Role::Primary)
        .map(ArchiveOption::from)
        .collect();
    let play = query
        .play
        .as_deref()
        .filter(|play| options.iter().any(|p| p.play == *play))
        .unwrap_or_else(|| capture.issue.game.default_play());
    let form = query
        .form
        .filter(|form| options.iter().any(|p| p.play == play && p.form == *form))
        .unwrap_or_default();
    let mut budgets = options.iter().filter(|p| p.play == play && p.form == form);
    let choice = budgets
        .clone()
        .find(|p| Some(p.cost) == query.cost)
        .or_else(|| budgets.find(|p| p.is_default))
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "本期没有可用的冻结方案。".into()))?;
    let role = query.role.unwrap_or(Role::Primary);
    let index = capture
        .plans
        .iter()
        .position(|p| p.play == play && p.form == form && p.role == role && p.cost == choice.cost)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "本期没有该策略的冻结方案。".into()))?;
    let plan = &capture.plans[index];
    let tier = retention::adjacent(&capture.plans, plan).and_then(|low| {
        let result = detail.results.iter().find(|r| {
            r.play == low.play
                && r.form == low.form
                && r.role == low.role
                && r.cost == low.cost
                && r.version == low.version
        });
        retention::compare(low, plan, result)
    });
    detail.results.retain(|r| {
        r.play == play
            && r.form == form
            && r.role == role
            && r.cost == choice.cost
            && r.version == plan.version
    });
    capture.plans.swap(0, index);
    capture.plans.truncate(1);
    Ok((options, tier))
}

#[derive(Serialize)]
struct ArchiveView {
    #[serde(skip_serializing_if = "Option::is_none")]
    tier: Option<retention::Tier>,
    #[serde(flatten)]
    detail: store::ArchiveDetail,
    #[serde(skip_serializing_if = "Option::is_none")]
    options: Option<Vec<ArchiveOption>>,
    explanations: Vec<ArchiveExplanation>,
    guides: BTreeMap<String, calculator::Guide>,
}

#[derive(Deserialize)]
struct CalculatorOptions {
    game: Game,
    play: Option<String>,
    form: Option<Form>,
    issue: Option<String>,
}

impl CalculatorOptions {
    fn play(&self) -> &str {
        self.play
            .as_deref()
            .unwrap_or_else(|| self.game.default_play())
    }

    fn schema(&self) -> Result<manual::EntrySchema, ApiError> {
        manual::schema(self.game, self.play(), self.form.unwrap_or_default())
            .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))
    }
}

#[derive(Deserialize)]
struct CalculatorInput {
    #[serde(flatten)]
    options: CalculatorOptions,
    groups: Vec<EntryNumbers>,
    multiplier: Option<u8>,
}

async fn overview(State(lab): State<Arc<Lab>>) -> ApiResult {
    blocking(move || Ok(Json(lab.overview(Utc::now())?).into_response())).await
}

async fn draws(State(lab): State<Arc<Lab>>, Query(query): Query<GameQuery>) -> ApiResult {
    blocking(move || {
        let rows = lab
            .store()?
            .history(query.game, query.limit.unwrap_or(30).clamp(1, 120))?;
        Ok(Json(rows).into_response())
    })
    .await
}

async fn calculator_options(
    State(lab): State<Arc<Lab>>,
    Query(options): Query<CalculatorOptions>,
) -> ApiResult {
    blocking(move || {
        let schema = options.schema()?;
        let draw = match &options.issue {
            Some(issue) => Some(calculator_draw(&lab, options.game, issue)?),
            None => None,
        };
        let guide = calculator::guide(
            options.game,
            options.play(),
            draw.as_ref().map(|row| &row.draw),
        );
        Ok(Json(json!({ "schema": schema, "guide": guide, "draw": draw })).into_response())
    })
    .await
}

fn calculator_draw(lab: &Lab, game: Game, issue: &str) -> Result<store::RecordedDraw, ApiError> {
    lab.store()?
        .draw(game, issue)?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "未找到该期官方开奖。".into()))
}

async fn calculate_prize(
    State(lab): State<Arc<Lab>>,
    Json(input): Json<CalculatorInput>,
) -> ApiResult {
    blocking(move || {
        let options = input.options;
        let schema = options.schema()?;
        let issue = options
            .issue
            .as_deref()
            .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "请选择开奖期次。".into()))?;
        let draw = calculator_draw(&lab, options.game, issue)?;
        let result = calculator::calculate(
            options.play(),
            options.form.unwrap_or_default(),
            &schema,
            input.groups,
            input.multiplier.unwrap_or(1),
            draw,
        )
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
        Ok(Json(result).into_response())
    })
    .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LedgerCheckQuery {
    winning_offset: Option<usize>,
}

async fn ledger_check(
    State(lab): State<Arc<Lab>>,
    Query(query): Query<LedgerCheckQuery>,
    Json(input): Json<ledger::Purchase>,
) -> ApiResult {
    blocking(move || {
        let draw = lab.store()?.draw(input.game, &input.issue)?;
        let result = input
            .check(draw, query.winning_offset)
            .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
        Ok(Json(result).into_response())
    })
    .await
}

async fn preview(State(lab): State<Arc<Lab>>, Query(query): Query<PlanQuery>) -> ApiResult {
    blocking(move || {
        let play = query
            .play
            .as_deref()
            .unwrap_or_else(|| query.game.default_play());
        let count = query.count.unwrap_or(games::ARCHIVE_TICKETS);
        if !(1..=12).contains(&count) || !query.game.plays().iter().any(|(id, _)| id == play) {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "请选择有效玩法及 1 至 12 注。".into(),
            ));
        }
        let form = query.form.unwrap_or_default();
        if !games::forms::options(query.game, play)
            .iter()
            .any(|(id, _)| *id == form)
        {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "所选玩法不支持这个票型。".into(),
            ));
        }
        check_recommendation(query.game, play, form)?;
        if query
            .cost
            .is_some_and(|cost| cost > games::forms::MAX_RECOMMENDED_COST)
        {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                format!(
                    "单票成本上限为 {} 元。",
                    games::forms::MAX_RECOMMENDED_COST / 100
                ),
            ));
        }
        if query.cost.is_some() && (query.sizes.is_some() || form == Form::Single) {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "请选择自动留档成本或自定义号码个数。".into(),
            ));
        }
        let selection = query
            .sizes
            .as_deref()
            .map(|sizes| sizing::prepare(query.game, play, form, sizes))
            .transpose()
            .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
        let budget = query
            .cost
            .map(|cost| replay_budget(query.game, play, form, Some(cost)))
            .transpose()?;
        let sizing = match (&selection, &budget) {
            (Some(selection), _) => PreviewSizing::Custom(selection),
            (_, Some(budget)) => PreviewSizing::Budget(budget),
            _ => PreviewSizing::Default,
        };
        let mut result = lab.preview(
            query.game,
            play,
            form,
            count,
            query.role.unwrap_or(Role::Primary),
            sizing,
        )?;
        if let Some(row) = &mut result
            && row.plan.trace.selection_order.is_empty()
        {
            row.plan.trace.selection_order = games::legacy_order(query.game, &row.plan);
        }
        Ok(Json(result).into_response())
    })
    .await
}

#[derive(Deserialize)]
struct CoverageQuery {
    play: String,
    form: Form,
    sizes: String,
    ceiling: Money,
    #[serde(default)]
    target: usize,
}

async fn kl8_coverage(Query(query): Query<CoverageQuery>) -> ApiResult {
    blocking(move || {
        let comparison = sizing::coverage::compare(
            &query.play,
            query.form,
            &query.sizes,
            query.ceiling,
            query.target,
        )
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
        Ok(Json(comparison).into_response())
    })
    .await
}

async fn preview_sizing(Query(query): Query<SizingQuery>) -> ApiResult {
    blocking(move || {
        let play = query
            .play
            .as_deref()
            .unwrap_or_else(|| query.game.default_play());
        let options = sizing::options(query.game, play, query.form)
            .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
        Ok(Json(options).into_response())
    })
    .await
}

async fn archives(State(lab): State<Arc<Lab>>, Query(query): Query<GameQuery>) -> ApiResult {
    blocking(move || {
        let rows = lab
            .store()?
            .archive_rows(query.game, query.limit.unwrap_or(40).clamp(1, 100))?;
        Ok(Json(rows).into_response())
    })
    .await
}

async fn archive_budgets(
    State(lab): State<Arc<Lab>>,
    Query(query): Query<ArchiveBudgetQuery>,
) -> ApiResult {
    blocking(move || {
        let archived = query.archived;
        let query = query.sizing;
        let (play, form) = review_options(query.game, query.play, Some(query.form))?;
        let mut options: BTreeMap<_, _> = budgets::list(query.game, &play, form)?
            .into_iter()
            .map(|budget| (budget.option.cost, budget.option))
            .collect();
        if archived {
            // A frozen ticket can have a different pool at the same price.
            for option in options.values_mut() {
                option.pool_size = None;
                option.expected_best_main = None;
            }
            let costs = lab.store()?.archived_costs(query.game, &play, form)?;
            for (cost, ticket_count) in costs {
                options.entry(cost).or_insert(budgets::BudgetOption {
                    cost,
                    ticket_count,
                    is_default: false,
                    pool_size: None,
                    expected_best_main: None,
                });
            }
        } else {
            check_recommendation(query.game, &play, form)?;
        }
        Ok(Json(options.into_values().collect::<Vec<_>>()).into_response())
    })
    .await
}

async fn archive(
    State(lab): State<Arc<Lab>>,
    Path((game, issue)): Path<(Game, String)>,
    Query(query): Query<ArchiveQuery>,
) -> ApiResult {
    blocking(move || {
        let mut detail = lab
            .store()?
            .archive(game, &issue)?
            .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "该期没有冻结档案。".into()))?;
        let (options, tier) = if query.compact {
            let (options, tier) = select_plan(&mut detail, &query)?;
            (Some(options), tier)
        } else {
            (None, None)
        };
        let mut guides = BTreeMap::new();
        let mut explanations = Vec::new();
        for plan in &detail.archive.capture.plans {
            if let Some(draw) = &detail.draw {
                guides
                    .entry(plan.play.clone())
                    .or_insert_with(|| calculator::guide(game, &plan.play, Some(&draw.draw)));
            }
            if plan.trace.selection_order.is_empty() {
                let diagnoses = detail
                    .draw
                    .as_ref()
                    .filter(|_| {
                        detail.results.iter().any(|row| {
                            row.play == plan.play
                                && row.form == plan.form
                                && row.role == plan.role
                                && row.cost == plan.cost
                                && row.version == plan.version
                        })
                    })
                    .map(|draw| games::diagnose(plan, &draw.draw));
                explanations.push(ArchiveExplanation {
                    play: plan.play.clone(),
                    form: plan.form,
                    role: plan.role,
                    cost: plan.cost,
                    selection_order: games::legacy_order(game, plan),
                    diagnoses,
                });
            }
        }
        Ok(Json(ArchiveView {
            tier,
            detail,
            options,
            explanations,
            guides,
        })
        .into_response())
    })
    .await
}

fn review_options(
    game: Game,
    play: Option<String>,
    form: Option<Form>,
) -> Result<(String, Form), ApiError> {
    let play = play.unwrap_or_else(|| game.default_play().to_owned());
    if !game.plays().iter().any(|(id, _)| id == &play) {
        return Err(ApiError(StatusCode::BAD_REQUEST, "请选择有效玩法。".into()));
    }
    let form = form.unwrap_or_default();
    if !games::forms::options(game, &play)
        .iter()
        .any(|(id, _)| *id == form)
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            "所选玩法不支持这个票型。".into(),
        ));
    }
    Ok((play, form))
}

async fn comparison(State(lab): State<Arc<Lab>>, Query(query): Query<CompareQuery>) -> ApiResult {
    blocking(move || {
        let (play, form) = review_options(query.game, query.play, query.form)?;
        if query
            .cost
            .is_some_and(|cost| cost == 0 || cost > i64::MAX as Money)
        {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                "请选择有效的成本档。".into(),
            ));
        }
        let scope = if query.historical.unwrap_or(false) {
            ReviewScope::Historical(replay_budget(query.game, &play, form, query.cost)?)
        } else {
            ReviewScope::Archived {
                form,
                cost: query.cost,
            }
        };
        let result = lab.compare(
            query.game,
            &play,
            scope,
            query.limit.unwrap_or(20).clamp(1, service::MAX_REPLAY),
        )?;
        Ok(Json(result.as_ref()).into_response())
    })
    .await
}

async fn replay(
    State(lab): State<Arc<Lab>>,
    Path((game, issue)): Path<(Game, String)>,
    Query(query): Query<ReplayQuery>,
) -> ApiResult {
    blocking(move || {
        let (play, form) = review_options(game, query.play, query.form)?;
        let budget = replay_budget(game, &play, form, query.cost)?;
        let result = lab
            .replay(
                game,
                &issue,
                &play,
                &budget,
                query.role.unwrap_or(Role::Primary),
                query.limit.unwrap_or(20).clamp(1, service::MAX_REPLAY),
            )?
            .ok_or_else(|| {
                ApiError(StatusCode::NOT_FOUND, "该期不在当前历史回放范围内。".into())
            })?;
        Ok(Json(result).into_response())
    })
    .await
}

fn check_recommendation(game: Game, play: &str, form: Form) -> Result<(), ApiError> {
    if let Some(reason) = games::forms::recommendation_block(game, play, form) {
        return Err(ApiError(StatusCode::BAD_REQUEST, reason.into()));
    }
    Ok(())
}

fn replay_budget(
    game: Game,
    play: &str,
    form: Form,
    cost: Option<Money>,
) -> Result<Budget, ApiError> {
    check_recommendation(game, play, form)?;
    budgets::list(game, play, form)?
        .into_iter()
        .find(|budget| cost.map_or(budget.option.is_default, |cost| budget.option.cost == cost))
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "该票型没有此成本档。".into()))
}

async fn sync(State(lab): State<Arc<Lab>>) -> ApiResult {
    let refreshed = lab.refresh().await;
    blocking(move || {
        Ok(
            Json(json!({"refreshed": refreshed, "overview": lab.overview(Utc::now())?}))
                .into_response(),
        )
    })
    .await
}
