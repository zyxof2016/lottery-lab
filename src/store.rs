use crate::{
    domain::{Archive, Capture, Draw, Game, Issue, PlanResult, digest},
    games,
};
use chrono::{DateTime, Utc};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use serde::Serialize;
use std::path::Path;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecordedDraw {
    #[serde(flatten)]
    pub draw: Draw,
    pub revision: u32,
    pub observed_at: DateTime<Utc>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveRow {
    pub issue: String,
    pub date: String,
    pub frozen_at: DateTime<Utc>,
    pub digest: String,
    pub revision: Option<u32>,
    pub settled: bool,
    pub excluded: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveDetail {
    pub archive: Archive,
    pub draw: Option<RecordedDraw>,
    pub results: Vec<PlanResult>,
}

pub struct Store(Connection);

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        Self::create(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn in_memory() -> anyhow::Result<Self> {
        Self::create(Connection::open_in_memory()?)
    }

    fn create(connection: Connection) -> anyhow::Result<Self> {
        connection.busy_timeout(std::time::Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA foreign_keys = ON;
             CREATE TABLE IF NOT EXISTS draws (
                 game TEXT NOT NULL, issue TEXT NOT NULL, revision INTEGER NOT NULL,
                 observed_at TEXT NOT NULL, payload TEXT NOT NULL,
                 PRIMARY KEY (game, issue, revision)
             );
             CREATE TABLE IF NOT EXISTS archives (
                 game TEXT NOT NULL, issue TEXT NOT NULL, payload TEXT NOT NULL, digest TEXT NOT NULL,
                 PRIMARY KEY (game, issue)
             );
             CREATE TABLE IF NOT EXISTS settlements (
                 game TEXT NOT NULL, issue TEXT NOT NULL, revision INTEGER NOT NULL, payload TEXT NOT NULL,
                 PRIMARY KEY (game, issue, revision),
                 FOREIGN KEY (game, issue) REFERENCES archives (game, issue),
                 FOREIGN KEY (game, issue, revision) REFERENCES draws (game, issue, revision)
             );"
        )?;
        Ok(Self(connection))
    }

    pub fn ingest(&mut self, draws: &[Draw], now: DateTime<Utc>) -> anyhow::Result<usize> {
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut changes = 0;

        for draw in draws {
            draw.validate()?;
            let game = draw.game.code();
            let payload = serde_json::to_string(draw)?;
            let current: Option<(u32, String)> = tx.query_row(
                "SELECT revision, payload FROM draws WHERE game = ? AND issue = ? ORDER BY revision DESC LIMIT 1",
                params![game, draw.issue], |row| Ok((row.get(0)?, row.get(1)?)),
            ).optional()?;
            if current.as_ref().is_some_and(|(_, value)| value == &payload) {
                continue;
            }
            let revision = current.map_or(1, |(revision, _)| revision + 1);
            tx.execute(
                "INSERT INTO draws VALUES (?, ?, ?, ?, ?)",
                params![game, draw.issue, revision, now, payload],
            )?;
            let payload: Option<String> = tx
                .query_row(
                    "SELECT payload FROM archives WHERE game = ? AND issue = ?",
                    params![game, draw.issue],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(payload) = payload {
                let capture: Capture = serde_json::from_str(&payload)?;
                let official_issue = Issue::new(draw.game, draw.issue.clone(), draw.date);
                if capture.frozen_at >= official_issue.cutoff_at {
                    changes += 1;
                    continue;
                }
                let results: Vec<_> = capture
                    .plans
                    .iter()
                    .map(|plan| games::settle(draw.game, plan, draw))
                    .collect();
                tx.execute(
                    "INSERT INTO settlements VALUES (?, ?, ?, ?)",
                    params![game, draw.issue, revision, serde_json::to_string(&results)?],
                )?;
            }
            changes += 1;
        }

        tx.commit()?;
        Ok(changes)
    }

    pub fn history(&self, game: Game, limit: usize) -> anyhow::Result<Vec<RecordedDraw>> {
        let mut query = self.0.prepare(
            "SELECT d.revision, d.observed_at, d.payload
             FROM draws d JOIN (SELECT issue, MAX(revision) AS latest FROM draws WHERE game = ? GROUP BY issue) r
             ON d.issue = r.issue AND d.revision = r.latest
             WHERE d.game = ? ORDER BY d.issue DESC LIMIT ?"
        )?;
        let rows = query.query_map(params![game.code(), game.code(), limit], read_draw)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn draw_count(&self, game: Game) -> anyhow::Result<usize> {
        Ok(self.0.query_row(
            "SELECT COUNT(DISTINCT issue) FROM draws WHERE game = ?",
            [game.code()],
            |row| row.get(0),
        )?)
    }

    pub fn freeze(&mut self, mut capture: Capture, now: DateTime<Utc>) -> anyhow::Result<bool> {
        let issue = &capture.issue;
        if now < issue.freeze_at || now >= issue.cutoff_at || now >= issue.draw_at {
            return Ok(false);
        }
        let game = issue.game.code();
        let tx = self
            .0
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let latest: Option<String> = tx
            .query_row(
                "SELECT issue FROM draws WHERE game = ? ORDER BY issue DESC LIMIT 1",
                [game],
                |row| row.get(0),
            )
            .optional()?;
        if capture.input_issue >= issue.issue
            || latest.as_deref() != Some(capture.input_issue.as_str())
        {
            return Ok(false);
        }
        capture.frozen_at = now;
        let payload = serde_json::to_string(&capture)?;
        let changed = tx.execute(
            "INSERT OR IGNORE INTO archives VALUES (?, ?, ?, ?)",
            params![game, issue.issue, payload, digest(payload.as_bytes())],
        )?;
        tx.commit()?;
        Ok(changed > 0)
    }

    pub fn already_frozen(&self, game: Game, issue: &str) -> anyhow::Result<bool> {
        Ok(self.0.query_row(
            "SELECT EXISTS(SELECT 1 FROM archives WHERE game = ? AND issue = ?)",
            params![game.code(), issue],
            |row| row.get(0),
        )?)
    }

    pub fn archive_rows(&self, game: Game, limit: usize) -> anyhow::Result<Vec<ArchiveRow>> {
        let mut query = self.0.prepare(
            "SELECT a.issue, a.payload, a.digest, d.revision, s.payload
             FROM archives a
             LEFT JOIN draws d ON d.game = a.game AND d.issue = a.issue AND d.revision =
                 (SELECT MAX(revision) FROM draws WHERE game = a.game AND issue = a.issue)
             LEFT JOIN settlements s ON d.game = s.game AND d.issue = s.issue AND d.revision = s.revision
             WHERE a.game = ? ORDER BY a.issue DESC LIMIT ?",
        )?;
        let rows = query.query_map(params![game.code(), limit], |row| {
            let capture: Capture = from_db(row.get::<_, String>(1)?, 1)?;
            let result: Option<String> = row.get(4)?;
            let revision: Option<u32> = row.get(3)?;
            let excluded = result.is_none() && revision.is_some();
            let settled = match result {
                Some(value) => from_db::<Vec<PlanResult>>(value, 4)?
                    .iter()
                    .all(|plan| plan.prize.is_some()),
                None => false,
            };
            Ok(ArchiveRow {
                issue: row.get(0)?,
                date: capture.issue.date.to_string(),
                frozen_at: capture.frozen_at,
                digest: row.get(2)?,
                revision,
                settled,
                excluded,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn draw(&self, game: Game, issue: &str) -> anyhow::Result<Option<RecordedDraw>> {
        Ok(self.0.query_row(
            "SELECT revision, observed_at, payload FROM draws WHERE game = ? AND issue = ? ORDER BY revision DESC LIMIT 1",
            params![game.code(), issue], read_draw,
        ).optional()?)
    }

    pub fn archive(&self, game: Game, issue: &str) -> anyhow::Result<Option<ArchiveDetail>> {
        let archive: Option<Archive> = self
            .0
            .query_row(
                "SELECT payload, digest FROM archives WHERE game = ? AND issue = ?",
                params![game.code(), issue],
                |row| {
                    Ok(Archive {
                        capture: from_db(row.get::<_, String>(0)?, 0)?,
                        digest: row.get(1)?,
                    })
                },
            )
            .optional()?;
        let Some(archive) = archive else {
            return Ok(None);
        };
        let draw = self.draw(game, issue)?;
        let results =
            if let Some(draw) = &draw {
                self.0.query_row(
                "SELECT payload FROM settlements WHERE game = ? AND issue = ? AND revision = ?",
                params![game.code(), issue, draw.revision],
                |row| from_db(row.get(0)?, 0),
            ).optional()?.unwrap_or_default()
            } else {
                vec![]
            };
        Ok(Some(ArchiveDetail {
            archive,
            draw,
            results,
        }))
    }

    pub fn archive_count(&self, game: Game) -> anyhow::Result<usize> {
        Ok(self.0.query_row(
            "SELECT COUNT(*) FROM archives WHERE game = ?",
            [game.code()],
            |row| row.get(0),
        )?)
    }
}

fn read_draw(row: &rusqlite::Row<'_>) -> rusqlite::Result<RecordedDraw> {
    Ok(RecordedDraw {
        revision: row.get(0)?,
        observed_at: row.get(1)?,
        draw: from_db(row.get(2)?, 2)?,
    })
}

fn from_db<T: serde::de::DeserializeOwned>(value: String, column: usize) -> rusqlite::Result<T> {
    serde_json::from_str(&value).map_err(|error| {
        rusqlite::Error::FromSqlConversionFailure(
            column,
            rusqlite::types::Type::Text,
            Box::new(error),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{domain::Role, games::Request};
    use chrono::NaiveDate;

    fn draw(issue: &str, date: &str, blue: u8) -> Draw {
        Draw {
            game: Game::Ssq,
            issue: issue.into(),
            date: date.parse().unwrap(),
            main: vec![1, 2, 3, 4, 5, 6],
            extra: vec![blue],
            special: None,
            prizes: [("六等奖".into(), 500)].into_iter().collect(),
            source: "fixture".into(),
            pool: None,
        }
    }

    #[test]
    fn freeze_is_idempotent_and_corrections_append_settlements() -> anyhow::Result<()> {
        let mut store = Store::in_memory()?;
        let issue = Issue::new(
            Game::Ssq,
            "2026138".into(),
            NaiveDate::from_ymd_opt(2026, 12, 1).unwrap(),
        );
        let prior = draw("2026137", "2026-11-29", 7);
        let plan = games::generate(&Request {
            game: Game::Ssq,
            issue: &issue.issue,
            play: "standard",
            count: 8,
            role: Role::Primary,
            sample: 0,
            history: std::slice::from_ref(&prior),
        })?;
        store.ingest(&[prior], issue.freeze_at)?;
        let snapshot = Capture {
            frozen_at: issue.freeze_at,
            input_issue: "2026137".into(),
            input_digest: "fixture".into(),
            input_revisions: [("2026137".into(), 1)].into_iter().collect(),
            rule_version: "ssq-2026014".into(),
            plans: vec![plan],
            issue: issue.clone(),
        };
        assert!(!store.freeze(snapshot.clone(), issue.cutoff_at)?);
        assert!(store.freeze(snapshot.clone(), issue.freeze_at)?);
        assert!(!store.freeze(snapshot, issue.freeze_at)?);
        let frozen = store.archive(Game::Ssq, "2026138")?.unwrap();
        assert!(frozen.draw.is_none());

        let first = draw("2026138", "2026-12-01", 8);
        assert_eq!(
            store.ingest(std::slice::from_ref(&first), issue.draw_at)?,
            1
        );
        assert_eq!(store.ingest(&[first], issue.draw_at)?, 0);
        assert_eq!(
            store.ingest(&[draw("2026138", "2026-12-01", 9)], issue.draw_at)?,
            1
        );
        let corrected = store.archive(Game::Ssq, "2026138")?.unwrap();
        assert_eq!(corrected.draw.unwrap().revision, 2);
        assert_eq!(corrected.archive.digest, frozen.archive.digest);
        let count: usize = store
            .0
            .query_row("SELECT COUNT(*) FROM settlements", [], |row| row.get(0))?;
        assert_eq!(count, 2);
        Ok(())
    }
}
