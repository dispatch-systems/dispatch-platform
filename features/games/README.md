# Games

A library of games a DSP's members play. The Games page lists them, the daily ones first, each
in a ring that fills as the member's day in it goes on, and opens one in a frame that fills the
page.

- **Switch:** `games`, off for every DSP until the platform owner switches it on.
- **Permissions:** `games.play`. Only owners hold it until a role grants it.
- **API:** behind `games.play`, all of it.
  - `GET /api/dsp/games`: the games, in the library's order, whether the member has been shown
    how to play each, and how much of today's they have played, in percent: `progress`, which
    a game that isn't daily has none of.
  - `POST /api/dsp/games/introduced`: keeps that they have been, and answers whether it is new,
    which only one asking is ever told.
  - `GET /api/dsp/games/frames/{game}`: a game's page, for the frame that shows it.
  - `GET /api/dsp/games/wordy/today` and `POST /api/dsp/games/wordy/guess`: Wordy's
    day.
  - `GET /api/dsp/games/{game}/leaderboard?period=today|month|all&scope=all|dsp`: in any daily
    game, the member's standing, and the players ranked.
- **Data:** in each DSP's own database, `games_introduced`: the games each member has been
  shown how to play. In the platform's, as every DSP shares them, `games_wordy_days`: Wordy's
  word on each day; `games_wordy_plays`: what each player guessed each day, and what the day
  scored; and `games_wordy_players`: each player's standing, and their name as other DSPs see
  it. A removed member's rows go with their account, and a deleted DSP's with the DSP.
- **Page:** Games, in a DSP's sidebar. `?game=<id>` names the game that is open.

On a server with a games hub (**The hub**), the page is the hub instead, and none of the games
here is shown.

## A game

A game is a frame (`core/server/backend/http/frame.rs`): a page of its own, served at the DSP's
address only to a member who may play, under security rules of its own. It starts with the
dashboard's rules, and what one game is allowed beyond them reaches no other game and no other
page. Every DSP with Games switched on has every game.

A game's page holds no session. What it needs of the server it asks of the Games page, which
calls the game's own routes for it, `/api/dsp/games/<game>/<path>`, and nothing else.

## Making a game

Nothing the games share names one of them: a game is its folder, its module and its line in the
library. Every one starts with these.

1. **Its folder,** `frontend/frames/<name>/`, named in snake_case:
   - `frame.tsx` calls `startGame((server) => <YourGame server={server} />)` from
     `frontend/game/`. That gives it the dashboard's colors, type, controls and theme.
   - `cover.svg` is its picture in the library, 16 by 10. A daily game's is shown in a circle,
     so its background runs on 60 above and below, which makes it square.
   - `about.ts` exports `about`, what the Games page shows around it (`frontend/game/about.ts`),
     all of it optional: `HowToPlay`, which also shows by itself the first time a member ever
     opens the game; `Statistics`; a high contrast; and the `share` that makes a card of its
     result.
2. **Its module,** `backend/<name>/`, exports `GAME`: a `Frame` whose `entry` is `games.<name>`
   and whose `title` is its name in the library, and `daily`, what it shares with the other daily
   games, or `None` for a game played at any time, which is listed under Games. Its address is
   its name with `-` for `_`.
3. **Its line** in `GAMES` (`backend/mod.rs`), where the library shows it.

That is a whole game that needs no server. The build finds the folder, and the library lists it.

### A daily game

Its `daily` is a `Daily` (`backend/daily/storage.rs`): its name, how much of a day is played, and
a demo player's day, with no `legacy`, which is for Wordy's older tables. From those it has its ring, its leaderboard and its button, streaks,
standings, demo players, and the removal of a member's plays with their account. It also has:

- **Its tables,** in a migration and in `feature.rs`'s `tables`: `games_<name>_plays` and
  `games_<name>_players`, with the columns `migrations/platform/0008_pin_city.sql` gives them, and
  `games_<name>_days` for what every DSP is given that day.
- **`GET today`,** which the Games page asks for as it opens the game, before the game itself does.
- **Its puzzle,** read with `daily::puzzle`, which saves the day's for its first opener.
- **Its turns,** each kept through `daily::MemberDay`, which refuses one made on a board that is
  behind.

