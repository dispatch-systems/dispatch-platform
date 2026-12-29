# /// script
# requires-python = ">=3.11"
# dependencies = ["duckdb==2.0.1", "pmtiles==3.8.2", "mapbox-vector-tile==2.3.0"]
# ///
"""Repeatable public builder and history checks, with no external data sources."""

import gzip
import hashlib
import json
import os
import runpy
import sqlite3
import subprocess
import time
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace

import duckdb
import mapbox_vector_tile as mvt
from pmtiles.reader import MmapSource, Reader
from pmtiles.tile import zxy_to_tileid

import gap_archive
from survey_archive import Archive

HERE = Path(__file__).resolve().parent
builder = runpy.run_path(str(HERE / "house-numbers.py"))
publisher = runpy.run_path(str(HERE / "map-history.py"))


def timed(label, fn):
    start = time.perf_counter()
    result = fn()
    print(f"{label}: {time.perf_counter() - start:.3f}s")
    return result


def build(root):
    with duckdb.connect(config={"threads": 2}) as db:
        # Synthetic coordinates already in the zoom-16 plane. Repeat the same
        # number and street across regions. Only same-region repeats are vetoes.
        db.execute("""
            LOAD spatial;
            CREATE MACRO tile_x(x) AS x;
            CREATE MACRO tile_y(y) AS y;
            CREATE MACRO region(x,y) AS
                floor(x/128)::INTEGER * 512 + floor(y/128)::INTEGER;
            CREATE TABLE places(zip VARCHAR, city VARCHAR, state VARCHAR);
            CREATE TABLE address AS
                WITH coords AS (
                    SELECT i,j,8192 + 128*i + 4*j + 0.5 AS x, 24576.5 AS y
                    FROM range(70) a(i), range(8) b(j)
                )
                SELECT CASE WHEN j=7 THEN '106' ELSE (100+j)::VARCHAR END AS number,
                    'MAP RD' AS street,'EXAMPLE' AS postal_city, 'EXAMPLE' AS locality,
                    'OR' AS state,'97000' AS zip,j=5 AS has_unit,
                    ST_Point(x,y) AS geometry, region(x,y) AS cell, false AS local_record
                FROM coords;
            CREATE TABLE building AS
                SELECT row_number() OVER (PARTITION BY cell ORDER BY ST_X(geometry)) AS id,
                       ST_Envelope(ST_Buffer(geometry,0.1)) AS geometry, cell FROM address;
        """)
        groups = list(builder["batches"](db))

        def emit(batches):
            return [tile for batch in batches for group in builder["region_tiles"](db, batch)
                    for tile in group]

        singles = timed("Single regions", lambda: emit([[k] for group in groups for k in group]))
        together = timed("Batched regions", lambda: emit(groups))
        assert together == singles and len(singles) == 1120
        usable = 0
        for z, _, _, data in together:
            if z == 15:
                features = mvt.decode(gzip.decompress(data))["address"]["features"]
                usable += sum("number" in f["properties"] for f in features)
        assert usable == 350, "A unit, same-region duplicate or unrelated region changed eligibility"
        builder["build"](db, root, "synthetic")
    return next(root.glob("*.pmtiles"))


def patch(root, base):
    with sqlite3.connect(":memory:") as changes:
        changes.execute("CREATE TABLE changes(id INTEGER PRIMARY KEY, tile BLOB)")
        ring = [[1800,1800],[1800,2300],[2300,2300],[2300,1800],[1800,1800]]
        layer = mvt.encode({"name": "footprint", "features": [
            {"geometry": {"type": "Polygon", "coordinates": [ring]}, "properties": {}}
        ]}, default_options={"y_coord_down": True})
        changes.execute("INSERT INTO changes VALUES(?,?)", (zxy_to_tileid(16, 8192, 24576), layer))
        return gap_archive.update(base, root, changes)


