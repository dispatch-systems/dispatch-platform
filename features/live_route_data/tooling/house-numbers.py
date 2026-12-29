# /// script
# requires-python = ">=3.11"
# dependencies = ["duckdb==2.0.1", "pmtiles==3.8.2"]
# ///
"""Build zoom-16 number tiles and zoom-15 lookup tiles offline. See the feature README."""

import argparse
import shutil
import gzip
import hashlib
import json
import re
from pathlib import Path
from urllib.request import urlopen

import duckdb
from pmtiles.tile import Compression, TileType, zxy_to_tileid
from pmtiles.writer import Writer

import addresses

US = [(-125, 24, -66, 50), (-180, 51, -129, 72), (172, 51, 180, 54),
      (-161, 18, -154, 23), (-68, 17, -64, 19), (144, 13, 146, 21),
      (-171, -15, -168, -10)]


def read_json(url):
    with urlopen(url, timeout=60) as response:
        return json.load(response)


def sources(release, theme, bounds):
    base = f"https://stac.overturemaps.org/{release}/{theme}/collection.json"
    catalog = read_json(base)
    items = [link["href"] for link in catalog["links"] if link["rel"] == "item"]
    # The first box covers the whole collection. Check each selected file against its item.
    for url, box in zip(items, catalog["extent"]["spatial"]["bbox"][1:], strict=True):
        l, b, r, t = box
        if any(r >= x and l <= X and t >= y and b <= Y for x, y, X, Y in bounds):
            item = read_json(url)
            file = item["assets"]["aws"]["href"]
            if item["bbox"] != box or not file.startswith(
                f"https://overturemaps-us-west-2.s3.us-west-2.amazonaws.com/release/{release}/"
            ):
                raise ValueError(f"Unexpected Overture catalog item {url}")
            yield file


def stage(db, release, theme, bounds, work):
    # Read each remote file once, keeping only the columns needed for matching. Sorted
    # row groups let DuckDB skip almost all of each file on each regional join.
    kind = theme.split("/")[1]
    area = " OR ".join(
        f"(bbox.xmax >= {x} AND bbox.xmin <= {X} AND bbox.ymax >= {y} AND bbox.ymin <= {Y})"
        for x, y, X, Y in bounds
    )
    if kind == "address":
        # Catalog boxes use lower precision than the coordinates. Assign the
        # point to the same region its tile will be written from.
        cell = "region(ST_X(geometry), ST_Y(geometry))"
        fields = addresses.OVERTURE
        where = "country IN ('US','PR','VI','GU','MP','AS')"
    else:
        cell = "region(bbox.xmin, bbox.ymin)"
        fields = "id, geometry"
        # Drop footprints spanning two work regions so a conflicting number on the other
        # side of the boundary cannot accidentally be missed.
        where = "region(bbox.xmin, bbox.ymin) = region(bbox.xmax, bbox.ymax)"
    files = []
    for url in sources(release, theme, bounds):
        path = work / (("point-" if kind == "address" else "") + Path(url).name)
        files.append(str(path))
        if path.exists():
            continue
        print("Reading", kind, path.name, flush=True)
        db.read_parquet(url).create_view("source", replace=True)
        tmp = path.with_suffix(".partial")
        db.execute(f"""
            COPY (SELECT {fields}, {cell} AS cell
                  FROM source WHERE ({area}) AND {where} ORDER BY cell)
            TO ? (FORMAT PARQUET, COMPRESSION ZSTD, ROW_GROUP_SIZE 16384)
        """, [str(tmp)])
        tmp.replace(path)
    # Empty clips have no GeoParquet metadata. If one is first, DuckDB
    # otherwise assigns BLOB to the entire collection's geometry column.
    files = [f for f in files if db.sql("SELECT count(*) FROM read_parquet(?)", params=[f]).fetchall()[0][0]]
    if not files:
        raise ValueError(f"No {kind} data in this area")
    db.read_parquet(files).create_view("overture" if kind == "address" else kind)


