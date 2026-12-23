//! Shared calendar, player identity and standings for daily games.
mod storage;
use crate::api::types::{DailyResult, GameLeaderboard, GameRank};
use dispatch_core::{Error, Result, accounts::Context, db::Store, ensure, foundation::clock};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::collections::HashMap;
use storage::Ranking;
pub(crate) use storage::{Daily, DemoDay, Finished, Legacy, Turn, forget_dsp, forget_member};

/// Where the day turns, at midnight, for every DSP wherever it is.
pub(super) const ZONE: &str = "America/Los_Angeles";

/// How many players a leaderboard lists, beside the member asking.
const LISTED: i64 = 50;

/// The days a leaderboard counts.
#[derive(Clone, Copy)]
pub(crate) enum Period {
    Today,
    Month,
    AllTime,
}

/// Today, YYYY-MM-DD.
pub(crate) fn today() -> Result<String> {
    Ok(clock::today(&clock::zone(ZONE)?).to_string())
}

/// The next Pacific midnight, including on days with a daylight saving change.
pub(crate) fn resets_at(day: &str) -> Result<i64> {
    let tomorrow = clock::date(day)?
        .tomorrow()
        .map_err(|_| Error::new("invalid_date", 400))?;
    clock::instant(&clock::zone(ZONE)?, tomorrow.at(0, 0, 0, 0))
        .ok_or_else(|| Error::new("invalid_date", 400))
}

/// The day before `day`, both written YYYY-MM-DD.
pub(crate) fn day_before(day: &str) -> Result<String> {
    let before = clock::date(day)?.yesterday();
    Ok(before
        .map_err(|_| Error::new("invalid_date", 400))?
        .to_string())
}

/// The member as every DSP's players see them: their first name and last initial.
fn short_name(c: &Context) -> String {
    let user = &c.acting;
    match user.last_name.trim().chars().next() {
        Some(initial) => format!("{} {initial}.", user.first_name.trim()),
        None => user.first_name.trim().to_owned(),
    }
}

/// Keeps the member's turn: `day` as it was `before` it and is `after`, and what the day scores
/// once it is over. False when the day has moved on since `before`. A platform owner looking into
/// a DSP plays unranked: their account is none of its people.
fn keep(
    game: &Daily,
    db: &Store,
    c: &Context,
    day: &str,
    before: &[String],
    after: &[String],
    points: Option<i64>,
) -> Result<bool> {
    game.keep_turn(
        db,
        &Turn {
            dsp: &c.dsp.id,
            user: &c.acting.id,
            name: &short_name(c),
            ranked: !c.acting.platform_owner,
            day,
            yesterday: &day_before(day)?,
            before,
            after,
            points,
        },
    )
}

/// One member's day at a game: read with `read`, given a turn by adding it to `turns`, and saved
/// with `keep`.
pub(crate) struct MemberDay<'a> {
    game: &'static Daily,
    db: &'a Store,
    c: &'a Context,
    pub day: String,
    /// Their turns so far, as they are kept.
    pub turns: Vec<String>,
    /// The turns the day was read with, which a save must still find there.
    before: Vec<String>,
}

impl<'a> MemberDay<'a> {
    pub(crate) fn read(
        game: &'static Daily,
        db: &'a Store,
        c: &'a Context,
        day: String,
    ) -> Result<Self> {
        let before = game.guesses(db, &c.dsp.id, &c.acting.id, &day)?;
        Ok(Self {
            game,
            db,
            c,
            day,
            turns: before.clone(),
            before,
        })
    }

    /// Refuses a turn made on a board that is behind: one `shown` for another day, or not
    /// `current` with the turns this one has.
    pub(crate) fn expect(&self, shown: &str, current: bool) -> Result<()> {
        self.unmoved(self.day == shown && current)
    }

    /// Saves the turns, and what the day scores once it is over. Refused when the day has moved
    /// on since it was read.
    pub(crate) fn keep(&self, points: Option<i64>) -> Result<()> {
        let (before, after) = (&self.before, &self.turns);
        let kept = keep(self.game, self.db, self.c, &self.day, before, after, points)?;
        self.unmoved(kept)
    }

    fn unmoved(&self, ok: bool) -> Result<()> {
        ensure(ok, &format!("{}_moved", self.game.name), 409)
    }

    /// The play of a game that keeps the whole of a day's as one turn.
    pub(crate) fn play<P: Default + DeserializeOwned>(&self) -> Result<P> {
        match self.turns.first() {
            Some(kept) => Ok(serde_json::from_str(kept)?),
            None => Ok(P::default()),
        }
    }