def publish(root, base, patched):
    streets = root / "20261201_000000_pt"
    streets.mkdir()
    areas = root / "areas.csv"
    cells = [(2048 + 32*i, 6144) for i in range(70)]
    areas.write_text("x,y,state,name\n" + "".join(f"{x},{y},OR,Example\n" for x, y in cells))
    for x, y in cells:
        (streets / f"{x}-{y}.pbf").write_bytes(b"")
    db = sqlite3.connect(":memory:")
    with subprocess.Popen(["node", HERE / "survey.ts"], stdin=subprocess.PIPE,
                          stdout=subprocess.PIPE, text=True, encoding="utf-8") as worker:
        try:
            def run(day, archive):
                args = SimpleNamespace(day=f"2026-12-{day:02d}", archive=archive, areas=areas,
                                       streets=streets, edition=streets.name, shared=None)
                db.execute("DROP TABLE IF EXISTS temp.included")
                with archive.open("rb") as f, db:
                    publisher["publish"](args, db, f, worker)
                return json.loads(db.execute("SELECT report FROM days WHERE day=?", (args.day,)).fetchone()[0])

            first = timed("Baseline", lambda: run(1, base))
            change = timed("Patch", lambda: run(2, patched))
            repeat = timed("Repeat", lambda: run(3, patched))
            rollback = run(4, base)
            assert [d["updated"] for d in (first, change, repeat, rollback)] == [70, 1, 0, 1]
            assert change["states"]["OR"][:3] == [1, 1, 1]
            assert repeat["written"] == 0 and rollback["states"]["OR"][10] == 1
            record = db.execute("SELECT data FROM details WHERE id=?", (2048*16384+6144,)).fetchone()
            history = json.loads(gzip.decompress(record[0]))["roofs"][0][3]
            assert history[0][1][2] == "100 MAP RD, EXAMPLE, OR 97000"
            assert history[1] == ["2026-12-04", None]
            # An incomplete inventory must roll back even after a changed first cell.
            areas.write_text("x,y,state,name\n2048,6144,OR,Example\n")
            try:
                run(5, patched)
            except ValueError as error:
                assert "Incomplete area inventory" in str(error)
            else:
                raise AssertionError("Published a partial survey")
            assert db.execute("SELECT count(*) FROM days").fetchone()[0] == 4
            assert db.execute("SELECT data FROM details WHERE id=?", (2048*16384+6144,)).fetchone() == record
        finally:
            worker.stdin.close()
            db.close()


def reuse(root, archive):
    street = root / "street.pbf"
    street.write_bytes(b"one")
    original = street.stat()

    def check(prior, extras=None):
        return publisher["inputs"](archive, "abc", hashlib.sha256(), "Example", street,
                                   "edition", 2048, 6144, extras or {}, prior)

    # Legacy signatures had no content half. Remeasure once, then skip reads.
    first, scan = check(bytes(32))
    assert scan is not None and check(first) == (first, None)
    street.write_bytes(b"two")
    os.utime(street, ns=(original.st_atime_ns, original.st_mtime_ns))
    changed, scan = check(first)
    assert scan and scan[0] == b"two"
    shared, scan = check(changed, {"labels": b"added"})
    assert scan and scan[1]["labels"] == b"added"
    assert check(shared)[1] is not None
    street.write_bytes(b"two")
    assert check(changed)[1] is None


def run():
    with TemporaryDirectory() as directory:
        root = Path(directory)
        base = build(root)
        patched = patch(root, base)
        with patched.open("rb") as file:
            regular = Reader(MmapSource(file))
            cached = Archive(file)
            coords = [(16, 8192 + i, 24576) for i in range(128)]
            before = timed("PMTiles reader", lambda: [regular.get(*p) for p in coords])
            after = timed("Cached directories", lambda: [cached.get(*p) for p in coords])
            assert before == after and sum(bool(tile) for tile in after) == 8
            reuse(root, cached)
        partial = root / "truncated.pmtiles"
        partial.write_bytes(patched.read_bytes()[:-1])
        with partial.open("rb") as file:
            try:
                Archive(file)
            except ValueError as error:
                assert "Truncated" in str(error)
            else:
                raise AssertionError("Accepted an incomplete map archive")
        publish(root, base, patched)


if __name__ == "__main__":
    run()
