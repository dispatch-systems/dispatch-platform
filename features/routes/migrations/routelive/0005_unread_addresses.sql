-- Nothing reads the addresses of the live day's stops any more, which v0.0.74 kept. The other rows
-- it kept of the day go with their read; these name none.
DELETE FROM addresses;
