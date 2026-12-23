//! Games's endpoints, each registered with its path and access. The server checks the
//! session and the permission before a handler runs.
use super::types::{Game, GamesLibrary, HubTicket, Introduction};
use crate::backend::{
    DOMAIN, GAMES, PAGES, categories, daily,
    hub::{self, Hub},
    huey,
    introduced::IntroducedStore,
    pin_city, slice, vault, wordy,
};
use dispatch_core::{
    Error, Result,
    db::Store,
    ensure,
    foundation::validate as v,
    server::http::{
        input::{Input, Reply},
        route::{
            Dsp, Grant, Member, PlatformOwner, Route, async_get, async_post, frames, read, write,
        },
    },
};

const PLAY: Dsp = Dsp("games.play");

pub fn routes() -> Vec<Route> {
    vec![
        read("/api/dsp/games", PLAY, library),
        write("/api/dsp/games/introduced", PLAY, introduce).changes(DOMAIN),
        frames("/api/dsp/games/frames/{frame}", PLAY, &PAGES),
        read("/api/dsp/games/{game}/leaderboard", PLAY, leaderboard),
        read("/api/dsp/games/wordy/today", PLAY, |db, c, _| {
            Reply::of(&wordy::day(db, c)?)
        }),
        write("/api/dsp/games/wordy/guess", PLAY, guess).changes(DOMAIN),
        read("/api/dsp/games/huey/today", PLAY, |db, c, _| {
            Reply::of(&huey::day(db, c)?)
        }),
        write("/api/dsp/games/huey/guess", PLAY, |db, c, input| {
            v::fields(&input.body, &["hex", "day", "turn"])?;
            Reply::of(&huey::guess(
                db,
                c,
                v::text(&input.body, "hex", 6, 6)?,
                v::text(&input.body, "day", 10, 10)?,
                v::integer(&input.body, "turn", 0, huey::ROUNDS as i64)? as usize,
            )?)
        })
        .changes(DOMAIN),
        write("/api/dsp/games/huey/report", PLAY, |db, c, input| {
            v::fields(&input.body, &["day", "turn"])?;
            huey::report(
                db,
                c,
                v::text(&input.body, "day", 10, 10)?,
                v::integer(&input.body, "turn", 0, huey::ROUNDS as i64 - 1)? as usize,
            )?;
            Ok(Reply::ok())
        })
        .changes(DOMAIN),
        read("/api/dsp/games/vault/today", PLAY, |db, c, _| {
            Reply::of(&vault::board(db, c, None)?)
        }),
        write("/api/dsp/games/vault/guess", PLAY, |db, c, input| {
            v::fields(&input.body, &["day", "turn", "code"])?;
            vault_turn(
                db,
                c,
                input,
                vault::Action::Guess(v::text(&input.body, "code", 4, 4)?),
            )
        })
        .changes(DOMAIN),
        write("/api/dsp/games/vault/hint", PLAY, |db, c, input| {
            v::fields(&input.body, &["day", "turn"])?;
            vault_turn(db, c, input, vault::Action::Hint)
        })
        .changes(DOMAIN),
        read("/api/dsp/games/vault/stats", PLAY, |db, c, _| {
            Reply::of(&vault::statistics(db, c)?)
        }),
        read("/api/dsp/games/categories/today", PLAY, |db, c, _| {
            Reply::of(&categories::board(db, c, None)?)
        }),
        write("/api/dsp/games/categories/guess", PLAY, |db, c, input| {
            v::fields(&input.body, &["day", "turn", "tiles"])?;
            let day = v::text(&input.body, "day", 10, 10)?;
            let turn = v::integer(&input.body, "turn", 0, 5)? as usize;
            let tiles = serde_json::from_value(input.body["tiles"].clone())
                .map_err(|_| Error::new("invalid_input", 400))?;
            Reply::of(&categories::board(db, c, Some((day, turn, tiles)))?)
        })
        .changes(DOMAIN),
        read("/api/dsp/games/categories/stats", PLAY, |db, c, _| {
            Reply::of(&categories::statistics(db, c)?)
        }),
        read("/api/dsp/games/slice/today", PLAY, |db, c, _| {
            Reply::of(&slice::board(db, c, None)?)
        }),
        write("/api/dsp/games/slice/cut", PLAY, slice_cut).changes(DOMAIN),
        read("/api/dsp/games/pin-city/today", PLAY, |db, c, _| {
            Reply::of(&pin_city::board(db, c, None)?)
        }),
        write("/api/dsp/games/pin-city/pin", PLAY, place_pin).changes(DOMAIN),
        async_get(
            "/api/dsp/games/today",
            PLAY,
            async |state, input, access| {
                let hub = Hub::required(&state.config)?;
                let (dsp, member) = state
                    .read(move |db| {
                        let c = access.authorize(db, &input)?;
                        Ok((c.dsp.id, c.acting.id))
                    })
                    .await?;
                Reply::of(&hub::today::of(&hub, dsp, member).await)
            },
        ),
        async_post(
            "/api/dsp/games/ticket",
            PLAY,
            async |state, input, access| {
                let hub = Hub::required(&state.config)?;
                Reply::of(&HubTicket {
                    ticket: hub::tickets::member(&state, &hub, input, access).await?,
                })
            },
        ),
        read("/api/platform/games/ticket", PlatformOwner, |db, _, _| {
            Reply::of(&HubTicket {
                ticket: hub::tickets::admin(&Hub::required(&db.config)?)?,
            })
        })
        .post(),
    ]
}