# Match by containment only. Reject points in overlapping footprints, multiple street
# addresses in one building, and conflicting records for the same point. Put the label
# inside even a concave building. Keep every street and address field except the number out of public tiles.
TILES = """
    WITH hits AS (
        SELECT a.cell, b.id, a.number, a.street, b.geometry,
               count(DISTINCT b.id) OVER (PARTITION BY a.cell, a.geometry) AS buildings
        FROM (SELECT * FROM address WHERE cell BETWEEN $lo AND $hi) a
        -- A fully contained footprint can only match points in its own cell.
        -- Keep the join spatial even when a batch holds multiple regions.
        JOIN (SELECT * FROM building WHERE cell BETWEEN $lo AND $hi
                AND region(ST_XMin(geometry), ST_YMin(geometry)) = cell
                AND region(ST_XMax(geometry), ST_YMax(geometry)) = cell) b
          ON ST_Contains(b.geometry, a.geometry)
    ), labels AS (
        SELECT cell, first(number) AS number, ST_PointOnSurface(first(geometry)) AS point
        FROM hits GROUP BY cell, id
        HAVING max(buildings) = 1 AND count(DISTINCT (number, street)) = 1
           AND bool_and(coalesce(regexp_full_match(number, '[0-9][0-9A-Za-z /-]{0,11}'), false))
    ), pixels AS (
        SELECT cell, number, tile_x(ST_X(point)) AS x, tile_y(ST_Y(point)) AS y
        FROM labels
    ), features AS (
        SELECT cell, floor(x)::INTEGER AS tx, floor(y)::INTEGER AS ty,
               ST_Point(round((x - floor(x)) * 4096), round((y - floor(y)) * 4096)) AS geom,
               number
        FROM pixels
    )
    SELECT cell, tx, ty, count(*),
           ST_AsMVT({'geometry': geom, 'housenumber': number}, 'housenumber'
                    ORDER BY number, ST_X(geom), ST_Y(geom))
    FROM features GROUP BY cell, tx, ty ORDER BY cell, tx, ty
"""


def batches(db):
    # Limit both scans by row count. Dense regions keep their original one-at-a-time
    # budget. Include buildings in intervening regions in the cost of a range scan.
    sizes = db.execute("""
        SELECT cell, sum(n), bool_or(points) FROM (
            SELECT cell, count(*) AS n, true AS points FROM address GROUP BY cell
            UNION ALL
            SELECT cell, count(*) AS n, false AS points FROM building GROUP BY cell
        ) GROUP BY cell ORDER BY cell
    """).fetchall()
    batch, rows = [], 0
    for cell, count, points in sizes:
        if batch and (len(batch) >= 64 or rows + count > 100_000):
            yield batch
            batch, rows = [], 0
        if points:
            batch.append(cell)
        if batch:
            rows += count
    if batch:
        yield batch


def region_tiles(db, cells):
    # Both queries return the same region order as separate builds. Keep the
    # original address-before-number order within each region for the archive.
    by_cell = {cell: [] for cell in cells}
    bounds = {"lo": cells[0], "hi": cells[-1]}
    for z, query in ((15, addresses.DETAILS), (16, TILES)):
        scale = 1 << (z - 9)
        result = db.execute(query, bounds)
        while rows := result.fetchmany(1024):
            for cell, x, y, count, tile in rows:
                if cell not in by_cell or x // scale * 512 + y // scale != cell:
                    raise ValueError("Tile outside its region")
                by_cell[cell].append((z, zxy_to_tileid(z, x, y), count, gzip.compress(tile, 6, mtime=0)))
    return by_cell.values()


