-- One flag per played round. The name and target live on the saved palette.
CREATE TABLE IF NOT EXISTS games_huey_reports (
    dsp_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    day TEXT NOT NULL,
    turn INTEGER NOT NULL,
    PRIMARY KEY (dsp_id, user_id, day, turn),
    FOREIGN KEY (dsp_id, user_id, day) REFERENCES games_huey_plays ON DELETE CASCADE,
    FOREIGN KEY (day, turn) REFERENCES games_huey_days ON DELETE CASCADE
) WITHOUT ROWID;