    /// Makes `play` the day's one turn.
    pub(crate) fn set_play(&mut self, play: &impl Serialize) -> Result<()> {
        self.turns = vec![serde_json::to_string(play)?];
        Ok(())
    }

    /// The member's streak, and their rank among their own DSP's players that day: none while
    /// their day goes on, or when the leaderboard leaves them out.
    pub(crate) fn placed(&self) -> Result<DailyResult> {
        let Self {
            game, db, c, day, ..
        } = self;
        let yesterday = day_before(day)?;
        let alone = game.ranked(
            db,
            &Ranking {
                days: Some((day, day)),
                over: true,
                within: &HashMap::from([(c.dsp.id.clone(), String::new())]),
                yesterday: &yesterday,
                listed: 0,
                dsp: &c.dsp.id,
                user: &c.acting.id,
            },
        )?;
        if let Some(player) = alone.first() {
            return Ok(DailyResult {
                streak: player.streak,
                rank: Some(player.rank),
            });
        }
        let mine = game.standing(db, &c.dsp.id, &c.acting.id, &yesterday)?;
        Ok(DailyResult {
            streak: mine.streak,
            rank: None,
        })
    }
}

/// What the game gives every DSP on `day`: its number, and the `column` of the game's own. `add`
/// saves the day's for its first opener, changing nothing when another got there first.
pub(crate) fn puzzle(
    game: &Daily,
    db: &Store,
    day: &str,
    column: &str,
    add: impl FnOnce() -> Result<usize>,
) -> Result<Value> {
    let name = game.name;
    let read = || {
        db.platform.one(
            &format!("SELECT number,{column} FROM games_{name}_days WHERE day=?"),
            [day],
        )
    };
    if let Some(row) = read()? {
        return Ok(row);
    }
    add()?;
    read()?.ok_or_else(|| Error::new(format!("{name}_missing"), 500))
}

/// How much of `day`'s game the member has played, in percent: nothing before their first turn,
/// and all of it once their day is over, however few turns that took.
pub(crate) fn progress(game: &Daily, db: &Store, c: &Context, day: &str) -> Result<u8> {
    let (turns, over) = game.turns(db, &c.dsp.id, &c.acting.id, day)?;
    if over {
        return Ok(100);
    }
    if turns.is_empty() {
        return Ok(0);
    }
    let (played, whole) = (game.played)(&turns)?;
    // A day begun shows that it is, as Vault's does with only a hint taken.
    Ok((100 * played / whole).clamp(1, 99) as u8)
}

/// The member's standing, and the players `period` ranks: every DSP's, or their own DSP's
/// alone when `own`.
pub(crate) fn leaderboard(
    game: &Daily,
    db: &Store,
    c: &Context,
    period: Period,
    own: bool,
) -> Result<GameLeaderboard> {
    standings(game, db, c, &today()?, period, own)
}

/// The leaderboard as it stands on `day`.
pub(crate) fn standings(
    game: &Daily,
    db: &Store,
    c: &Context,
    day: &str,
    period: Period,
    own: bool,
) -> Result<GameLeaderboard> {
    let (month, yesterday) = (&day[..7], day_before(day)?);
    let (first, last) = (format!("{month}-01"), format!("{month}-31"));
    // The caller's own DSP has already admitted them. Across DSPs, exclude an inactive
    // DSP or one that switched Games off before assigning ranks and cutting the list.
    let mut codes = HashMap::new();
    if own {
        codes.insert(c.dsp.id.clone(), c.dsp.code.clone().unwrap_or_default());
    } else {
        for dsp in db.served_dsps()? {
            if db
                .stored_features(&dsp)?
                .features()
                .iter()
                .any(|id| id == "games")
            {
                codes.insert(dsp.id, dsp.code.unwrap_or_default());
            }
        }
    }
    let ranked = game.ranked(
        db,
        &Ranking {
            days: match period {
                Period::Today => Some((day, day)),
                Period::Month => Some((&first, &last)),
                Period::AllTime => None,
            },
            over: matches!(period, Period::Today),
            within: &codes,
            yesterday: &yesterday,
            listed: LISTED,
            dsp: &c.dsp.id,
            user: &c.acting.id,
        },
    )?;
    let mut rows = Vec::with_capacity(ranked.len());
    for player in ranked {
        let dsp = codes[&player.dsp].clone();
        rows.push(GameRank {
            you: player.dsp == c.dsp.id && player.user == c.acting.id,
            rank: player.rank,
            name: player.name,
            dsp,
            points: player.points,
            streak: player.streak,
        });
    }
    Ok(GameLeaderboard {
        mine: game.standing(db, &c.dsp.id, &c.acting.id, &yesterday)?,
        rows,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/daily.rs"]
mod tests;
