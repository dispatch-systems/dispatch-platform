-- Keep the six-column timecards table writable by earlier releases on rollback.
CREATE TABLE IF NOT EXISTS timecard_pay_rows (
    publication_id TEXT NOT NULL,
    employee_code TEXT NOT NULL,
    date TEXT NOT NULL,
    pay_rows TEXT NOT NULL,
    PRIMARY KEY (publication_id, employee_code, date),
    FOREIGN KEY (publication_id, employee_code, date)
        REFERENCES timecards(publication_id, employee_code, date) ON DELETE CASCADE
) WITHOUT ROWID;
