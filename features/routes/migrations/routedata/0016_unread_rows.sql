-- Before the upkeep deletes the rows of the packages taken off a route, which nothing reads any
-- more (`maintenance::trim_step`): those of a day the release before 14 saved after it, once rolled
-- back to, are counted, as 14 counted the days it found. Deleting them here would outlast a start.
UPDATE driver_days SET removed = (
    SELECT count(*) FROM tasks t
    WHERE t.publication_id = driver_days.publication_id
      AND t.itinerary_id = driver_days.itinerary_id AND t.active = 0
) WHERE removed IS NULL;
-- Nothing reads the addresses the days shared either, nor lets go of the old ones any more.
DELETE FROM addresses;
