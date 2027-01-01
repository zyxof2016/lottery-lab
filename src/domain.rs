use chrono::{DateTime, Datelike, Duration, FixedOffset, NaiveDate, TimeZone, Utc, Weekday};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, fmt, str::FromStr};

pub type Money = u64;

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Game {
    Ssq,
    Dlt,
    Fc3d,
    Kl8,
    Pl3,
    Pl5,
    Qxc,
    Qlc,
}

impl Game {
    pub const ALL: [Self; 8] = [
        Self::Ssq,
        Self::Dlt,
        Self::Fc3d,
        Self::Kl8,
        Self::Pl3,
        Self::Pl5,
        Self::Qxc,
        Self::Qlc,
    ];

    pub fn code(self) -> &'static str {
        match self {
            Self::Ssq => "ssq",
            Self::Dlt => "dlt",
            Self::Fc3d => "fc3d",
            Self::Kl8 => "kl8",
            Self::Pl3 => "pl3",
            Self::Pl5 => "pl5",
            Self::Qxc => "qxc",
            Self::Qlc => "qlc",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Ssq => "双色球",
            Self::Dlt => "超级大乐透",
            Self::Fc3d => "福彩3D",
            Self::Kl8 => "快乐8",
            Self::Pl3 => "排列3",
            Self::Pl5 => "排列5",
            Self::Qxc => "7星彩",
            Self::Qlc => "七乐彩",
        }
    }

    pub fn source(self) -> &'static str {
        if self.sports_id().is_some() {
            "中国体彩网"
        } else {
            "中国福彩网"
        }
    }

    pub fn sports_id(self) -> Option<&'static str> {
        match self {
            Self::Dlt => Some("85"),
            Self::Pl3 => Some("35"),
            Self::Pl5 => Some("350133"),
            Self::Qxc => Some("04"),
            _ => None,
        }
    }

    pub fn positional(self) -> bool {
        matches!(self, Self::Fc3d | Self::Pl3 | Self::Pl5 | Self::Qxc)
    }

    pub fn default_play(self) -> &'static str {
        match self {
            Self::Fc3d | Self::Pl3 => "direct",
            Self::Kl8 => "pick5",
            _ => "standard",
        }
    }

    pub fn plays(self) -> Vec<(String, String)> {
        match self {
            Self::Ssq | Self::Pl5 | Self::Qxc | Self::Qlc => {
                vec![("standard".into(), "基本单式".into())]
            }
            Self::Dlt => vec![
                ("standard".into(), "基本投注".into()),
                ("add".into(), "追加投注".into()),
            ],
            Self::Fc3d | Self::Pl3 => vec![
                ("direct".into(), "直选".into()),
                ("group3".into(), "组三".into()),
                ("group6".into(), "组六".into()),
            ],
            Self::Kl8 => (1..=10)
                .map(|n| (format!("pick{n}"), format!("选{n}")))
                .collect(),
        }
    }

    pub fn version(self, issue: &str) -> &'static str {
        let issue = issue.parse::<u32>().unwrap_or_default();
        match self {
            Self::Ssq if issue >= 2026014 => "ssq-2026014",
            Self::Ssq => "ssq-original",
            Self::Dlt if issue >= 26014 => "dlt-26014",
            Self::Dlt => "dlt-original",
            Self::Fc3d => "fc3d-single",
            Self::Kl8 => "kl8-single",
            Self::Pl3 => "pl3-single",
            Self::Pl5 => "pl5-single",
            Self::Qxc => "qxc-2020",
            Self::Qlc => "qlc-single",
        }
    }

    pub fn draw_day(self, date: NaiveDate) -> bool {
        match self {
            Self::Ssq => matches!(date.weekday(), Weekday::Tue | Weekday::Thu | Weekday::Sun),
            Self::Dlt => matches!(date.weekday(), Weekday::Mon | Weekday::Wed | Weekday::Sat),
            Self::Qxc => matches!(date.weekday(), Weekday::Tue | Weekday::Fri | Weekday::Sun),
            Self::Qlc => matches!(date.weekday(), Weekday::Mon | Weekday::Wed | Weekday::Fri),
            Self::Fc3d | Self::Kl8 | Self::Pl3 | Self::Pl5 => true,
        }
    }

    pub fn schedule_text(self) -> &'static str {
        match self {
            Self::Ssq => "周二 / 周四 / 周日",
            Self::Dlt => "周一 / 周三 / 周六",
            Self::Qxc => "周二 / 周五 / 周日",
            Self::Qlc => "周一 / 周三 / 周五",
            Self::Fc3d | Self::Kl8 | Self::Pl3 | Self::Pl5 => "每日",
        }
    }

    pub fn shape(self) -> (usize, u8, usize, u8) {
        match self {
            Self::Ssq => (6, 33, 1, 16),
            Self::Dlt => (5, 35, 2, 12),
            Self::Fc3d | Self::Pl3 => (3, 9, 0, 0),
            Self::Kl8 => (20, 80, 0, 0),
            Self::Pl5 => (5, 9, 0, 0),
            Self::Qxc => (6, 9, 1, 14),
            Self::Qlc => (7, 30, 0, 0),
        }
    }

    pub fn issue_for(self, year: i32, index: u32) -> String {
        if self.sports_id().is_some() {
            format!("{:02}{index:03}", year.rem_euclid(100))
        } else {
            format!("{year:04}{index:03}")
        }
    }
}

