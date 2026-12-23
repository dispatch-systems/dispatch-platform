//! Per-game scores and saved turns. Only the table names a game's own module fixes enter SQL.
use crate::{
    api::types::GameStanding,
    backend::{dailies, wordy},
};
use dispatch_core::{
    Result,
    db::{Store, n, s},
};
use rusqlite::params;
use std::collections::{HashMap, HashSet};

/// A daily game, as its module gives it to what they share: the library's ring, the standings
/// and leaderboards, and a demo's players.
pub(crate) struct Daily {
    /// Names its tables, `games_<name>_plays` and `games_<name>_players`.
    pub name: &'static str,
    /// How many of a day's turns are played and how many there are, from what is kept of a day
    /// begun and not yet over.
    pub played: fn(&[String]) -> Result<(usize, usize)>,
    /// A demo player's day. None when the game has nothing to play that day.
    pub demo: fn(&Store, &DemoDay<'_>) -> Result<Option<Finished>>,
}

/// A day that is over: its turns, as they are kept, and what it scores.
pub(crate) type Finished = (Vec<String>, i64);

impl Daily {
    fn tables(&self) -> (String, String) {
        let name = self.name;
        (
            format!("games_{name}_plays"),
            format!("games_{name}_players"),
        )
    }
    /// Wordy's tables are older than every other game's: the streaks they keep are of solves
    /// alone, and nothing drops their rows with a deleted DSP's.
    fn is_wordy(&self) -> bool {
        self.name == "wordy"
    }
}

/// How a demo's player does on a day, for each game to play it out.
pub(crate) struct DemoDay<'a> {
    pub day: &'a str,
    /// How many guesses they take, and whether the last solves it.
    pub guesses: usize,
    pub solved: bool,
    /// From 0 to 255, and each game's own: how near a game of points comes.
    pub roll: usize,
}

/// A guess to keep: the player, their day before it and after, and what the day comes to.
pub struct Turn<'a> {
    pub dsp: &'a str,
    pub user: &'a str,
    /// The player as other DSPs see them, and whether the leaderboard lists them.
    pub name: &'a str,
    pub ranked: bool,
    pub day: &'a str,
    /// The day before, which a streak runs on from.
    pub yesterday: &'a str,
    pub before: &'a [String],
    pub after: &'a [String],
    /// What the day scores now that it is over, nothing for a miss; none while it goes on.
    pub points: Option<i64>,
}

/// Which players a leaderboard ranks, and by what.
pub struct Ranking<'a> {
    /// The days whose points are counted, first and last; none for every day there is.
    pub days: Option<(&'a str, &'a str)>,
    /// Whether only days that are over count, as on today's.
    pub over: bool,
    /// Participating DSPs keyed by ID.
    pub within: &'a HashMap<String, String>,
    /// The day before today, which a streak must reach to still run.
    pub yesterday: &'a str,
    /// How many players to list, beside the member asking.
    pub listed: i64,
    /// The member asking, listed wherever they stand.
    pub dsp: &'a str,
    pub user: &'a str,
}

/// A ranked player as kept: their DSP by its ID.
pub struct Ranked {
    pub dsp: String,
    pub user: String,
    pub name: String,
    pub rank: i64,
    pub points: i64,
    pub streak: i64,
}

/// Older releases read and maintain Wordy's solve streaks. Count completed plays
/// directly so losses saved on either side of a rollback count without a backfill.
/// CROSS JOIN keeps each active day on the outside of the loop so SQLite can
/// look up the preceding day by the complete (DSP, player, day) key.
const WORDY_STREAK: &str = "(WITH RECURSIVE run(day) AS (
    SELECT max(day) FROM games_wordy_plays
    WHERE dsp_id=p.dsp_id AND user_id=p.user_id AND day>=?3 AND points IS NOT NULL
    UNION ALL
    SELECT d.day FROM run CROSS JOIN games_wordy_plays d
    WHERE d.dsp_id=p.dsp_id AND d.user_id=p.user_id
      AND d.day=date(run.day,'-1 day') AND d.points IS NOT NULL
) SELECT count(day) FROM run)";

/// Only the member's own stats need their whole history. Consecutive completed
/// days share the same date minus their position in the sequence.
const WORDY_STANDING: &str = "WITH completed AS (
    SELECT day, julianday(day) - row_number() OVER (ORDER BY day) AS run
    FROM games_wordy_plays WHERE dsp_id=?1 AND user_id=?2 AND points IS NOT NULL
), runs AS (
    SELECT max(day) AS last_day, count(*) AS length FROM completed GROUP BY run
)
SELECT played, points, coalesce(max(length),0) AS best_streak,
       coalesce(max(length) FILTER (WHERE last_day>=?3),0) AS streak
