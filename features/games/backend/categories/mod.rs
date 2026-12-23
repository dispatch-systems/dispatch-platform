//! Positions sent by the player index today's shuffle. Stored guesses use the
//! original board's indices, so dividing by four gives their difficulty colors.
mod puzzle;

use super::{
    Game,
    daily::{self, Daily, DemoDay, Finished, day_before, today},
};
use crate::api::types::{Categories, CategoryGroup, CategoryResult, CategoryStats};
use dispatch_core::{
    Error, Result,
    accounts::Context,
    db::{Store, n},
    ensure,
    server::http::Frame,
};
use puzzle::puzzle;
use serde::{Deserialize, Serialize};

pub(crate) static GAME: Game = Game {
    page: Frame {
        entry: "games.categories",
        title: "Categories",
        allows: &[],
    },
    daily: Some(&SCORES),
};
pub(crate) static SCORES: Daily = Daily {
    name: "categories",
    played,
    demo,
    legacy: None,
};

#[derive(Default, Serialize, Deserialize)]
struct Play {
    guesses: Vec<[u8; 4]>,
    solved: Vec<u8>,
}

impl Play {
    fn mistakes(&self) -> usize {
        self.guesses.len() - self.solved.len()
    }
    /// What the day scores once it is over. The third group completes the fourth, so a
    /// miss has two at most and always scores less than a solve.
    fn points(&self) -> Option<usize> {
        match (self.solved.len(), self.mistakes()) {
            (4, mistakes) => Some(100 - 25 * mistakes),
            (solved, 4) => Some(10 * solved),
            _ => None,
        }
    }
    fn guess(&mut self, guess: [u8; 4]) -> Result<()> {
        for (i, &tile) in guess.iter().enumerate() {
            ensure(
                !guess[..i].contains(&tile) && !self.solved.contains(&(tile / 4)),
                "invalid_tiles",
                422,
            )?;
        }
        ensure(
            !self
                .guesses
                .iter()
                .any(|old| guess.iter().all(|t| old.contains(t))),
            "already_tried",
            422,
        )?;
        self.guesses.push(guess);
        let level = guess[0] / 4;
        if guess.iter().all(|tile| tile / 4 == level) {
            self.solved.push(level);
            // Once three groups are known, only one choice remains.
            if self.solved.len() == 3 {
                let last = 6 - self.solved.iter().sum::<u8>();
                self.solved.push(last);
                self.guesses.push([0, 1, 2, 3].map(|i| last * 4 + i));
            }
        }
        Ok(())
    }
    fn one_away(&self) -> bool {
        self.guesses.last().is_some_and(|guess| {
            (0..4).any(|level| guess.iter().filter(|&&tile| tile / 4 == level).count() == 3)
        })
    }
}

/// The groups found or the mistakes made, whichever are more, of the four that end the day. The
/// whole play is kept as one turn.
fn played(turns: &[String]) -> Result<(usize, usize)> {
    let play: Play = serde_json::from_str(&turns[0])?;
    Ok((play.solved.len().max(play.mistakes()), 4))
}

/// A demo player's day: a mistake for each guess past the third.
fn demo(_: &Store, on: &DemoDay<'_>) -> Result<Option<Finished>> {
    let mistakes = if on.solved { on.guesses - 3 } else { 4 };
    let mut play = Play::default();
    for i in 0..mistakes {
        play.guess([0, 1, 2, 4 + i as u8])?;
    }
    if mistakes < 4 {
        for i in 0..3 {
            play.guess([0, 1, 2, 3].map(|k| i * 4 + k))?;
        }
    }
    let kept = serde_json::to_string(&play)?;
    Ok(play.points().map(|points| (vec![kept], points as i64)))
}

pub fn board(
    db: &Store,
    c: &Context,
    action: Option<(&str, usize, [usize; 4])>,
) -> Result<Categories> {
    let day = today()?;
    let puzzle = puzzle(db, &day)?;
    let (dsp, user) = (&c.dsp.id, &c.acting.id);
    let before = SCORES.guesses(db, dsp, user, &day)?;
    let mut play: Play = match before.first() {
        Some(raw) => serde_json::from_str(raw)?,
        None => Play::default(),
    };
    if let Some((shown, turn, tiles)) = action {
        ensure(
            day == shown && turn == play.guesses.len() && play.points().is_none(),
            "categories_moved",
            409,
        )?;
        ensure(tiles.iter().all(|&t| t < 16), "invalid_tiles", 422)?;
        play.guess(tiles.map(|i| puzzle.order[i]))?;
        let after = [serde_json::to_string(&play)?];
        let points = play.points().map(|p| p as i64);
        let kept = daily::keep(&SCORES, db, c, &day, &before, &after, points)?;
        ensure(kept, "categories_moved", 409)?;
    }
    let result = if let Some(points) = play.points() {
        let (streak, rank) = daily::placed(&SCORES, db, c, &day)?;
        Some(CategoryResult {
            points,
            streak,
            rank,
            history: play.guesses.iter().map(|g| g.map(|t| t / 4)).collect(),
        })
    } else {
        None
    };
    let mut positions = [0; 16];
    for (index, &tile) in puzzle.order.iter().enumerate() {
        positions[tile as usize] = index;
    }
    let mut shown = play.solved.clone();
    if result.is_some() {
        shown.extend((0..4).filter(|l| !play.solved.contains(l)));
    }
    Ok(Categories {
        resets_at: daily::resets_at(&day)?,
        day,
        number: puzzle.number,
        tiles: puzzle
            .order
            .iter()
            .map(|&t| puzzle.groups[(t / 4) as usize].words[(t % 4) as usize].clone())
            .collect(),
        groups: shown
            .into_iter()
            .map(|level| CategoryGroup {
                title: puzzle.groups[level as usize].title.clone(),
                level,
                solved: play.solved.contains(&level),
                tiles: [0, 1, 2, 3].map(|i| positions[level as usize * 4 + i]),
            })
            .collect(),
        turn: play.guesses.len(),
        mistakes: play.mistakes(),
        one_away: play.one_away(),
        last_guess: play
            .guesses
            .last()
            .map(|guess| guess.map(|tile| positions[tile as usize])),
        result,
    })
}

pub fn statistics(db: &Store, c: &Context) -> Result<CategoryStats> {
    let (dsp, user) = (&c.dsp.id, &c.acting.id);
    let row = db
        .platform
        .one(
            "SELECT count(*) FILTER (WHERE json_array_length(guesses,'$.solved')=4) AS solved,
                count(*) FILTER (WHERE points=100) AS perfect,
                count(*) FILTER (WHERE json_extract(guesses,'$.solved[0]')=3) AS hardest
         FROM games_categories_plays WHERE dsp_id=? AND user_id=?",
            [dsp, user],
        )?
        .ok_or_else(|| Error::new("categories_missing", 500))?;
    Ok(CategoryStats {
        mine: SCORES.standing(db, dsp, user, &day_before(&today()?)?)?,
        solved: n(&row, "solved") as usize,
        perfect: n(&row, "perfect") as usize,
        hardest_first: n(&row, "hardest") as usize,
    })
}

#[cfg(test)]
#[path = "../../tests/backend/categories.rs"]
mod tests;