def build(db, output, release):
    groups = list(batches(db))
    regions = sum(map(len, groups))
    if not regions:
        raise ValueError("No US addresses in this area")
    path = output / "numbers.partial"
    total = details = done = 0
    with path.open("wb") as file:
        writer = Writer(file)
        for cells in groups:
            for rows in region_tiles(db, cells):
                for z, key, count, tile in rows:
                    writer.write_tile(key, tile)
                    if z == 15:
                        details += count
                    else:
                        total += count
                done += 1
                if done % 100 == 0:
                    print(f"{done}/{regions} regions, {total:,} labels", flush=True)
        if not total:
            raise ValueError("No unambiguous matches")
        writer.finalize(
            {"tile_type": TileType.MVT, "tile_compression": Compression.GZIP},
            {"name": f"US house numbers from Overture {release}",
             "attribution": "© OpenStreetMap contributors, Overture Maps Foundation, GeoNames",
             "license": "https://opendatacommons.org/licenses/odbl/1-0/",
             "vector_layers": [
                 {"id": "housenumber", "minzoom": 16, "maxzoom": 16, "fields": {"housenumber": "String"}},
                 {"id": "address", "minzoom": 15, "maxzoom": 15, "fields": {
                     "number": "String", "street": "String", "city": "String", "state": "String",
                     "zip": "String", "local": "Boolean"}},
             ]},
        )
    with path.open("rb") as file:
        version = hashlib.file_digest(file, "sha256").hexdigest()[:16]
    archive = path.with_name(f"{version}.pmtiles")
    path.replace(archive)
    print(f"{total:,} labels, {details:,} points, {writer.addressed_tiles:,} tiles, {archive.stat().st_size:,} bytes")
    print(archive)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--geonames", type=Path, help="Local GeoNames US.zip")
    parser.add_argument("--supplement", type=Path, action="append", default=[],
                        help="Public address point CSV (repeatable)")
    parser.add_argument("--release", default="2026-12-16.0")
    parser.add_argument("--bbox", nargs=4, type=float, metavar=("WEST", "SOUTH", "EAST", "NORTH"))
    args = parser.parse_args()
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}\.\d+", args.release):
        parser.error("Expected an Overture release like 2026-12-16.0")
    bounds = [args.bbox] if args.bbox else US
    if not all(-180 <= x < X <= 180 and -85 <= y < Y <= 85 for x, y, X, Y in bounds):
        parser.error("Invalid geographic bounds")
    scope = hashlib.sha256(json.dumps(bounds).encode()).hexdigest()[:16]
    work = args.output / f"inputs-{args.release}-{scope}"
    work.mkdir(parents=True, exist_ok=True)
    gazetteer = args.geonames or work / "US.zip"
    if not args.geonames and not gazetteer.exists():
        tmp = gazetteer.with_suffix(".partial")
        with urlopen("https://download.geonames.org/export/zip/US.zip", timeout=120) as res:
            with tmp.open("wb") as file:
                shutil.copyfileobj(res, file)
        tmp.replace(gazetteer)
    with duckdb.connect(config={"threads": 4, "memory_limit": "4GB"}) as db:
        db.execute("INSTALL spatial; LOAD spatial; INSTALL httpfs; LOAD httpfs")
        db.execute("SET http_timeout = 120; SET preserve_insertion_order = false")
        db.execute("SET temp_directory = ?", [str(work / "spill")])
        db.execute("""
            CREATE MACRO tile_x(lon) AS ((180.0 + lon) / 360.0 * 65536);
            CREATE MACRO tile_y(lat) AS ((1 - asinh(tan(radians(lat))) / pi()) * 32768);
            CREATE MACRO region(lon, lat) AS
                (floor(tile_x(lon) / 128)::INTEGER * 512 + floor(tile_y(lat) / 128)::INTEGER);
        """)
        for theme in ("addresses/address", "buildings/building"):
            stage(db, args.release, theme, bounds, work)
        addresses.prepare(db, gazetteer, args.supplement, bounds)
        build(db, args.output, args.release)


if __name__ == "__main__":
    main()
