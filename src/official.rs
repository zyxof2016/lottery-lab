use crate::domain::{Draw, Game, Money};
use anyhow::{Context, ensure};
use chrono::{NaiveDate, Utc};
use reqwest::Client;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

const WELFARE_DATA: &str =
    "https://www.cwl.gov.cn/cwl_admin/front/cwlkj/search/kjxx/findDrawNotice";
const SPORTS_DATA: &str = "https://webapi.sporttery.cn/gateway/lottery/getHistoryPageListV1.qry";
const GRADE_NAMES: [&str; 9] = [
    "一等奖",
    "二等奖",
    "三等奖",
    "四等奖",
    "五等奖",
    "六等奖",
    "七等奖",
    "八等奖",
    "九等奖",
];

#[derive(Clone)]
pub struct Official {
    client: Client,
}

impl Official {
    pub fn new() -> anyhow::Result<Self> {
        Ok(Self {
            client: Client::builder()
                .user_agent("Mozilla/5.0 (compatible; LotteryLab/0.1)")
                .timeout(Duration::from_secs(12))
                .build()?,
        })
    }

    pub async fn history(&self, game: Game, count: usize) -> anyhow::Result<Vec<Draw>> {
        let sports = game.sports_id().is_some();
        let rows = if sports {
            self.sports_history(game, count).await?
        } else {
            let name = if game == Game::Fc3d {
                "3d"
            } else {
                game.code()
            };
            let count = if game == Game::Qlc {
                if count >= 100 { 100 } else { 50 }
            } else {
                count
            };
            let value: Value = self
                .client
                .get(WELFARE_DATA)
                .header("Referer", "https://www.cwl.gov.cn/")
                .header("Accept", "application/json")
                .query(&[("name", name), ("issueCount", &count.to_string())])
                .send()
                .await?
                .error_for_status()?
                .json()
                .await?;
            value["result"]
                .as_array()
                .cloned()
                .context("福彩接口未返回开奖列表")?
        };

        let mut draws = Vec::new();
        let mut issues = BTreeSet::new();
        for row in &rows {
            if sports && text(&row["lotteryDrawResult"]).is_empty() {
                continue;
            }
            let draw = if sports {
                sports_draw(game, row)?
            } else {
                welfare_draw(game, row)?
            };
            draw.validate()
                .with_context(|| format!("{} {} 官方数据校验失败", game, draw.issue))?;
            ensure!(
                draw.date
                    <= Utc::now()
                        .with_timezone(&crate::domain::china())
                        .date_naive(),
                "官方返回未来期开奖"
            );
            ensure!(issues.insert(draw.issue.clone()), "官方接口返回重复期次");
            draws.push(draw);
        }
        ensure!(!draws.is_empty(), "官方接口暂无有效结果");
        draws.sort_by(|a, b| a.issue.cmp(&b.issue));
        Ok(draws)
    }

    async fn sports_history(&self, game: Game, count: usize) -> anyhow::Result<Vec<Value>> {
        let mut verified_first = game == Game::Pl3;
        let mut rows = match self.sports_page(game, 30, 1, verified_first).await {
            Ok(rows) => rows,
            Err(_) => {
                verified_first = !verified_first;
                match self.sports_page(game, 30, 1, verified_first).await {
                    Ok(rows) => rows,
                    Err(_) => return self.sports_page(game, 10, 1, true).await,
                }
            }
        };
        // Keep the newest contiguous prefix if an optional history page is unavailable.
        for page in 2..=count.div_ceil(30) {
            if rows.len() < (page - 1) * 30 {
                break;
            }
            let next = match self.sports_page(game, 30, page, verified_first).await {
                Ok(next) => Ok(next),
                Err(_) => self.sports_page(game, 30, page, !verified_first).await,
            };
            match next {
                Ok(next) => rows.extend(next),
                Err(error) => {
                    eprintln!("{game} 第 {page} 页暂不可用: {error:#}");
                    break;
                }
            }
        }
        rows.truncate(count);
        Ok(rows)
    }

    async fn sports_page(
        &self,
        game: Game,
        size: usize,
        page: usize,
        verified_first: bool,
    ) -> anyhow::Result<Vec<Value>> {
        let size = size.to_string();
        let page = page.to_string();
        let mut query = vec![
            ("gameNo", game.sports_id().context("未知体彩彩种")?),
            ("provinceId", "0"),
            ("pageSize", size.as_str()),
        ];
        let page_number = ("pageNo", page.as_str());
        let verified = ("isVerify", "1");
        query.extend(if verified_first {
            [verified, page_number]
        } else {
            [page_number, verified]
        });
        let value: Value = self
            .client
            .get(SPORTS_DATA)
            .header("Referer", "https://www.lottery.gov.cn/")
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(6))
            .query(&query)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        value["value"]["list"]
            .as_array()
            .cloned()
            .context("体彩接口未返回开奖列表")
    }
}

