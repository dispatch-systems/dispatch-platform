-- How many packages were taken off each route, which `add_removed` adds a column for beside this:
-- until now their rows were counted on every read.
UPDATE driver_days SET removed = (
    SELECT count(*) FROM tasks t
    WHERE t.publication_id = driver_days.publication_id
      AND t.itinerary_id = driver_days.itinerary_id AND t.active = 0
);