FROM games_wordy_players LEFT JOIN runs ON true
WHERE dsp_id=?1 AND user_id=?2 GROUP BY dsp_id,user_id";

/// Every game since Wordy stores completion streaks, including zero-point finishes.
const STORED_STREAK: &str = "CASE WHEN p.solved_on>=?3 THEN p.streak ELSE 0 END";

impl Daily {
    pub(crate) fn guesses(
        &self,
        db: &Store,
        dsp: &str,
        user: &str,
        day: &str,
    ) -> Result<Vec<String>> {
        Ok(self.turns(db, dsp, user, day)?.0)
    }
    /// The player's guesses on `day`, and whether their day is over.
    pub(crate) fn turns(
        &self,
        db: &Store,
        dsp: &str,
        user: &str,
        day: &str,
    ) -> Result<(Vec<String>, bool)> {
        let (plays, _) = self.tables();
        let row = db.platform.one(
            &format!(
                "SELECT guesses, points IS NOT NULL AS finished FROM {plays} \
                 WHERE dsp_id=? AND user_id=? AND day=?"
            ),
            params![dsp, user, day],
        )?;
        Ok(row.map_or_else(Default::default, |row| {
            let guesses = s(&row, "guesses").split_whitespace();
            (
                guesses.map(str::to_owned).collect(),
                n(&row, "finished") == 1,
            )
        }))
    }
    pub(crate) fn keep_turn(&self, db: &Store, turn: &Turn<'_>) -> Result<bool> {
        let (plays, players) = self.tables();
        let db = &db.platform;
        db.transaction(|| {
            let kept = db.exec(
                &format!(
                    "INSERT INTO {plays} (dsp_id,user_id,day,guesses,points) \
                 VALUES (?1,?2,?3,?4,?5) ON CONFLICT(dsp_id,user_id,day) DO UPDATE \
                 SET guesses=excluded.guesses, points=excluded.points \
                 WHERE {plays}.guesses=?6"
                ),
                params![
                    turn.dsp,
                    turn.user,
                    turn.day,
                    turn.after.join(" "),
                    turn.points,
                    turn.before.join(" ")
                ],
            )?;
            if kept == 0 {
                return Ok(false);
            }
            if turn.before.is_empty() {
                db.exec(
                    &format!(
                        "INSERT INTO {players} (dsp_id,user_id,name,ranked,played) \
                     VALUES (?1,?2,?3,?4,1) ON CONFLICT(dsp_id,user_id) DO UPDATE \
                     SET name=excluded.name, ranked=excluded.ranked, played=played+1"
                    ),
                    params![turn.dsp, turn.user, turn.name, turn.ranked],
                )?;
            }
            // Keep writing Wordy's solve-only totals for rollback compatibility.
            match turn.points {
                None => {}
                Some(0) if self.is_wordy() => {
                    db.exec(
                        &format!("UPDATE {players} SET streak=0 WHERE dsp_id=? AND user_id=?"),
                        [turn.dsp, turn.user],
                    )?;
                }
                // Every value is read as it was before the change: the streak is a day longer
                // when the day before counted, and starts again otherwise.
                Some(points) => {
                    db.exec(
                        &format!(
                            "UPDATE {players} SET points=points+?3, solved_on=?4, \
                         streak=CASE WHEN solved_on=?5 THEN streak+1 ELSE 1 END, \
                         best_streak=max(best_streak, \
                         CASE WHEN solved_on=?5 THEN streak+1 ELSE 1 END) \
                         WHERE dsp_id=?1 AND user_id=?2"
                        ),
                        params![turn.dsp, turn.user, points, turn.day, turn.yesterday],
                    )?;
                }
            }
            Ok(true)
        })
    }
    pub(crate) fn standing(
        &self,
        db: &Store,
        dsp: &str,
        user: &str,
        yesterday: &str,
    ) -> Result<GameStanding> {
        let sql = if self.is_wordy() {
            WORDY_STANDING
        } else {
            &format!(
                "SELECT played, points, best_streak, {STORED_STREAK} AS streak \
                 FROM {} p WHERE dsp_id=?1 AND user_id=?2",
                self.tables().1
            )
        };
        let row = db.platform.one(sql, params![dsp, user, yesterday])?;
        Ok(row.map_or_else(GameStanding::default, |row| GameStanding {
            streak: n(&row, "streak"),
            best_streak: n(&row, "best_streak"),
            played: n(&row, "played"),
            points: n(&row, "points"),
        }))
    }
    pub(crate) fn ranked(&self, db: &Store, ranking: &Ranking<'_>) -> Result<Vec<Ranked>> {
        // A player's points: every day's they have, or those of the days asked for.
        let (plays, players) = self.tables();
        let streak = if self.is_wordy() {
            WORDY_STREAK
        } else {
            STORED_STREAK
        };
        let scored = match ranking.days {
            None => format!(
                "SELECT dsp_id, user_id, name, points FROM {players} \
                 WHERE ranked=1 AND dsp_id IN (SELECT key FROM json_each(?4))"
            ),
            Some(_) => format!(
                "SELECT p.dsp_id, p.user_id, p.name, sum(coalesce(d.points,0)) AS points \
                 FROM {plays} d JOIN {players} p USING (dsp_id,user_id) \
                 WHERE p.ranked=1 AND p.dsp_id IN (SELECT key FROM json_each(?4)) AND d.day BETWEEN ?1 AND ?2 {over} \
                 GROUP BY p.dsp_id, p.user_id",
                over = if ranking.over {
                    "AND d.points IS NOT NULL"
                } else {
                    ""
                }
            ),
        };
        let (first, last) = ranking.days.unwrap_or_default();
        let within = serde_json::to_string(ranking.within)?;
        if !self.is_wordy() {
            // Use the same period, completion and DSP filters as the board, before
            // placing players or limiting the results to the first page.
            let candidates: Vec<(String, String)> = db.platform.query_as(
                &format!("SELECT dsp_id,user_id FROM ({scored}) ORDER BY dsp_id"),
                [first, last, ranking.yesterday, &within],
            )?;
            reconcile_removals(self, db, &candidates)?;
        }
        // A streak only orders players level on points, and working one out reads the days it
        // ran: points alone leave out everyone whose streak can't matter, and it is worked out once.
        let rows = db.platform.all(
            &format!(
                "WITH ranked AS (SELECT *, rank() OVER (ORDER BY points DESC) AS rank \
                 FROM ({scored})), \
                 running AS MATERIALIZED (SELECT r.*, {streak} AS streak \
                 FROM ranked r JOIN {players} p USING (dsp_id,user_id) \
                 WHERE r.rank<=?7 OR (dsp_id=?5 AND user_id=?6)), \
                 placed AS (SELECT *, row_number() OVER \
                 (ORDER BY points DESC, streak DESC, name, dsp_id, user_id) AS place \
                 FROM running) \
                 SELECT * FROM placed WHERE place<=?7 OR (dsp_id=?5 AND user_id=?6) \
                 ORDER BY place"
            ),
            params![
                first,
                last,
                ranking.yesterday,
                within,
                ranking.dsp,
                ranking.user,
                ranking.listed
            ],
        )?;
        Ok(rows
            .iter()
            .map(|row| Ranked {
                dsp: s(row, "dsp_id").to_owned(),
                user: s(row, "user_id").to_owned(),
                name: s(row, "name").to_owned(),
                rank: n(row, "rank"),
                points: n(row, "points"),
                streak: n(row, "streak"),
            })
            .collect())
    }
    fn forget_player(&self, store: &Store, dsp: &str, user: &str) -> Result<()> {
        let (plays, players) = self.tables();
        for table in [plays, players] {
            store.platform.exec(
                &format!("DELETE FROM {table} WHERE dsp_id=? AND user_id=?"),
                [dsp, user],
            )?;
        }
        Ok(())
    }
}

