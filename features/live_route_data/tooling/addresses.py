"""Build the on-demand address layer. Only public data belongs in this offline job."""

import csv
from io import TextIOWrapper
from zipfile import ZipFile

# Incomplete points still suppress copying. Dropping them would make a shared roof
# look like a single home. Unit identifiers never enter the archive.
OVERTURE = """
    trim(number) AS number, trim(street) AS street, trim(postal_city) AS postal_city,
    address_levels[2].value AS locality, upper(address_levels[1].value) AS state,
    trim(postcode) AS zip, coalesce(trim(unit), '') != '' AS has_unit, geometry
"""


def prepare(db, gazetteer, supplements, bounds):
    # GeoNames assigns place names, which need not be mailing names. Require the
    # source's locality and state to agree. Never infer a ZIP from a point.
    with ZipFile(gazetteer) as archive, archive.open("US.txt") as file:
        places = set()
        for row in csv.reader(TextIOWrapper(file, encoding="utf-8"), delimiter="\t"):
            if row[0] == "US" and row[1] and row[2] and row[4]:
                places.add((row[1], row[2].strip(), row[4]))
    if not places:
        raise ValueError("Empty US ZIP file")
    db.execute("""
        CREATE TEMP TABLE names AS
        SELECT unnest(?) AS zip, unnest(?) AS city, unnest(?) AS state
    """, list(zip(*sorted(places))))
    db.execute("""
        CREATE TEMP TABLE places AS
        SELECT zip, first(city) AS city, first(state) AS state
        FROM names GROUP BY zip HAVING count(*) = 1
    """)
    db.execute("CREATE TEMP TABLE local_points AS FROM overture LIMIT 0")
    for file in supplements:
        # One common format for municipal and county exports. Project away all
        # columns except those needed for a building match.
        db.read_csv(str(file), header=True, all_varchar=True).create_view("points", replace=True)
        area = " OR ".join(
            f"(x BETWEEN {w} AND {e} AND y BETWEEN {s} AND {n})" for w, s, e, n in bounds
        )
        db.execute(f"""
            INSERT INTO local_points BY NAME
            SELECT trim(number) AS number, trim(street) AS street, NULL AS postal_city,
                   trim(city) AS locality, upper(trim(state)) AS state, trim(zip) AS zip,
                   coalesce(has_unit::BOOLEAN, true) AS has_unit,
                   ST_Point(x, y) AS geometry, region(x,y) AS cell
            FROM (SELECT *, longitude::DOUBLE AS x, latitude::DOUBLE AS y FROM points)
            WHERE {area}
        """)
    db.execute("""
        CREATE TEMP VIEW address AS
        SELECT *, false AS local_record FROM overture
        UNION ALL SELECT *, true AS local_record FROM local_points
    """)


# Zoom 15 only. A separate request, never part of the public zoom-16 number layer.
DETAILS = """
    WITH candidates AS (
        SELECT a.*, coalesce(nullif(a.postal_city, ''), CASE
               WHEN upper(trim(a.locality)) = upper(p.city) THEN p.city END) AS city
        FROM (SELECT * FROM address WHERE cell BETWEEN $lo AND $hi) a
        LEFT JOIN places p ON p.zip = left(a.zip, 5) AND p.state = a.state
    ), checked AS (
        -- A provider can repeat the same address on different houses. Check
        -- across tile boundaries within the build region before tiling it.
        SELECT *, count(*) OVER (
            PARTITION BY cell, local_record, upper(number), upper(street), state, left(zip,5)
        ) AS copies FROM candidates
    ), pixels AS (
        SELECT cell, number, street, city, state, zip, local_record,
               copies = 1 AND NOT has_unit AND regexp_full_match(number, '[0-9][0-9A-Za-z /-]{0,11}')
               AND length(street) BETWEEN 1 AND 140 AND length(city) BETWEEN 1 AND 80
               AND regexp_full_match(state, '[A-Z]{2}')
               AND regexp_full_match(zip, '[0-9]{5}(-[0-9]{4})?') AS usable,
               tile_x(ST_X(geometry)) / 2 AS x, tile_y(ST_Y(geometry)) / 2 AS y
        FROM checked
    ), features AS (
        SELECT cell, floor(x)::INTEGER AS tx, floor(y)::INTEGER AS ty,
               ST_Point(round((x-floor(x))*4096), round((y-floor(y))*4096)) AS geom,
               CASE WHEN usable THEN number END AS number,
               CASE WHEN usable THEN street END AS street,
               CASE WHEN usable THEN city END AS city,
               CASE WHEN usable THEN state END AS state,
               CASE WHEN usable THEN zip END AS zip,
               local_record
        FROM pixels
    )
    SELECT cell, tx, ty, count(*),
           ST_AsMVT({'geometry': geom, 'number': number, 'street': street,
                     'city': city, 'state': state, 'zip': zip, 'local': local_record},
                    'address' ORDER BY ST_X(geom), ST_Y(geom), number, street, city, state, zip, local_record)
    FROM features GROUP BY cell, tx, ty ORDER BY cell, tx, ty
"""
