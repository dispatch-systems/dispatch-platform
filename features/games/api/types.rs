//! What Games's endpoints answer with. Each type is written to TypeScript in
//! `generated/`, which `client.ts` imports.
use serde::{Deserialize, Serialize};

/// `GET /api/dsp/games`: the games, in the library's order.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct GamesLibrary {
    pub games: Vec<Game>,
}

/// One game: how its address and its folder name it, and its name as people read it.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
}

/// The games a member has been shown how to play, by id: their preference `games.introduced`.
/// A game that says how it is played shows that by itself once, the first time they open it.
#[derive(Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(deny_unknown_fields)]
pub struct Introduced {
    pub games: Vec<String>,
}

/// `GET /api/dsp/games/wordy/today`, and what a guess answers with: the member's day.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Wordy {
    /// The DSP's day, YYYY-MM-DD.
    pub day: String,
    /// How many guesses the day has.
    pub limit: usize,
    pub guesses: Vec<WordyGuess>,
    pub outcome: WordyOutcome,
    /// The day's word, once the member's day is over.
    pub answer: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct WordyGuess {
    pub word: String,
    /// How each of its letters compares with the day's word.
    pub marks: Vec<WordyMark>,
}

/// A guessed letter: in its place, in the word elsewhere, or not in it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub enum WordyMark {
    Right,
    Elsewhere,
    Absent,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub enum WordyOutcome {
    Playing,
    Solved,
    Missed,
}
