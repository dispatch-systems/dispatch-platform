-- The games each member has been shown how to play: a game says so by itself once, the first
-- time they open it.
CREATE TABLE IF NOT EXISTS games_introduced (
    user_id TEXT NOT NULL,
    game TEXT NOT NULL,
    PRIMARY KEY (user_id, game)
);