A game of five rounds of up to 100 points has more made: `useRounds`, `Rounds.tsx` and
`scores.ts` in `frontend/game/`.

### A game with a server

A game that keeps something, or hides something from its players, has routes under
`/api/dsp/games/<its address>/` in `api/routes.rs`, each one part of a path below it. Its page
calls them with `server.read(path)` and `server.send(path, body)`; a refusal rejects with
`GameRefused` and the route's code.

What it is allowed beyond the dashboard's rules is in its `Frame`'s `allows`, as
`("script-src", "'wasm-unsafe-eval'")` for an engine built to WebAssembly.

Keep a game's rules apart from what draws them, as Wordy's `board.ts` is, so they are
tested without a page.

## Wordy

Each day a DSP's members guess one five-letter word in six guesses, the same word for all of
them and at every DSP. A letter in its place is green, one elsewhere in the word is yellow, and
one not in it is dark.

- The day turns at midnight Pacific time for every DSP, wherever it is. Only today is played,
  so a day missed is gone.
- Every day takes a word, opened or not, from the first day anyone plays. Each assignment
  in `games_wordy_days` permanently retires that answer across all DSPs. Existing days
  keep their words, including ones since removed from `backend/wordy/answers.txt`.
  Add reviewed words before the unused pool runs out. An exhausted pool returns
  `wordy_exhausted` for unassigned days and never recycles a word.
- It is picked with the server's key, so the list and the date tell no one what it is. It stays
  on the server until a member's day is over: the server marks each guess.