impl fmt::Display for Game {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

impl FromStr for Game {
    type Err = anyhow::Error;

    fn from_str(code: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|game| game.code() == code)
            .ok_or_else(|| anyhow::anyhow!("未知彩种"))
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Draw {
    pub game: Game,
    pub issue: String,
    pub date: NaiveDate,
    pub main: Vec<u8>,
    pub extra: Vec<u8>,
    pub special: Option<u8>,
    pub prizes: BTreeMap<String, Money>,
    pub source: String,
    pub pool: Option<Money>,
}

impl Draw {
    pub fn validate(&self) -> anyhow::Result<()> {
        use anyhow::ensure;

        let (main_count, main_max, extra_count, extra_max) = self.game.shape();
        let index = self
            .issue
            .get(self.issue.len().saturating_sub(3)..)
            .and_then(|s| s.parse::<u32>().ok());
        ensure!(
            index.is_some_and(|n| n > 0 && self.game.issue_for(self.date.year(), n) == self.issue),
            "无效期开奖期号 {}",
            self.issue
        );
        ensure!(
            self.main.len() == main_count && self.extra.len() == extra_count,
            "开奖号码数量异常"
        );
        if self.game.positional() {
            ensure!(self.main.iter().all(|&n| n <= main_max), "位置号码超出范围");
        } else {
            ensure!(valid_set(&self.main, main_max), "主区号码越界或重复");
        }
        if self.game == Game::Qxc {
            ensure!(self.extra[0] <= extra_max, "末位号码超出范围");
        } else {
            ensure!(valid_set(&self.extra, extra_max), "副区号码越界或重复");
        }
        let valid_special = match self.game {
            Game::Qlc => self
                .special
                .is_some_and(|n| (1..=30).contains(&n) && !self.main.contains(&n)),
            Game::Ssq => self
                .special
                .is_none_or(|n| (1..=16).contains(&n) && !self.extra.contains(&n)),
            _ => self.special.is_none(),
        };
        ensure!(valid_special, "特别号码异常");
        Ok(())
    }
}

fn valid_set(values: &[u8], max: u8) -> bool {
    values.iter().all(|&n| n > 0 && n <= max) && values.windows(2).all(|pair| pair[0] < pair[1])
}

#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ticket {
    pub main: Vec<u8>,
    #[serde(default)]
    pub extra: Vec<u8>,
}

impl Ticket {
    pub fn new(main: Vec<u8>, extra: Vec<u8>) -> Self {
        Self { main, extra }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Primary,
    Challenger,
    Baseline,
}

impl Role {
    pub const ALL: [Self; 3] = [Self::Primary, Self::Challenger, Self::Baseline];