fn library(db: &Store, c: &Member, _: &Input) -> Result<Reply> {
    let introduced = db.introduced(&c.dsp.id, &c.acting.id)?;
    let today = daily::today()?;
    let mut games = Vec::with_capacity(GAMES.len());
    for game in GAMES {
        let id = game.page.address();
        games.push(Game {
            introduced: introduced.contains(&id),
            name: game.page.title.to_owned(),
            progress: game
                .daily
                .map(|daily| daily::progress(daily, db, c, &today))
                .transpose()?,
            id,
        });
    }
    Reply::of(&GamesLibrary { games })
}

fn introduce(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["game"])?;
    let game = v::text(&input.body, "game", 1, 64)?;
    ensure(
        PAGES.iter().any(|each| each.address() == game),
        "invalid_input",
        400,
    )?;
    Reply::of(&Introduction {
        first: db.introduce(&c.dsp.id, &c.acting.id, game)?,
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

fn vault_turn(db: &Store, c: &Member, input: &Input, action: vault::Action<'_>) -> Result<Reply> {
    let turn = v::integer(&input.body, "turn", 0, 9)? as usize;
    let day = v::text(&input.body, "day", 10, 10)?;
    Reply::of(&vault::board(db, c, Some((day, turn, action)))?)
}
fn slice_cut(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["day", "turn", "line"])?;
    let day = v::text(&input.body, "day", 10, 10)?;
    let turn = v::integer(&input.body, "turn", 0, slice::ROUNDS as i64)? as usize;
    let line: slice::cut::Line = serde_json::from_value(input.body["line"].clone())
        .map_err(|_| Error::new("invalid_input", 400))?;
    ensure(
        line.as_flattened()
            .iter()
            .all(|k| slice::cut::REACH.contains(k)),
        "invalid_input",
        400,
    )?;
    Reply::of(&slice::board(db, c, Some((day, turn, line)))?)
}
fn place_pin(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    v::fields(&input.body, &["day", "turn", "pin"])?;
    let day = v::text(&input.body, "day", 10, 10)?;
    let turn = v::integer(&input.body, "turn", 0, pin_city::ROUNDS as i64)? as usize;
    let pin: pin_city::cities::Spot = serde_json::from_value(input.body["pin"].clone())
        .map_err(|_| Error::new("invalid_input", 400))?;
    ensure(
        pin.iter()
            .zip(&pin_city::cities::MAP)
            .all(|(k, edges)| edges.contains(k)),
        "invalid_input",
        400,
    )?;
    Reply::of(&pin_city::board(db, c, Some((day, turn, pin)))?)
}
/// Any daily game's.
fn leaderboard(db: &Store, c: &Member, input: &Input) -> Result<Reply> {
    let game = GAMES
        .iter()
        .find(|game| game.page.address() == input.param("game"))
        .and_then(|game| game.daily)
        .ok_or_else(|| Error::new("not_found", 404))?;
    v::fields(&input.query, &["period", "scope"])?;
    let period = match v::choice(&input.query, "period", &["today", "month", "all"])? {
        "today" => daily::Period::Today,
        "month" => daily::Period::Month,
        _ => daily::Period::AllTime,
    };
    let own = v::choice(&input.query, "scope", &["all", "dsp"])? == "dsp";
    Reply::of(&daily::leaderboard(game, db, c, period, own)?)
}
