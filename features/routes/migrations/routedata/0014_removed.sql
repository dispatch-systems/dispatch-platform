-- How many packages were taken off each route, which `add_removed` adds a column for beside this:
-- until now their rows were counted on every read.
UPDATE driver_days SET removed = (
    SELECT count(*) FROM tasks t
    WHERE t.publication_id = driver_days.publication_id
      AND t.itinerary_id = driver_days.itinerary_id AND t.active = 0
);

-- No release read the two views, and they'd keep the tables they read from being dropped.
DROP VIEW IF EXISTS deliveries;
DROP VIEW IF EXISTS driver_stops;

-- Only the look-up of a package by its tracking ID, now gone, found tasks by it, and the index
-- slowed every write of one. The previous release's look-up reads the same without it, slower.
DROP INDEX IF EXISTS tasks_tracking;
