//! Wordy's storage, all of it in the platform's database, as every DSP shares the day's word
//! and the leaderboard: `games_wordy_days`, `games_wordy_players` and `games_wordy_plays`.
//! Only this crate writes SQL against them.
use crate::api::types::WordyStanding;
use dispatch_core::{
    Result,
    db::{Store, n, s},
};
use rusqlite::params;
use std::collections::HashMap;

/// How many players a leaderboard lists, beside the member asking.
const LISTED: i64 = 50;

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
    /// The DSP whose players alone are ranked; none for every DSP's.
    pub within: Option<&'a str>,
    /// The day before today, which a streak must reach to still run.
    pub yesterday: &'a str,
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

/// A player's streak as it stands the day after `?3`: over unless they solved that day or since.
const STREAK: &str = "CASE WHEN solved_on>=?3 THEN streak ELSE 0 END";

/// What Wordy reads and writes: each day's word, and every DSP's players and their days.
pub trait WordyStore {
    /// The word every DSP has on `day`, once the day has one.
    fn wordy_word(&self, day: &str) -> Result<Option<String>>;
    /// The last day before `day` that has a word.
    fn wordy_day_before(&self, day: &str) -> Result<Option<String>>;
    /// How many days have had each word that any day has.
    fn wordy_words_used(&self) -> Result<HashMap<String, i64>>;
    /// Keeps `word` as `day`'s while the day has none and `used` days have had the word.
    /// Changes nothing when another day's pick got there first.
    fn keep_wordy_word(&self, day: &str, word: &str, used: i64) -> Result<()>;
    /// What `user` guessed on `day`, in order.
    fn wordy_guesses(&self, dsp: &str, user: &str, day: &str) -> Result<Vec<String>>;
    /// Keeps a guess while the day as kept is still what it was before it, with what it makes
    /// of the player's standing: a day played from its first guess, its points and a streak a
    /// day longer once solved, the streak over once missed. False, changing nothing, when
    /// another guess got there first.
    fn keep_wordy_turn(&self, turn: &Turn<'_>) -> Result<bool>;
    /// The player's standing, their streak as it stands the day after `yesterday`.
    fn wordy_standing(&self, dsp: &str, user: &str, yesterday: &str) -> Result<WordyStanding>;
    /// The players `ranking` ranks, most points first: the first fifty, and the member asking
    /// wherever they stand. Players with the same points share a rank.
    fn wordy_ranked(&self, ranking: &Ranking<'_>) -> Result<Vec<Ranked>>;
}
impl WordyStore for Store {
    fn wordy_word(&self, day: &str) -> Result<Option<String>> {
        let row = self
            .platform
            .one("SELECT word FROM games_wordy_days WHERE day=?", [day])?;
        Ok(row.map(|row| s(&row, "word").to_owned()))
    }
    fn wordy_day_before(&self, day: &str) -> Result<Option<String>> {
        let row = self.platform.one(
            "SELECT day FROM games_wordy_days WHERE day<? ORDER BY day DESC LIMIT 1",
            [day],
        )?;
        Ok(row.map(|row| s(&row, "day").to_owned()))
    }
    fn wordy_words_used(&self) -> Result<HashMap<String, i64>> {
        let rows = self.platform.all(
            "SELECT word, count(*) AS days FROM games_wordy_days GROUP BY word",
            [],
        )?;
        Ok(rows
            .iter()
            .map(|row| (s(row, "word").to_owned(), n(row, "days")))
            .collect())
    }
    fn keep_wordy_word(&self, day: &str, word: &str, used: i64) -> Result<()> {
        self.platform.exec(
            "INSERT INTO games_wordy_days (day,word) SELECT ?1,?2 \
             WHERE NOT EXISTS (SELECT 1 FROM games_wordy_days WHERE day=?1) \
             AND (SELECT count(*) FROM games_wordy_days WHERE word=?2)=?3",
            params![day, word, used],
        )?;
        Ok(())
    }
    fn wordy_guesses(&self, dsp: &str, user: &str, day: &str) -> Result<Vec<String>> {
        let row = self.platform.one(
            "SELECT guesses FROM games_wordy_plays WHERE dsp_id=? AND user_id=? AND day=?",
            params![dsp, user, day],
        )?;
        Ok(row.map_or_else(Vec::new, |row| {
            s(&row, "guesses")
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        }))
    }
    fn keep_wordy_turn(&self, turn: &Turn<'_>) -> Result<bool> {
        let db = &self.platform;
        db.transaction(|| {
            let kept = db.exec(
                "INSERT INTO games_wordy_plays (dsp_id,user_id,day,guesses,points) \
                 VALUES (?1,?2,?3,?4,?5) ON CONFLICT(dsp_id,user_id,day) DO UPDATE \
                 SET guesses=excluded.guesses, points=excluded.points \
                 WHERE games_wordy_plays.guesses=?6",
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
                    "INSERT INTO games_wordy_players (dsp_id,user_id,name,ranked,played) \
                     VALUES (?1,?2,?3,?4,1) ON CONFLICT(dsp_id,user_id) DO UPDATE \
                     SET name=excluded.name, ranked=excluded.ranked, played=played+1",
                    params![turn.dsp, turn.user, turn.name, turn.ranked],
                )?;
            }
            match turn.points {
                None => {}
                Some(0) => {
                    db.exec(
                        "UPDATE games_wordy_players SET streak=0 WHERE dsp_id=? AND user_id=?",
                        [turn.dsp, turn.user],
                    )?;
                }
                // Every value is read as it was before the change: the streak is a day longer
                // when the day before was solved, and starts again otherwise.
                Some(points) => {
                    db.exec(
                        "UPDATE games_wordy_players SET points=points+?3, solved_on=?4, \
                         streak=CASE WHEN solved_on=?5 THEN streak+1 ELSE 1 END, \
                         best_streak=max(best_streak, \
                         CASE WHEN solved_on=?5 THEN streak+1 ELSE 1 END) \
                         WHERE dsp_id=?1 AND user_id=?2",
                        params![turn.dsp, turn.user, points, turn.day, turn.yesterday],
                    )?;
                }
            }
            Ok(true)
        })
    }
    fn wordy_standing(&self, dsp: &str, user: &str, yesterday: &str) -> Result<WordyStanding> {
        let row = self.platform.one(
            &format!(
                "SELECT played, points, best_streak, {STREAK} AS streak \
                 FROM games_wordy_players WHERE dsp_id=?1 AND user_id=?2"
            ),
            params![dsp, user, yesterday],
        )?;
        Ok(
            row.map_or_else(WordyStanding::default, |row| WordyStanding {
                streak: n(&row, "streak"),
                best_streak: n(&row, "best_streak"),
                played: n(&row, "played"),
                points: n(&row, "points"),
            }),
        )
    }
    fn wordy_ranked(&self, ranking: &Ranking<'_>) -> Result<Vec<Ranked>> {
        // A player's points: every day's they have, or those of the days asked for.
        let scored = match ranking.days {
            None => format!(
                "SELECT dsp_id, user_id, name, points, {STREAK} AS streak \
                 FROM games_wordy_players p WHERE ranked=1 AND dsp_id IN (SELECT key FROM json_each(?4))"
            ),
            Some(_) => format!(
                "SELECT p.dsp_id, p.user_id, p.name, sum(coalesce(d.points,0)) AS points, \
                 {STREAK} AS streak \
                 FROM games_wordy_plays d JOIN games_wordy_players p USING (dsp_id,user_id) \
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
        let rows = self.platform.all(
            &format!(
                "WITH scored AS ({scored}), placed AS (SELECT *, \
                 rank() OVER (ORDER BY points DESC) AS rank, \
                 row_number() OVER (ORDER BY points DESC, streak DESC, name, dsp_id, user_id) \
                 AS place FROM scored) \
                 SELECT * FROM placed WHERE place<=?7 OR (dsp_id=?5 AND user_id=?6) \
                 ORDER BY place"
            ),
            params![
                first,
                last,
                ranking.yesterday,
                serde_json::to_string(ranking.within)?,
                ranking.dsp,
                ranking.user,
                LISTED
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
}

/// Deletes a deleted DSP's players and their days.
pub(crate) fn forget_dsp(store: &Store, dsp: &str) -> Result<()> {
    for table in ["games_wordy_plays", "games_wordy_players"] {
        store
            .platform
            .exec(&format!("DELETE FROM {table} WHERE dsp_id=?"), [dsp])?;
    }
    Ok(())
}

/// Deletes a player and their days, as their account is deleted.
pub(crate) fn forget_member(store: &Store, dsp: &str, user: &str) -> Result<()> {
    for table in ["games_wordy_plays", "games_wordy_players"] {
        store.platform.exec(
            &format!("DELETE FROM {table} WHERE dsp_id=? AND user_id=?"),
            [dsp, user],
        )?;
    }
    Ok(())
}
