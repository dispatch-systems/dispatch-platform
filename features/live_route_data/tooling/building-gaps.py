# /// script
# requires-python = ">=3.11"
# dependencies = ["pmtiles==3.8.2", "mapbox-vector-tile==2.3.0", "shapely==2.2.0", "numpy>=2.2,<3"]
# ///
"""Fill clear gaps in public street tiles from the matching public Overture buildings."""

import argparse
import gzip
import math
import re
import sqlite3
from collections import defaultdict
from functools import lru_cache
from pathlib import Path
from urllib.request import Request, urlopen

import mapbox_vector_tile as mvt
import numpy as np
import shapely as geo
from gap_archive import update
from mapbox_vector_tile.Mapbox import vector_tile_pb2
from pmtiles.tile import (
    deserialize_directory,
    deserialize_header,
    find_tile,
    zxy_to_tileid,
)
from shapely.affinity import affine_transform
from shapely.geometry import shape

OPTIONS = {"y_coord_down": True}


def remote(release):
    if not re.fullmatch(r"\d{4}-\d{2}-\d{2}\.\d+", release):
        raise ValueError("Expected a dated Overture release")
    url = (
        "https://overturemaps-extras-us-west-2.s3.us-west-2.amazonaws.com/"
        f"tiles/{release}/buildings.pmtiles"
    )

    def read(offset, length):
        if not 0 < length <= 20_000_000:
            raise ValueError("Unexpected tile or directory length")
        req = Request(url, headers={"Range": f"bytes={offset}-{offset + length - 1}"})
        with urlopen(req, timeout=35) as res:
            raw = res.read(length + 1)
            if res.status != 206 or len(raw) != length:
                raise ValueError("Incomplete Overture range")
            return raw

    header = deserialize_header(read(0, 127))

    @lru_cache(maxsize=16)
    def entries(offset, length):
        return deserialize_directory(read(offset, length))

    def fetch(x, y):
        key = zxy_to_tileid(14, x, y)
        offset, length = header["root_offset"], header["root_length"]
        for _ in range(4):
            row = find_tile(entries(offset, length), key)
            if not row:
                return b""
            if row.run_length:
                return read(header["tile_data_offset"] + row.offset, row.length)
            offset, length = header["leaf_directory_offset"] + row.offset, row.length
        raise ValueError("Bad building directory")

    return fetch


def polygons(raw):
    if raw.startswith(b"\x1f\x8b"):
        raw = gzip.decompress(raw)
    tile = vector_tile_pb2.tile.FromString(raw)
    for i in reversed(range(len(tile.layers))):
        if tile.layers[i].name != "building":
            del tile.layers[i]
    for layer in mvt.decode(tile.SerializeToString(), default_options=OPTIONS).values():
        if layer["extent"] != 4096:
            raise ValueError("Unexpected building grid")
        for feature in layer["features"]:
            for part in geo.get_parts(shape(feature["geometry"])):
                if part.geom_type == "Polygon":
                    yield part


def gaps(y, street, buildings):
    # A complete outline must fit in a single number tile, with clearance on
    # every side. This also excludes clipped fragments at the parent tile edge.
    metre = 4096 * 16384 * math.cosh(math.pi * (1 - (y + 0.5) / 8192)) / 40075016.68558
    shapes = np.array(list(polygons(buildings)))
    if not len(shapes):
        return
    bounds = geo.bounds(shapes)
    cell = np.floor(bounds[:, :2] / 1024)
    keep = geo.is_valid(shapes) & (geo.area(shapes) >= 32 * metre**2)
    keep &= (
        (cell >= 0)
        & (cell < 4)
        & (bounds[:, :2] > cell * 1024 + 3 * metre)
        & (bounds[:, 2:] < (cell + 1) * 1024 - 3 * metre)
    ).all(axis=1)
    originals = list(polygons(street))
    if originals:
        hits = geo.STRtree(originals).query(shapes, predicate="dwithin", distance=3 * metre)
        keep[hits[0]] = False
    a, b = geo.STRtree(shapes).query(shapes, predicate="intersects")
    keep[a[a != b]] = False
    groups = defaultdict(list)
    for polygon, (dx, dy) in zip(shapes[keep], cell[keep].astype(int)):
        geom = affine_transform(polygon, [4, 0, 0, 4, -4096 * dx, -4096 * dy])
        groups[int(dx), int(dy)].append({"geometry": geom, "properties": {}})
    for (dx, dy), features in groups.items():
        layer = mvt.encode({"name": "footprint", "features": features}, default_options=OPTIONS)
        yield dx, dy, len(features), layer


def main():
    args = argparse.ArgumentParser(description=__doc__)
    args.add_argument("--archive", type=Path, required=True)
    args.add_argument("--streets", type=Path, required=True, help="Public z14 x-y.pbf directory")
    source = args.add_mutually_exclusive_group(required=True)
    source.add_argument(
        "--buildings", type=Path, help="Local public Overture z14 x-y.pbf directory"
    )
    source.add_argument("--release", help="Fetch only corresponding Overture tile ranges")
    args.add_argument("--output", type=Path, required=True)
    opts = args.parse_args()
    fetch = remote(opts.release) if opts.release else None
    tiles = roofs = 0
    with sqlite3.connect("") as db:
        db.execute("CREATE TABLE changes(id INTEGER PRIMARY KEY, tile BLOB)")
        for path in sorted(opts.streets.glob("*.pbf")):
            x, y = map(int, path.stem.split("-"))
            other = fetch(x, y) if fetch else (opts.buildings / path.name).read_bytes()
            if not other:
                continue
            for dx, dy, count, payload in gaps(y, path.read_bytes(), other):
                key = zxy_to_tileid(16, x * 4 + dx, y * 4 + dy)
                db.execute("INSERT INTO changes VALUES (?,?)", (key, payload))
                tiles += 1
                roofs += count
        if not tiles:
            raise ValueError("No unambiguous gaps found")
        print(f"{roofs:,} supplemental buildings in {tiles:,} tiles", flush=True)
        print(update(opts.archive, opts.output, db))


if __name__ == "__main__":
    main()
