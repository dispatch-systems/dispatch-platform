-- How to reach each employee, as their own record in Paycom last said. Beside the publications,
-- which an older release writes by position, so it can be rolled back to.
CREATE TABLE IF NOT EXISTS paycom_contacts (
    code TEXT PRIMARY KEY,
    phone TEXT NOT NULL,
    email TEXT NOT NULL,
    collected_at TEXT NOT NULL
);