    pub fn code(self) -> &'static str {
        match self {
            Self::Primary => "primary",
            Self::Challenger => "challenger",
            Self::Baseline => "baseline",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Candidate {
    pub number: u8,
    pub rank: usize,
    pub occurrences: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub votes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DigitScore {
    pub digit_frequency: usize,
    pub sum_bonus: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PositionScore {
    pub digit: u8,
    pub score: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PoolPick {
    pub number: u8,
    pub banker: bool,
    pub source: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PoolEvidence {
    pub label: String,
    pub picks: Vec<PoolPick>,
    pub reference: Vec<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capped: Vec<u8>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BankerTrial {
    pub version: String,
    pub zones: Vec<TrialZone>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TrialZone {
    pub index: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<u8>,
    pub fixed: Vec<u8>,
    pub models: Vec<TrialModel>,
    pub ranking: Vec<TrialPick>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TrialModel {
    pub name: String,
    pub counted: bool,
    pub rounds: Vec<TrialRound>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TrialRound {
    pub window: usize,
    pub weight: u8,
    pub fixed: Vec<u8>,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct TrialPick {
    pub number: u8,
    pub support: usize,
    pub points: usize,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Trace {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banker_trial: Option<BankerTrial>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reverse_overlap: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expected_best_main: Option<f64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub main_ranks: Vec<Candidate>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main_cutoff: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranked_codes: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub candidate_count: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub selection_order: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sample_size: Option<usize>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub digit_scores: Vec<DigitScore>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference_sum: Option<u8>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub position_scores: Vec<Vec<PositionScore>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sampled: Vec<Ticket>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub segment_samples: Vec<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pool_evidence: Vec<PoolEvidence>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub play: String,
    #[serde(default)]
    pub form: Form,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub structure: Option<TicketStructure>,
    pub role: Role,
    pub name: String,
    pub version: String,
    pub tickets: Vec<Ticket>,
    pub cost: Money,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extra_budget: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub budget_limits: Vec<Money>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset_label: Option<String>,
    pub reasons: Vec<String>,
    pub ticket_reasons: Vec<String>,
    pub trace: Trace,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention<Plan>>,
    /// For a split plan, the structure expands to this prefix; the rest are individual lines.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_count: Option<usize>,
}

/// Comparison stored only by earlier strategies that tried to keep lower-cost tickets.
/// When all lower tickets are already present, the original doubles as the alternative.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Retention<T> {
    pub lower_count: usize,
    pub kept: usize,
    /// v2 captures put the cumulative plan first and the independent control second.
    /// Absent on v1 captures, which used the opposite order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub independent_kept: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alternative: Option<Box<T>>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Form {
    #[default]
    Single,
    Multiple,
    MultipleFront,
    MultipleBack,
    MultipleBoth,
    Dantuo,
    DantuoFront,
    DantuoBack,
    DantuoBoth,
}

impl Form {
    pub fn is_multiple(self) -> bool {
        matches!(
            self,
            Self::Multiple | Self::MultipleFront | Self::MultipleBack | Self::MultipleBoth
        )
    }

    pub fn is_dantuo(self) -> bool {
        matches!(
            self,
            Self::Dantuo | Self::DantuoFront | Self::DantuoBack | Self::DantuoBoth
        )
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Multiple => "multiple",
            Self::MultipleFront => "multiple_front",
            Self::MultipleBack => "multiple_back",
            Self::MultipleBoth => "multiple_both",
            Self::Dantuo => "dantuo",
            Self::DantuoFront => "dantuo_front",
            Self::DantuoBack => "dantuo_back",
            Self::DantuoBoth => "dantuo_both",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TicketStructure {
    pub label: String,
    pub kind: StructureKind,
    pub zones: Vec<NumberZone>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    Sets,
    Positions,
    Group3,
    Group6,
    OrderedDantuo,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NumberZone {
    pub label: String,
    pub fixed: Vec<u8>,
    pub pool: Vec<u8>,
    pub take: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub game: Game,
    pub issue: String,
    pub date: NaiveDate,
    pub draw_at: DateTime<Utc>,
    pub freeze_at: DateTime<Utc>,
    pub cutoff_at: DateTime<Utc>,
}

impl Issue {
    pub fn new(game: Game, issue: String, date: NaiveDate) -> Self {
        let local = china();
        let at = |hour, minute| {
            local
                .from_local_datetime(&date.and_hms_opt(hour, minute, 0).unwrap())
                .single()
                .unwrap()
                .with_timezone(&Utc)
        };
        let (cutoff_at, draw_at) = if game.sports_id().is_some() {
            (at(21, 0), at(21, 25))
        } else {
            // Conservative archival deadline for nationwide welfare draws.
            (at(20, 0), at(21, 15))
        };
        Self {
            game,
            issue,
            date,
            draw_at,
            freeze_at: cutoff_at - Duration::minutes(30),
            cutoff_at,
        }
    }
}

pub fn china() -> FixedOffset {
    FixedOffset::east_opt(8 * 3600).unwrap()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Capture {
    pub issue: Issue,
    pub frozen_at: DateTime<Utc>,
    pub input_issue: String,
    pub input_digest: String,
    #[serde(default)]
    pub input_revisions: BTreeMap<String, u32>,
    pub rule_version: String,
    pub plans: Vec<Plan>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Archive {
    pub capture: Capture,
    pub digest: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Outcome {
    pub main: usize,
    pub extra: usize,
    pub grade: Option<String>,
    pub prize: Option<Money>,
}

impl Outcome {
    pub fn new(main: usize, extra: usize, grade: Option<&str>, prize: Option<Money>) -> Self {
        Self {
            main,
            extra,
            grade: grade.map(str::to_owned),
            prize: if grade.is_none() { Some(0) } else { prize },
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnosis {
    pub number: Option<u8>,
    pub stage: String,
    pub detail: String,
}

impl Diagnosis {
    pub fn new(number: Option<u8>, stage: &str, detail: impl Into<String>) -> Self {
        Self {
            number,
            stage: stage.into(),
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct BankerHits {
    pub total: usize,
    pub hits: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TrialResult {
    pub version: String,
    pub changed: bool,
    pub bankers: BankerHits,
    pub wins: usize,
    pub positive_wins: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanResult {
    pub play: String,
    #[serde(default)]
    pub form: Form,
    pub role: Role,
    pub version: String,
    pub cost: Money,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub extra_budget: bool,
    pub prize: Option<Money>,
    pub wins: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bankers: Option<BankerHits>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banker_trial: Option<TrialResult>,
    pub best_main: usize,
    pub best_extra: usize,
    pub covered_main: usize,
    pub covered_extra: usize,
    pub outcomes: Vec<Outcome>,
    pub diagnoses: Vec<Diagnosis>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention<PlanResult>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower_wins: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lower_prize: Option<Money>,
}

pub fn digest(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}

pub fn amount(prizes: &BTreeMap<String, Money>, key: &str) -> Option<Money> {
    prizes.get(key).copied().filter(|&value| value > 0)
}