fn welfare_draw(game: Game, row: &Value) -> anyhow::Result<Draw> {
    let mut main = numbers(text(&row["red"]))?;
    if !game.positional() {
        main.sort_unstable();
    }
    let mut prizes = BTreeMap::new();
    for grade in row["prizegrades"].as_array().into_iter().flatten() {
        let key = if game == Game::Kl8 {
            text(&grade["type"])
        } else {
            match grade["type"]
                .as_u64()
                .or_else(|| text(&grade["type"]).parse().ok())
            {
                Some(7) if game == Game::Ssq => "福运奖",
                Some(7) if game == Game::Qlc => "七等奖",
                Some(value @ 1..=6) => GRADE_NAMES[value as usize - 1],
                _ => continue,
            }
        };
        if !key.is_empty()
            && let Some(amount) = money(&grade["typemoney"])
        {
            prizes.insert(key.into(), amount);
        }
    }
    let relative = text(&row["detailsLink"]);
    let source = if relative.starts_with("/c/") {
        format!("https://www.cwl.gov.cn{relative}")
    } else {
        "https://www.cwl.gov.cn/ygkj/wqkjgg/".into()
    };

    let mut extra = numbers(text(&row["blue"]))?;
    let special = if game == Game::Qlc {
        ensure!(extra.len() == 1, "七乐彩缺少特别号码");
        extra.pop()
    } else {
        None
    };
    Ok(Draw {
        game,
        main,
        source,
        special,
        prizes,
        issue: text(&row["code"]).into(),
        date: date(text(&row["date"]))?,
        extra,
        pool: money(&row["poolmoney"]),
    })
}

fn sports_draw(game: Game, row: &Value) -> anyhow::Result<Draw> {
    let mut result = numbers(text(&row["lotteryDrawResult"]))?;
    let (main_len, _, extra_len, _) = game.shape();
    ensure!(
        result.len() == main_len + extra_len,
        "{game} 开奖号码数量异常"
    );
    let mut extra = result.split_off(main_len);
    if !game.positional() {
        result.sort_unstable();
        extra.sort_unstable();
    }

    let mut prizes = BTreeMap::new();
    for level in row["prizeLevelList"].as_array().into_iter().flatten() {
        let name = text(&level["prizeLevel"])
            .replace('（', "(")
            .replace('）', ")");
        if !name.is_empty()
            && let Some(amount) =
                money(&level["stakeAmountFormat"]).or_else(|| money(&level["stakeAmount"]))
        {
            prizes.insert(name, amount);
        }
    }

    let pdf = text(&row["drawPdfUrl"]);
    Ok(Draw {
        game,
        main: result,
        extra,
        prizes,
        special: None,
        issue: text(&row["lotteryDrawNum"]).into(),
        date: date(text(&row["lotteryDrawTime"]))?,
        source: if pdf.starts_with("https://pdf.sporttery.cn/") {
            pdf.into()
        } else {
            let page = match game {
                Game::Pl3 => "mkjpls",
                Game::Pl5 => "mkjplw",
                Game::Qxc => "mkjqxc",
                _ => "mkjdlt",
            };
            format!("https://m.lottery.gov.cn/{page}/")
        },
        pool: money(&row["poolBalanceAfterdraw"]),
    })
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap_or_default()
}

fn date(value: &str) -> anyhow::Result<NaiveDate> {
    Ok(NaiveDate::parse_from_str(
        value.get(..10).context("开奖日期缺失")?,
        "%Y-%m-%d",
    )?)
}

fn numbers(value: &str) -> anyhow::Result<Vec<u8>> {
    value
        .split(|character: char| character == ',' || character == '+' || character.is_whitespace())
        .filter(|piece| !piece.is_empty())
        .map(|piece| piece.parse().context("无法解析开奖号码"))
        .collect()
}

fn money(value: &Value) -> Option<Money> {
    if let Some(whole) = value.as_u64() {
        return whole.checked_mul(100);
    }
    let normalized = text(value).replace(',', "");
    let (whole, fractional) = normalized
        .trim()
        .split_once('.')
        .unwrap_or((normalized.trim(), ""));
    if fractional.len() > 2 {
        return None;
    }
    let cents = match fractional.len() {
        0 => 0,
        1 => fractional.parse::<u64>().ok()? * 10,
        _ => fractional.parse().ok()?,
    };
    whole
        .parse::<u64>()
        .ok()?
        .checked_mul(100)?
        .checked_add(cents)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amount_parser_keeps_exact_fen() {
        assert_eq!(money(&Value::from("1,006.05")), Some(100605));
        assert_eq!(money(&Value::from("4.5")), Some(450));
        assert_eq!(money(&Value::from("--")), None);
        assert_eq!(money(&Value::from("-1")), None);
    }

    #[test]
    fn official_sources_preserve_order_zero_and_qlc_special() -> anyhow::Result<()> {
        let sports = serde_json::json!({
            "lotteryDrawNum": "26137", "lotteryDrawTime": "2026-11-29",
            "lotteryDrawResult": "0 7 5 3 3 4 0"
        });
        let star = sports_draw(Game::Qxc, &sports)?;
        star.validate()?;
        assert_eq!(star.main, vec![0, 7, 5, 3, 3, 4]);
        assert_eq!(star.extra, vec![0]);

        let qlc = serde_json::json!({
            "code": "2026137", "date": "2026-11-27(五)",
            "red": "28,06,19,08,05,16,02", "blue": "25",
            "prizegrades": [{"type": 7, "typemoney": "5"}]
        });
        let draw = welfare_draw(Game::Qlc, &qlc)?;
        draw.validate()?;
        assert_eq!(draw.main, vec![2, 5, 6, 8, 16, 19, 28]);
        assert_eq!(draw.special, Some(25));
        assert!(draw.extra.is_empty());
        assert_eq!(draw.prizes.get("七等奖"), Some(&500));
        Ok(())
    }
}
