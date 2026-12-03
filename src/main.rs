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
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use chrono::Utc;
use domain::{Diagnosis, Form, Game, Money, Role};
use games::forms::{
    manual::{self, EntryNumbers},
    sizing::{
        self,
        budgets::{self, Budget},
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
        .route("/archives", get(archives))
        .route("/archives/budgets", get(archive_budgets))
        .route("/archives/{game}/{issue}", get(archive))
        .route("/compare", get(comparison))
        .route("/replay/{game}/{issue}", get(replay))
        .route("/sync", post(sync))
        .with_state(lab);
    let app = Router::new()
        .nest("/api", api)
        .fallback_service(ServeDir::new(web));
    let listener = tokio::net::TcpListener::bind(bind).await?;
    println!("Lottery Lab · http://{}", listener.local_addr()?);
    axum::serve(listener, app)
        .with_graceful_shutdown(async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await?;
    Ok(())
}

struct ApiError(StatusCode, String);
type ApiResult = Result<Response, ApiError>;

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

#[derive(Serialize)]
struct ArchiveView {
    #[serde(flatten)]
    detail: store::ArchiveDetail,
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
    Ok(Json(lab.overview(Utc::now())?).into_response())
}

async fn draws(State(lab): State<Arc<Lab>>, Query(query): Query<GameQuery>) -> ApiResult {
    let rows = lab
        .store()?
        .history(query.game, query.limit.unwrap_or(30).clamp(1, 120))?;
    Ok(Json(rows).into_response())
}

async fn calculator_options(
    State(lab): State<Arc<Lab>>,
    Query(options): Query<CalculatorOptions>,
) -> ApiResult {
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
    let options = input.options;
    let schema = options.schema()?;
    let issue = options
        .issue
        .as_deref()
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "请选择开奖期次。".into()))?;
    let draw = calculator_draw(&lab, options.game, issue)?;
    let result = tokio::task::spawn_blocking(move || {
        calculator::calculate(
            options.play(),
            options.form.unwrap_or_default(),
            &schema,
            input.groups,
            input.multiplier.unwrap_or(1),
            draw,
        )
    })
    .await
    .map_err(anyhow::Error::from)?
    .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(Json(result).into_response())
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
    let draw = lab.store()?.draw(input.game, &input.issue)?;
    let result = tokio::task::spawn_blocking(move || input.check(draw, query.winning_offset))
        .await
        .map_err(anyhow::Error::from)?
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(Json(result).into_response())
}

async fn preview(State(lab): State<Arc<Lab>>, Query(query): Query<PlanQuery>) -> ApiResult {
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
    if query
        .cost
        .is_some_and(|cost| cost > games::forms::MAX_RECOMMENDED_COST)
    {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!(
                "单个推荐方案的总成本上限为 {} 元。",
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
}

async fn preview_sizing(Query(query): Query<SizingQuery>) -> ApiResult {
    let play = query
        .play
        .as_deref()
        .unwrap_or_else(|| query.game.default_play());
    let options = sizing::options(query.game, play, query.form)
        .map_err(|error| ApiError(StatusCode::BAD_REQUEST, error.to_string()))?;
    Ok(Json(options).into_response())
}

async fn archives(State(lab): State<Arc<Lab>>, Query(query): Query<GameQuery>) -> ApiResult {
    let rows = lab
        .store()?
        .archive_rows(query.game, query.limit.unwrap_or(40).clamp(1, 100))?;
    Ok(Json(rows).into_response())
}

async fn archive_budgets(
    State(lab): State<Arc<Lab>>,
    Query(query): Query<ArchiveBudgetQuery>,
) -> ApiResult {
    let archived = query.archived;
    let query = query.sizing;
    let (play, form) = review_options(query.game, query.play, Some(query.form))?;
    let mut options: BTreeMap<_, _> = budgets::list(query.game, &play, form)?
        .into_iter()
        .map(|budget| (budget.option.cost, budget.option))
        .collect();
    if archived && query.game == Game::Kl8 {
        let costs = tokio::task::spawn_blocking(move || {
            lab.store()?.archived_costs(query.game, &play, form)
        })
        .await
        .map_err(anyhow::Error::from)??;
        for (cost, ticket_count) in costs {
            options.entry(cost).or_insert(budgets::BudgetOption {
                cost,
                ticket_count,
                is_default: false,
                budget_limits: vec![],
            });
        }
    }
    Ok(Json(options.into_values().collect::<Vec<_>>()).into_response())
}

async fn archive(
    State(lab): State<Arc<Lab>>,
    Path((game, issue)): Path<(Game, String)>,
) -> ApiResult {
    let detail = lab
        .store()?
        .archive(game, &issue)?
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "该期没有冻结档案。".into()))?;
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
        detail,
        explanations,
        guides,
    })
    .into_response())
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
    let result = tokio::task::spawn_blocking(move || {
        lab.compare(
            query.game,
            &play,
            scope,
            query.limit.unwrap_or(20).clamp(1, 50),
        )
    })
    .await
    .map_err(anyhow::Error::from)??;
    Ok(Json(result).into_response())
}

async fn replay(
    State(lab): State<Arc<Lab>>,
    Path((game, issue)): Path<(Game, String)>,
    Query(query): Query<ReplayQuery>,
) -> ApiResult {
    let (play, form) = review_options(game, query.play, query.form)?;
    let budget = replay_budget(game, &play, form, query.cost)?;
    let result = tokio::task::spawn_blocking(move || {
        lab.replay(
            game,
            &issue,
            &play,
            &budget,
            query.role.unwrap_or(Role::Primary),
            query.limit.unwrap_or(20).clamp(1, 50),
        )
    })
    .await
    .map_err(anyhow::Error::from)??
    .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "该期不在当前历史回放范围内。".into()))?;
    Ok(Json(result).into_response())
}

fn replay_budget(
    game: Game,
    play: &str,
    form: Form,
    cost: Option<Money>,
) -> Result<Budget, ApiError> {
    budgets::list(game, play, form)?
        .into_iter()
        .find(|budget| cost.map_or(budget.option.is_default, |cost| budget.option.cost == cost))
        .ok_or_else(|| ApiError(StatusCode::BAD_REQUEST, "该票型没有此成本档。".into()))
}

async fn sync(State(lab): State<Arc<Lab>>) -> ApiResult {
    let refreshed = lab.refresh().await;
    Ok(
        Json(json!({"refreshed": refreshed, "overview": lab.overview(Utc::now())?}))
            .into_response(),
    )
}
