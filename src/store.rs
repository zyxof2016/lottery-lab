use crate::{
    domain::{
        Archive, Capture, Draw, Form, Game, Issue, Money, PlanResult, Role, TicketStructure, digest,
    },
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

    fn create(mut connection: Connection) -> anyhow::Result<Self> {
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
             );
             CREATE TABLE IF NOT EXISTS archive_summary (
                 game TEXT NOT NULL, issue TEXT NOT NULL, date TEXT NOT NULL,
                 frozen_at TEXT NOT NULL, digest TEXT NOT NULL,
                 PRIMARY KEY (game, issue),
                 FOREIGN KEY (game, issue) REFERENCES archives (game, issue)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS archive_budgets (
                 game TEXT NOT NULL, issue TEXT NOT NULL, play TEXT NOT NULL,
                 form TEXT NOT NULL, cost INTEGER NOT NULL, tickets INTEGER NOT NULL,
                 PRIMARY KEY (game, issue, play, form, cost),
                 FOREIGN KEY (game, issue) REFERENCES archives (game, issue)
             ) WITHOUT ROWID;
             CREATE TABLE IF NOT EXISTS settlement_summary (
                 game TEXT NOT NULL, issue TEXT NOT NULL, revision INTEGER NOT NULL, settled INTEGER NOT NULL,
                 PRIMARY KEY (game, issue, revision),
                 FOREIGN KEY (game, issue, revision) REFERENCES settlements (game, issue, revision)
             ) WITHOUT ROWID;"
        )?;
        // Backfill missing summaries only, including records written after a rollback.
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        {
            let mut missing = tx.prepare(
                "SELECT a.payload, a.digest FROM archives a WHERE NOT EXISTS
                 (SELECT 1 FROM archive_summary m WHERE m.game=a.game AND m.issue=a.issue)",
            )?;
            let mut rows = missing.query([])?;
            while let Some(row) = rows.next()? {
                let capture = from_db(row.get(0)?, 0)?;
                index_capture(&tx, &capture, &row.get::<_, String>(1)?)?;
            }
        }
        tx.execute(
            "INSERT INTO settlement_summary
             SELECT game, issue, revision, NOT EXISTS (
                 SELECT 1 FROM json_each(s.payload) r WHERE json_extract(r.value, '$.prize') IS NULL
                    OR json_type(r.value, '$.retention.alternative.prize') = 'null'
             ) FROM settlements s WHERE NOT EXISTS (
                 SELECT 1 FROM settlement_summary m WHERE m.game=s.game AND m.issue=s.issue AND m.revision=s.revision
             )", [],
        )?;
        tx.commit()?;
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
                    .map(|plan| {
                        let lower = plan.retention.as_ref().and_then(|_| {
                            games::forms::sizing::retention::adjacent(&capture.plans, plan)
                        });
                        games::settle_with_lower(draw.game, plan, draw, lower)
                    })
                    .collect();
                tx.execute(
                    "INSERT INTO settlements VALUES (?, ?, ?, ?)",
                    params![game, draw.issue, revision, serde_json::to_string(&results)?],
                )?;
                tx.execute(
                    "INSERT INTO settlement_summary VALUES (?, ?, ?, ?)",
                    params![
                        game,
                        draw.issue,
                        revision,
                        results.iter().all(|r| r.prize.is_some()
                            && r.retention
                                .as_ref()
                                .and_then(|pair| pair.alternative.as_ref())
                                .is_none_or(|alt| alt.prize.is_some()))
                    ],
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

    pub fn draw_counts(&self, game: Game) -> anyhow::Result<(usize, usize)> {
        Ok(self.0.query_row(
            "SELECT COUNT(DISTINCT issue), COUNT(*) FROM draws WHERE game = ?",
            [game.code()],
            |row| Ok((row.get(0)?, row.get(1)?)),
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
        let hash = digest(payload.as_bytes());
        let changed = tx.execute(
            "INSERT OR IGNORE INTO archives VALUES (?, ?, ?, ?)",
            params![game, issue.issue, payload, hash],
        )?;
        if changed > 0 {
            index_capture(&tx, &capture, &hash)?;
        }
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
            "SELECT a.issue, a.date, a.frozen_at, a.digest, d.revision,
                    COALESCE(s.settled, 0), s.revision IS NULL AND d.revision IS NOT NULL
             FROM archive_summary a
             LEFT JOIN draws d ON d.game = a.game AND d.issue = a.issue AND d.revision =
                 (SELECT MAX(revision) FROM draws WHERE game = a.game AND issue = a.issue)
             LEFT JOIN settlement_summary s ON d.game = s.game AND d.issue = s.issue AND d.revision = s.revision
             WHERE a.game = ? ORDER BY a.issue DESC LIMIT ?",
        )?;
        let rows = query.query_map(params![game.code(), limit], |row| {
            Ok(ArchiveRow {
                issue: row.get(0)?,
                date: row.get(1)?,
                frozen_at: row.get(2)?,
                digest: row.get(3)?,
                revision: row.get(4)?,
                settled: row.get(5)?,
                excluded: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn archived_costs(
        &self,
        game: Game,
        play: &str,
        form: Form,
    ) -> anyhow::Result<Vec<(Money, usize)>> {
        let mut query = self.0.prepare(
            "SELECT cost, MAX(tickets) FROM archive_budgets
             WHERE game = ?1 AND play = ?2 AND form = ?3
               AND issue IN (SELECT issue FROM archive_summary WHERE game = ?1 ORDER BY issue DESC LIMIT 50)
             GROUP BY cost",
        )?;
        let rows = query.query_map(params![game.code(), play, form.code()], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn archive_results(
        &self,
        game: Game,
        play: &str,
        form: Form,
        cost: Option<Money>,
        limit: usize,
    ) -> anyhow::Result<Vec<(Draw, Vec<PlanResult>)>> {
        let mut query = self.0.prepare(
            "WITH recent AS (
                SELECT issue FROM archives WHERE game = ?1 ORDER BY issue DESC LIMIT ?2
             )
             SELECT d.payload, (
                 SELECT json_group_array(json(r.value)) FROM json_each(s.payload) r
                 WHERE json_extract(r.value, '$.play') = ?3
                   AND COALESCE(json_extract(r.value, '$.form'), 'single') = ?4
                   AND ((?5 IS NULL AND COALESCE(json_extract(r.value, '$.extraBudget'), 0) = 0)
                        OR json_extract(r.value, '$.cost') = ?5)
             )
             FROM recent a
             JOIN draws d ON d.game = ?1 AND d.issue = a.issue AND d.revision =
                 (SELECT MAX(revision) FROM draws WHERE game = ?1 AND issue = a.issue)
             JOIN settlements s ON d.game = s.game AND d.issue = s.issue AND d.revision = s.revision
             ORDER BY a.issue ASC",
        )?;
        let rows = query.query_map(
            params![game.code(), limit, play, form.code(), cost],
            |row| Ok((from_db(row.get(0)?, 0)?, from_db(row.get(1)?, 1)?)),
        )?;
        let mut rows: Vec<(Draw, Vec<PlanResult>)> = rows.collect::<Result<_, _>>()?;
        if form.is_dantuo() {
            // Older settlements lack banker counts. Read only the corresponding
            // frozen structures, excluding plans padded with independent lines.
            let mut shapes = self.0.prepare(
                "SELECT json_extract(p.value, '$.role'), json_extract(p.value, '$.version'),
                        json_extract(p.value, '$.structure')
                 FROM archives a, json_each(a.payload, '$.plans') p
                 WHERE a.game = ?1 AND a.issue = ?2
                    AND json_extract(p.value, '$.play') = ?3
                    AND json_extract(p.value, '$.form') = ?4
                    AND json_extract(p.value, '$.cost') = ?5
                    AND json_extract(p.value, '$.baseCount') IS NULL
                    AND json_extract(p.value, '$.structure') IS NOT NULL",
            )?;
            for (draw, results) in &mut rows {
                let Some(missing) = results.iter().find(|r| r.bankers.is_none()) else {
                    continue;
                };
                let mut plans = shapes.query(params![
                    game.code(),
                    draw.issue,
                    play,
                    form.code(),
                    missing.cost
                ])?;
                while let Some(row) = plans.next()? {
                    let role: String = row.get(0)?;
                    let version: String = row.get(1)?;
                    if let Some(r) = results
                        .iter_mut()
                        .find(|r| r.role.code() == role && r.version == version)
                    {
                        let structure: TicketStructure = from_db(row.get(2)?, 2)?;
                        r.bankers = games::forms::banker_hits(&structure, draw);
                    }
                }
            }
        }
        Ok(rows)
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

fn index_capture(db: &Connection, capture: &Capture, hash: &str) -> anyhow::Result<()> {
    let game = capture.issue.game.code();
    let issue = &capture.issue.issue;
    db.execute(
        "INSERT INTO archive_summary VALUES (?, ?, ?, ?, ?)",
        params![game, issue, capture.issue.date, capture.frozen_at, hash],
    )?;
    let mut insert = db.prepare(
        "INSERT INTO archive_budgets VALUES (?, ?, ?, ?, ?, ?)
         ON CONFLICT(game, issue, play, form, cost) DO UPDATE SET tickets=MAX(tickets, excluded.tickets)",
    )?;
    for plan in capture.plans.iter().filter(|p| p.role == Role::Primary) {
        insert.execute(params![
            game,
            issue,
            plan.play,
            plan.form.code(),
            plan.cost,
            plan.tickets.len()
        ])?;
    }
    Ok(())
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
    fn missing_banker_hits_use_frozen_numbers_and_ignore_split_tickets() -> anyhow::Result<()> {
        let mut store = Store::in_memory()?;
        let prior = draw("2026137", "2026-11-29", 7);
        let result = draw("2026138", "2026-12-01", 8);
        let issue = Issue::new(Game::Ssq, result.issue.clone(), result.date);
        let mut plan = games::forms::generate_form(
            &Request {
                game: Game::Ssq,
                issue: &issue.issue,
                play: "standard",
                count: 8,
                role: Role::Primary,
                sample: 0,
                history: std::slice::from_ref(&prior),
            },
            Form::Dantuo,
        )?;
        plan.version = "archived-version".into();
        let expected = games::forms::banker_hits(plan.structure.as_ref().unwrap(), &result);
        let mut split = plan.clone();
        split.role = Role::Challenger;
        split.base_count = Some(split.tickets.len() - 1);
        store.ingest(&[prior], issue.freeze_at)?;
        assert!(store.freeze(
            Capture {
                issue: issue.clone(),
                frozen_at: issue.freeze_at,
                input_issue: "2026137".into(),
                input_digest: "fixture".into(),
                input_revisions: Default::default(),
                rule_version: "fixture".into(),
                plans: vec![plan, split],
            },
            issue.freeze_at
        )?);
        store.ingest(&[result], issue.draw_at)?;
        store.0.execute(
            "UPDATE settlements SET payload=json_remove(payload, '$[0].bankers')",
            [],
        )?;
        let (_, rows) = store
            .archive_results(Game::Ssq, "standard", Form::Dantuo, None, 1)?
            .pop()
            .unwrap();
        assert_eq!(rows[0].bankers, expected);
        assert!(rows[1].bankers.is_none());
        let original = store.archive(Game::Ssq, &issue.issue)?.unwrap();
        assert!(original.results[0].bankers.is_none());
        Ok(())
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
        let pending = store.archive_rows(Game::Ssq, 1)?.pop().unwrap();
        assert_eq!(pending.revision, None);
        assert!(!pending.settled && !pending.excluded);

        let first = draw("2026138", "2026-12-01", 8);
        assert_eq!(
            store.ingest(std::slice::from_ref(&first), issue.draw_at)?,
            1
        );
        assert_eq!(store.draw_counts(Game::Ssq)?, (2, 2));
        assert_eq!(store.ingest(&[first], issue.draw_at)?, 0);
        assert_eq!(store.draw_counts(Game::Ssq)?, (2, 2));
        assert_eq!(
            store.ingest(&[draw("2026137", "2026-11-29", 9)], issue.draw_at)?,
            1
        );
        assert_eq!(store.draw_counts(Game::Ssq)?, (2, 3));
        assert_eq!(store.history(Game::Ssq, 1)?[0].revision, 1);
        assert_eq!(
            store.ingest(&[draw("2026138", "2026-12-01", 9)], issue.draw_at)?,
            1
        );
        assert_eq!(store.draw_counts(Game::Ssq)?, (2, 4));
        let corrected = store.archive(Game::Ssq, "2026138")?.unwrap();
        assert_eq!(corrected.draw.unwrap().revision, 2);
        assert_eq!(corrected.archive.digest, frozen.archive.digest);
        let count: usize = store
            .0
            .query_row("SELECT COUNT(*) FROM settlements", [], |row| row.get(0))?;
        assert_eq!(count, 2);
        let row = store.archive_rows(Game::Ssq, 1)?.pop().unwrap();
        assert_eq!(row.revision, Some(2));
        assert_eq!(row.digest, frozen.archive.digest);
        assert_eq!(
            row.settled,
            corrected.results.iter().all(|r| r.prize.is_some()
                && r.retention
                    .as_ref()
                    .and_then(|pair| pair.alternative.as_ref())
                    .is_none_or(|alt| alt.prize.is_some()))
        );
        assert!(!row.excluded);

        // Simulate opening a database written before summary tables existed.
        store.0.execute_batch("DROP TABLE archive_summary; DROP TABLE archive_budgets; DROP TABLE settlement_summary;")?;
        let restored = Store::create(store.0)?;
        let reopened = Store::create(restored.0)?;
        let backfilled = reopened.archive_rows(Game::Ssq, 1)?.pop().unwrap();
        assert_eq!(
            serde_json::to_value(row)?,
            serde_json::to_value(backfilled)?
        );
        assert_eq!(
            reopened.archived_costs(Game::Ssq, "standard", Form::Single)?,
            [(1600, 8)]
        );
        Ok(())
    }
}
