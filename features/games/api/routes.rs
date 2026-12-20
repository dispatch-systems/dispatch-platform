//! Games's endpoints, each registered with its path and access. The server checks the
//! session and the permission before a handler runs.
use super::types::{Game, GamesLibrary};
use crate::backend::{DOMAIN, GAMES, wordy};
use dispatch_core::{
    Result,
    db::Store,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply},
        route::{Dsp, Member, Route, frames, read, write},
    },
};

const PLAY: Dsp = Dsp("games.play");

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/dsp/games", PLAY, library),
        frames("/api/dsp/games/frames/{frame}", PLAY, GAMES),
        read("/api/dsp/games/wordy/today", PLAY, |db, c, _| {
            Reply::of(&wordy::day(db, c)?)
        }),
        write("/api/dsp/games/wordy/guess", PLAY, guess).changes(DOMAIN),
    ]
}

fn library(_: &Store, _: &Member, _: &Input) -> Result<Reply> {
    Reply::of(&GamesLibrary {
        games: GAMES
            .iter()
            .map(|game| Game {
                id: game.address(),
                name: game.title.to_owned(),
            })
            .collect(),
    })
}

fn guess(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["word", "day", "turn"])?;
    let turn = v::integer(&input.body, "turn", 0, wordy::GUESSES as i64)?;
    Reply::of(&wordy::guess(
        db,
        c,
        v::text(&input.body, "word", 5, 5)?,
        v::text(&input.body, "day", 10, 10)?,
        turn as usize,
    )?)
}