// An older release can remove a member without running a newer game's deletion hook.
// Check ranked players against their own DSP's directory before computing ranks,
// even if the audit log expired. Unranked platform owners have no DSP membership.
fn reconcile_removals(game: &Daily, store: &Store, players: &[(String, String)]) -> Result<()> {
    for group in players.chunk_by(|a, b| a.0 == b.0) {
        let dsp = &group[0].0;
        let members: HashSet<_> = store
            .members(dsp)?
            .into_iter()
            .map(|member| member.user_id)
            .collect();
        for (_, user) in group {
            if members.contains(user)
                || (!store.config.environment.is_production() && user.starts_with("demo_"))
            {
                continue;
            }
            store
                .platform
                .transaction(|| game.forget_player(store, dsp, user))?;
        }
    }
    Ok(())
}

/// Every game since Wordy cascades from the DSP row, even on an older release. Wordy predates
/// that constraint.
pub(crate) fn forget_dsp(store: &Store, dsp: &str) -> Result<()> {
    let (plays, players) = wordy::SCORES.tables();
    for table in [plays, players] {
        store
            .platform
            .exec(&format!("DELETE FROM {table} WHERE dsp_id=?"), [dsp])?;
    }
    Ok(())
}

/// Deletes a player and their days, as their account is deleted.
pub(crate) fn forget_member(store: &Store, dsp: &str, user: &str) -> Result<()> {
    for game in dailies() {
        game.forget_player(store, dsp, user)?;
    }
    Ok(())
}
