//! Games's endpoints, each registered with its path and access. The server checks the
//! session and the permission before a handler runs.
use super::types::{Game, GamesLibrary};
use crate::backend::{DOMAIN, GAMES, daily_word};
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
        read("/api/dsp/games/daily-word/today", PLAY, |db, c, _| {
            Reply::of(&daily_word::day(db, c)?)
        }),
        write("/api/dsp/games/daily-word/guess", PLAY, guess).changes(DOMAIN),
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
    v::fields(&input.body, &["word"])?;
    Reply::of(&daily_word::guess(
        db,
        c,
        v::text(&input.body, "word", 5, 5)?,
    )?)
}
