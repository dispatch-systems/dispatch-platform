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

/// One game: how its address and its folder name it, its name as people read it, whether the
/// member has been shown how to play it, and for a daily one, how much of today's they have
/// played.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Game {
    pub id: String,
    pub name: String,
    pub introduced: bool,
    /// In percent: 0 before their first turn, and 100 once their day is over. None for a game
    /// played at any time.
    pub progress: Option<u8>,
}

/// `POST /api/dsp/games/introduced`: whether this was the member's first time shown how to
/// play the game, which only one asking is ever told.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Introduction {
    pub first: bool,
}

/// `GET /api/dsp/games/wordy/today`, and what a guess answers with: the member's day.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Wordy {
    /// Wordy's day, the same at every DSP, YYYY-MM-DD.
    pub day: String,
    /// Numbered from the first shared Wordy day.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub number: i64,
    /// Next Pacific midnight in Unix milliseconds.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub resets_at: i64,
    pub result: Option<WordyResult>,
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
pub struct WordyResult {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub points: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    /// Today's rank in the player's own DSP, absent for an unranked visit.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub rank: Option<i64>,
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

/// `GET /api/dsp/games/{game}/leaderboard`: the member's own standing, and the players ranked
/// for the period asked, the first fifty and the member wherever they stand.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct GameLeaderboard {
    pub mine: GameStanding,
    pub rows: Vec<GameRank>,
}

/// A player's standing over every day they have played.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct GameStanding {
    /// The days in a row they have completed, up to today or yesterday.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub best_streak: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub played: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub points: i64,
}

/// A player on the leaderboard, as every DSP sees them: their first name and last initial, and
/// their DSP's short code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct GameRank {
    /// Where they stand: players with the same points share it.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub rank: i64,
    pub name: String,
    pub dsp: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub points: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    /// Whether they are the member asking.
    pub you: bool,
}

/// Today's palette so far. Only the current color's name is visible before guessing.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Huey {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub number: i64,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub resets_at: i64,
    pub result: Option<HueyResult>,
    pub day: String,
    pub name: Option<String>,
    pub rounds: Vec<HueyRound>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct HueyResult {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub rank: Option<i64>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct HueyRound {
    pub reported: bool,
    pub name: String,
    pub guess: String,
    pub target: String,
    pub points: u8,
}

/// A player's Vault board. Only a finished board discloses the combination.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Vault {
    pub streak: usize,
    /// Today's My DSP rank, only for a finished, ranked player.
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub rank: Option<i64>,
    /// Next Pacific midnight in Unix milliseconds.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub resets_at: i64,
    pub day: String,
    pub number: usize,
    pub limit: usize,
    pub hint_limit: usize,
    pub guesses: Vec<VaultGuess>,
    pub hints: Vec<String>,
    pub answer: Option<String>,
    pub points: Option<usize>,
    /// Opaque local draft namespace, separate for each member at each DSP.
    pub draft_key: String,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct VaultGuess {
    pub code: String,
    pub placed: usize,
    pub misplaced: usize,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct VaultStats {
    pub mine: GameStanding,
    pub opened: usize,
    pub without_hints: usize,
    pub best: Option<usize>,
    pub hints: usize,
}

/// The tiles are in their initial shuffled order. Only solved groups are shown during play.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Categories {
    pub day: String,
    pub number: usize,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub resets_at: i64,
    pub tiles: Vec<String>,
    pub turn: usize,
    pub mistakes: usize,
    pub one_away: bool,
    pub last_guess: Option<[usize; 4]>,
    pub groups: Vec<CategoryGroup>,
    pub result: Option<CategoryResult>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct CategoryGroup {
    pub title: String,
    pub level: u8,
    pub tiles: [usize; 4],
    pub solved: bool,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct CategoryResult {
    pub points: usize,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub rank: Option<i64>,
    pub history: Vec<[u8; 4]>,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct CategoryStats {
    pub mine: GameStanding,
    pub solved: usize,
    pub perfect: usize,
    pub hardest_first: usize,
}

/// The member's five cuts so far, and the shape to cut next.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct Slice {
    pub day: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub number: i64,
    /// Next Pacific midnight in Unix milliseconds.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub resets_at: i64,
    /// The corners of the shape to cut next, in a square 4000 across. None once all are cut.
    pub shape: Option<Vec<[i32; 2]>>,
    pub rounds: Vec<SliceRound>,
    pub result: Option<SliceResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct SliceRound {
    pub shape: Vec<[i32; 2]>,
    /// Two places the cut runs through, and on past.
    pub line: [[i32; 2]; 2],
    pub points: u8,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct SliceResult {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub rank: Option<i64>,
}

/// The member's five pins so far, and the city to find next.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
#[serde(rename_all = "camelCase")]
pub struct PinCity {
    pub day: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub number: i64,
    /// Next Pacific midnight in Unix milliseconds.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub resets_at: i64,
    /// The city to find next, with its state when another has its name. None once all are
    /// pinned.
    pub ask: Option<String>,
    pub rounds: Vec<PinCityRound>,
    pub result: Option<PinCityResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct PinCityRound {
    pub city: String,
    pub state: String,
    /// Where the city is, and where the pin went, in tenths of the map's units.
    pub at: [i32; 2],
    pub pin: [i32; 2],
    pub miles: u32,
    pub points: u8,
}

#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct PinCityResult {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub streak: i64,
    #[cfg_attr(feature = "ts", ts(type = "number | null"))]
    pub rank: Option<i64>,
}

/// `POST /api/dsp/games/ticket` and `POST /api/platform/games/ticket`: what signs the member, or
/// the platform owner, in at the games hub, once and for a minute.
#[derive(Clone, Debug, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct HubTicket {
    pub ticket: String,
}

/// `GET /api/dsp/games/today`: how the member's day at the games hub goes. No games where it has
/// none for the DSP or doesn't answer.
#[derive(Clone, Debug, Default, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct HubToday {
    pub games: Vec<HubGame>,
    /// The DSP's place among the DSPs today, none without one, and how many have one.
    pub rank: Option<u32>,
    pub of: u32,
}

/// One of the hub's daily games: its color, as `#rrggbb`, its cover, as a `data:` address, and
/// how much of today's the member has played, in percent.
#[derive(Clone, Debug, Deserialize, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[cfg_attr(feature = "ts", ts(export_to = "features/games/api/generated/"))]
pub struct HubGame {
    pub id: String,
    pub name: String,
    pub color: String,
    pub cover: String,
    pub progress: u8,
}