- A guess is any word in `backend/wordy/guesses.txt`.
- A guess names the board it was typed on, its day and how many guesses it shows. One from a
  board that is behind (yesterday's, or one another tab or a lost answer has moved on) takes
  no guess: the page shows the day as it stands. The page also checks at Pacific midnight,
  on reconnect and on returning to the tab. If the answer to a guess is lost it reads the
  board again, keeping an unsubmitted word on an unchanged turn.
- The lists are based on [SCOWL](http://wordlist.aspell.net), with its copyright notice
  beside them. `tooling/wordy-lists.ts` expands the guess dictionary only. Review daily
  answers by hand. Keep them out of `tooling/wordy-blocked.txt` (workplace exclusions)
  and `tooling/wordy-guess-only.txt` (valid guesses excluded from daily selection).

### Scores and the leaderboard

- A day counts as played from its first guess. Solved, it scores six points on the first guess
  down to one on the sixth; missed or left unfinished, it scores nothing.
- A streak counts consecutive completed days, including a loss after six guesses. Only a day
  left unfinished or skipped breaks it. Both current and best runs come from scored
  plays. The stored win-only counters remain compatible with older releases.
- Puzzles are numbered from the first shared day, including unopened days. A finished game
  shows the next Pacific midnight, score, streak and today's My DSP rank. Share result copies
  the number, attempt count or X, marks and streak. The browser remembers high contrast,
  which adds distinct symbols to tiles and keys.
- The leaderboard ranks players by their points today, this calendar month or over all time,
  every DSP's or the member's own DSP's alone. Players with the same points share a rank. It
  lists the first fifty, and the member asking wherever they stand. Today's lists a player
  once their day is over. Across DSPs only active DSPs with Games on are ranked. Switching
  Games off keeps the scores for when it returns. A visibility change alone keeps it on.
- A player is an account at a DSP, shown to every DSP's players by first name, last initial
  and their DSP's short code, and by nothing else. A platform owner looking into a DSP plays
  unranked, as their account is none of its people.
- A development or preview DSP has four made-up players (`backend/demo.rs`), never on
  Production.

## Huey

Five color names a day, shared across DSPs and reset at midnight Pacific. A player chooses
hue and saturation on a wheel and adjusts brightness. The server scores the submitted sRGB
hex against the target using CIE94 (graphic arts, D65, guess as reference). Each round earns
100 minus the difference, rounded to the nearest integer with a floor of zero. Five completed
rounds earn their sum and extend the streak. Unfinished palettes can be resumed that day.

- `GET /api/dsp/games/huey/today` and `POST /api/dsp/games/huey/guess` return completed
  comparisons and the current prompt. A guess names its day and round to reject stale boards.
- Its leaderboard follows Wordy's ranking and privacy rules. Each game keeps its own scores. The platform tables
  `games_huey_days`, `games_huey_plays` and `games_huey_players` keep the day's ordered targets,
  each account's guesses and points, and its leaderboard standing.
- The first opener sets the day's palette. The server chooses the least-used shades first,
  preferring distinct colors, a familiar first prompt and a less obvious last one.
  `tooling/huey-colors.ts` screens and deduplicates the [Color Name List](https://github.com/meodai/color-names)
  for the local pool. Its MIT notice is beside `backend/huey/colors.txt`. No list is shipped
  to the browser or fetched at runtime.

Each new turn starts on white with the wheel centered and brightness at 100%. Huey rechecks
the saved board on reconnect, tab return, Pacific midnight and an interrupted guess. A refresh
keeps the current selection on an unchanged turn. The puzzle number counts saved palettes.

Results let a player revisit each comparison. They show the best match, completion streak,
Today / My DSP rank and time to the next puzzle. The Games page gets only the puzzle number,
five scores and streak for sharing. It renders a PNG locally and offers compact text. Neither
includes the prompts, hex values, identity or DSP. A device that supports sharing files can
open its share sheet.

### Color review

- The generator accepts only the pinned source CSV. For a new revision review the added
  and changed name/hex pairs, including creative names, before updating the digest. Keep
  misleading or ambiguous clues in `tooling/huey-quarantine.txt` (reasons then name) and
  regenerate. Existing palettes are snapshots and never rejoin the new list by name.
- `tooling/huey-references.txt` records the matching [CSS named colors](https://www.w3.org/TR/css-color-4/#named-colors)
  and [xkcd survey](https://xkcd.com/color/rgb.txt) (CC0) values, then the Huey name.
  A dash means no match. Refresh these for changed names, ignoring case and, for CSS,
  spaces. Each published guess must earn at least 80 against the target. This is a review
  threshold only. The survey measures common usage, and neither list defines every name.
- Tests also flag near-identical spellings, obvious color family mismatches and Light/Dark
  inversions of at least ten CIELAB lightness units. Review flags before restoring a clue.
- After a reveal, `POST /api/dsp/games/huey/report` takes the day and zero-based turn.
  The platform keeps one flag per player and revealed turn in `games_huey_reports`.
  Deleting the play removes its flags. Reports never change scores or automatically ban
  a color. For review, count flags by saved target without returning player details.

```sql
SELECT name, hex, count(*) AS reports
FROM games_huey_reports JOIN games_huey_days USING (day, turn)
GROUP BY name, hex ORDER BY reports DESC, name;
```

## Vault

The same four distinct digits for every DSP each Pacific day, including a possible leading
zero. Six attempts. Each gets counts of placed and misplaced digits, never which ones.
Only a finished board includes the answer. A solve scores ten less one per miss and two
per hint, at least one. A miss on the last attempt scores zero. Finishing by solving or
using all six guesses extends the streak. An unfinished or skipped day breaks it at Pacific
midnight. The final board shows the code, score, streak, today's My DSP rank and a countdown
to that reset. Shared results include only the puzzle number, attempt count, feedback totals,
points and hint count. Ranking periods, DSP scope and player removal work as in Wordy.

- All routes require `games.play`. Under `/api/dsp/games/vault/`, `GET today` returns the
  current board. `POST guess` sends the code, day and turn. `POST hint` sends day and turn.
  The turn counts guesses and hints together, so a stale or retried write spends nothing.
  A first guess or hint starts the player's day. `GET stats` returns personal statistics
  and `GET leaderboard` takes the same period and scope as Wordy's.
- The platform stores each day's numbered combination in `games_vault_days`, the player's
  guesses and hint facts as JSON and final score in `games_vault_plays`, and the player's
  public name and totals in `games_vault_players`. The browser keeps only the unfinished
  code under a member- and DSP-specific key for the current day and attempt.
- Each requested hint filters the 5,040 combinations by prior feedback and paid hints.
  Prefer a different kind that divides the remaining possibilities roughly in half.
  Choose randomly among comparable facts. Never charge for a redundant hint, a fourth
  hint or reopening one already used.

## Categories

Every DSP plays the same shuffled board each Pacific day. The server assigns the first
opener a numbered board drawn at random from the least-used puzzles. It saves the source
date and permutation in `games_categories_days`. The source is the supplied Connections
archive, keyed by original date in `backend/categories/puzzles.json`. The empty board
on April 1, 2025 is omitted. Group order is yellow, green, blue, purple, including the
entries without explicit difficulty from September 20, 2025. Keep assigned dates and tile
positions stable. The contributor confirmed redistribution rights for this archive.

Under `/api/dsp/games/categories/`, `GET today` gives the player the shuffled tiles and
any groups solved. `POST guess` accepts four distinct positions on the shown day and turn.
Repeated guesses in any order cost nothing. A miss with three matching tiles is one away.
The third correct group completes the fourth. Four mistakes end the game. A solve
scores 100 points less 25 per mistake, and a miss 10 per group solved. Only the final reply includes the whole solution and the color
history for sharing. Correct groups gather into their row before the title appears.
Reduced motion skips the sequence. Categories and Huey share the PNG export controls.
The Categories card contains the puzzle number, score, solved count, streak and guess
colors, with shapes in high contrast. Words and answers stay off the card.

`GET stats` and `GET leaderboard` use `games_categories_plays` (guesses and solved group
indices as JSON, plus final points) and `games_categories_players` (standing and shared
name). The same Games permission, completion streaks, period and DSP choices, ranking
and deletion rules apply as for Vault.

## Slice

Five shapes a day, the same at every DSP, each cut in two with one straight line. The rounds
ask for a half, a half, a third, a quarter and a fifth. The smaller piece counts, whichever
side it is on: a round earns 100 points less 8 for each percent it is from the goal, never
under zero. Five cuts earn their sum and extend the streak. An unfinished day can be resumed
until midnight Pacific.

- A finger swipes across the shape. A mouse clicks where the cut starts and then where it
  ends, or drags. Escape or a click back on the start takes the start away. A line that
  misses the shape, or takes off less than half a percent, costs nothing.
- Under `/api/dsp/games/slice/`, `GET today` gives the cuts made and the next shape, never one
  after it. `POST cut` takes the line as two points, with the day and turn it was made on to
  reject a stale board. `GET leaderboard` takes the same period and scope as Wordy's.
- The page draws a cut and its points at once and sends only the line. The server works out
  the points it keeps (`backend/slice/cut.rs`) and the page's come from the same sums
  (`frontend/frames/slice/cut.ts`). `tests/support/slice-cuts.json` holds both to one set of
  answers. A cut that couldn't be saved stays on the board to send again.
- `backend/slice/shapes.rs` draws the day's shapes at random for its first opener: five of
  eight kinds in any order, each with its own corners, stretch and tilt. They are kept,
  numbered, in `games_slice_days`, so every DSP gets the same ones and a change to how they
  are drawn never touches a day already played. `games_slice_plays` keeps each player's lines
  and points and `games_slice_players` their standing. Ranking, streaks and deletion work as
  in Huey.
- The share card has the puzzle number, scores, streak and how much each cut took off. It
  never shows a shape.

## Pin City

Five cities a day, the same at every DSP, each to be found on a map of the lower 48. A round
earns 100 points within 25 miles of its city and one less for every five miles after that, never
under zero. Five pins earn their sum and extend the streak. An unfinished day can be resumed
until midnight Pacific.

- A click or a tap puts the pin down, a drag moves it, and Lock in keeps it. A finger hides what
  is under it, so it is shown larger above.
- Under `/api/dsp/games/pin-city/`, `GET today` gives the pins placed and the next city's name.
  `POST pin` takes a pin's place, with the day and turn it was placed on to reject a stale board.
  Where a city is, and the points, only come back once its pin is kept. `GET leaderboard` takes
  the same period and scope as Wordy's.
- `backend/pin_city/cities.txt` has the lower 48's cities of 100,000 people or more, without
  those within 20 miles of a bigger one, a line each: name, state, latitude and longitude, then
  `shared` when another place of 40,000 or more has the name, which is then asked for with its
  state. Who lives where is the Census Bureau's 2024
  estimate, and where a city is the Geological Survey's Geographic Names, both in the public
  domain.
- The day's first opener has its five chosen at random from those asked for least, so none comes
  back until every other has been. They are kept, numbered, in `games_pin_city_days` with where
  they are, so a change to the list never touches a day already played. `games_pin_city_plays`
  keeps each player's pins and points and `games_pin_city_players` their standing. Ranking,
  streaks and deletion work as in Huey.
- Places are in tenths of the units of [us-atlas](https://github.com/topojson/us-atlas)'s Albers
  map (ISC, from the Census Bureau's boundaries), which `frontend/frames/pin_city/states.json`
  draws a state at a time, its outlines simplified. `cities::place` puts a city on it with the
  same projection, and miles are measured across it.
- The share card has the puzzle number, scores, streak and how many miles off each pin was. It
  never names a city.

## The hub

The games hub is a site of its own, `dispatch-systems/dispatch-games`, with every DSP's players
in one place. A server is given one by its environment variables, declared in `env`, a group it
needs whole: `DISPATCH_DEV_GAMES_HUB_ORIGIN` and `…_GAMES_HUB_SECRET` on Dev and its previews, or
`DISPATCH_PRODUCTION_…` on Production. The origin is `https://` and a host alone, or off
Production `http://localhost:<port>`, and the secret is the hub's own `DISPATCH_SECRET`. With only
one of them, or an origin that isn't one, the server refuses to start. Without them there is no
hub: its routes answer 404, nothing calls it, and the Games page is this feature's own.

With one:

- **The Games page** is the hub in a frame that fills it (`frontend/hub/`), at the address
  `?at=/wordy` names, which follows the hub's own steps. `GET /api/site` gives the hub's address,
  as each address a server's settings give a `page_sources` entry, so the frame starts at once,
  and the Content-Security-Policy lets the dashboard frame that one address. The two talk by
  `postMessage`, and only four messages of the hub's are taken (`frontend/hub/messages.ts`): its
  page is up, it needs a ticket, it takes a step to another of its pages or back to one, and which
  is up. An address must be a path of its own. The browser's history is the dashboard's alone, as
  a frame's own steps lead nowhere once it is opened again: each step adds to it, and Back,
  Forward and links tell the hub which page to show. On a phone, an open game takes the place of
  the app's bar.
- **The platform owner's sidebar** has Games too: the hub's administration, in the same frame.
- **Tickets** (`backend/hub/tickets.rs`) sign a browser in there, once and for a minute:
  `POST /api/dsp/games/ticket`, behind `games.play`, as the member, and as the hub's
  administrator for a platform owner who isn't linked to a member there; and
  `POST /api/platform/games/ticket`, the platform owner's, as its administrator.
- **`sync`** (`backend/hub/sync.rs`) keeps the hub told how each DSP is. Each minute works out what
  each DSP that has had Games on would say, its name, code, station, whether Games is on and the
  members who have opened the hub and still may, and sends it where that differs from what the hub
  last took, or was taken a day ago. So a message lost, or a hub that was down, needs nothing
  else. While a DSP is disabled, or its Games are off, nobody may open it, and it names whoever of
  them is still one of its people. A ticket for someone the hub hasn't been told of tells it
  first. It is also told every DSP's short code, which nobody can claim there.
- **The Home widget** `games.today` shows the member's day in each of the hub's daily games and
  their DSP's place, from `GET /api/dsp/games/today`: the server asks the hub, and keeps its
  answer, or its not answering, a minute for each member. It isn't offered without a hub.

What a page waits for, the hub has two seconds to answer. A call that keeps failing is logged as
`games_hub_failed` every ten minutes at most, with the call, the DSP's ID and the status, and
never with what was said. In the platform's database, `games_hub_dsps` keeps what the hub last
took of each DSP, a deleted one's until the hub is told it is gone, `games_hub_members` whoever
opened the hub from each, and `games_hub_codes` the short codes it took.

In fixture mode the hub is never called: the server answers for it, with a made-up day.
