# /// script
# requires-python = ">=3.11"
# dependencies = ["pmtiles==3.8.2"]
# ///
"""Publish a daily Map Data measurement after installing a map edition."""

import argparse
import base64
import csv
import datetime
import gzip
import hashlib
import json
import os
import re
import sqlite3
import subprocess
import time
from collections import defaultdict
from pathlib import Path
from zoneinfo import ZoneInfo

from survey_archive import Archive, children, fingerprint


def encode(value):
    return json.dumps(value, separators=(",", ":"), allow_nan=False)


def packed(value):
    return gzip.compress(encode(value).encode(), compresslevel=4, mtime=0)


def history(previous, result, day):
    # Each outline occurs once per tile. Status and public label changes append
    # dated events. A tombstone lets a comparison still show a removed outline.
    old = {row[0]: row for row in previous}
    counts = [0] * 11
    roofs = []
    seen = set()
    for path, x, y, info in result["roofs"]:
        if path in seen:
            continue
        seen.add(path)
        before = old.pop(path, None)
        events = before[3] if before else []
        last = events[-1][1] if events else None
        if last != info:
            events.append([day, info])
            if not last:
                counts[9] += 1
            elif (info[0] == "direct") != (last[0] == "direct"):
                counts[6 if info[0] == "direct" else 7] += 1
            elif info[0] == "direct" and info[2] and last[2] and info[2] != last[2]:
                counts[8] += 1
        roofs.append([path, x, y, events])
        counts[0] += 1
        counts[1] += info[0] == "direct"
        counts[2] += bool(info[4])
        counts[3] += info[0] == "boundary"
        counts[4] += info[0] == "missing"
        counts[5] += info[0] == "conflict"
    for row in old.values():
        if row[3][-1][1] is not None:
            row[3].append([day, None])
            counts[10] += 1
        roofs.append(row)
    return counts, packed(dict(roads=result["roads"], names=result["names"], roofs=roofs)), roofs


def place_names(name, state):
    return {name.split("·")[0].strip() + ", " + state, *re.findall(r"\b[0-9]{5}\b", name)}


def index_places(db, key, name, state, rows):
    # One entry per public street in this tile, not one entry per address.
    # Search returns candidate cells. The selected date and exact number are
    # checked against the existing public history in the browser.
    places = {alias: (0, 0) for alias in place_names(name, state)}
    for _, _, _, events in rows:
        for _, info in events:
            if not info or not info[2]:
                continue
            match = re.match(r"([0-9]{1,9})(?:[-/][a-zA-Z0-9]+|[a-zA-Z])?\s+(.+)", info[2])
            if not match:
                continue
            number, street = int(match[1]), match[2]
            low, high = places.get(street, (number, number))
            places[street] = (min(low, number), max(high, number))
    db.executemany(
        "INSERT INTO places VALUES(?,?,?,?) ON CONFLICT(term,id) DO UPDATE SET "
        "low=min(low,excluded.low), high=max(high,excluded.high) "
        "WHERE low>excluded.low OR high<excluded.high",
        ((term, key, low, high) for term, (low, high) in places.items()),
    )


def descriptor(folder, base, edition):
    if not folder:
        return ""
    active = json.loads((folder / "current.json").read_bytes())
    if active["base"] != base or active["edition"] != edition:
        raise ValueError("Shared edition mismatch")
    version = active["version"]
    if not re.fullmatch("[0-9a-f]{32}", version) or not active["bounds"]:
        raise ValueError("Inactive shared edition. Rebuild a public-only index after withdrawal.")
    if not (folder / version).is_dir():
        raise ValueError("Missing shared tiles")
    return version


def shared_tiles(folder, x, y):
    if not folder:
        return {}
    result = {}
    for a, b in children(x, y, 15):
        file = folder / f"15-{a}-{b}.gz"
        if file.exists():
            result[f"shared-{a}-{b}"] = file.read_bytes()
    labels = folder / f"14-{x}-{y}.gz"
    if labels.exists():
        result["labels"] = labels.read_bytes()
    return result


def measure(worker, streets, x, y, tiles):
    def to_string(data):
        return base64.b64encode(data).decode()

    request = dict(x=x, y=y, streets=to_string(streets),
                   tiles={key: to_string(data) for key, data in tiles.items()})
    worker.stdin.write(encode(request) + "\n")
    worker.stdin.flush()
    return json.loads(worker.stdout.readline())


def inputs(archive, base, matcher, name, street, edition, x, y, extras, previous):
    # The first half of the signature handles repeat publications with no
    # public tile reads. The second survives a repack or an edition change.
    info = street.stat()
    stamp = matcher.copy()
    stamp.update(encode([archive.version(base, x * 16384 + y), edition, name,
                         info.st_size, info.st_mtime_ns, info.st_ctime_ns, info.st_ino, info.st_dev]).encode())
    for tile, data in sorted(extras.items()):
        stamp.update(tile.encode())
        stamp.update(hashlib.sha256(data).digest())
    fast = stamp.digest()
    if previous and len(previous) == 64 and previous[:32] == fast:
        return previous, None
    raw = street.read_bytes()
    tiles = archive.tiles(x, y) | extras
    content = fingerprint(matcher, name, raw, tiles)
    same = previous and previous[32:] == content
    return fast + content, None if same else (raw, tiles)


def publish(args, db, file, worker):
    start = time.monotonic()
    archive = Archive(file)
    db.executescript("""
        PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS days(day TEXT PRIMARY KEY, report TEXT NOT NULL);
        CREATE TABLE IF NOT EXISTS cells(
            id INTEGER PRIMARY KEY, state TEXT, name TEXT, signature BLOB, counts TEXT, series TEXT
        );
        CREATE INDEX IF NOT EXISTS by_state ON cells(state, name, id);
        CREATE TABLE IF NOT EXISTS details(id INTEGER PRIMARY KEY, data BLOB);
        CREATE TABLE IF NOT EXISTS places(
            term TEXT COLLATE NOCASE, id INTEGER, low INTEGER, high INTEGER,
            PRIMARY KEY(term,id)
        ) WITHOUT ROWID;
        CREATE TABLE IF NOT EXISTS clusters(day TEXT PRIMARY KEY, data BLOB);
        CREATE TEMP TABLE included(id INTEGER PRIMARY KEY);
        BEGIN IMMEDIATE;
    """)
    latest = db.execute("SELECT day,report FROM days ORDER BY day DESC LIMIT 1").fetchone()
    if latest and args.day <= latest[0]:
        if args.day == latest[0]:
            print("Already measured", args.day)
            return
        raise ValueError("Dates must advance")
    # The PMTiles file and each dated streets directory are immutable.
    stat = os.fstat(file.fileno())
    stamp = [stat.st_size, stat.st_mtime_ns, stat.st_ino, stat.st_ctime_ns, stat.st_dev]
    last = json.loads(latest[1]) if latest else {}
    if last.get("stamp") == stamp:
        base = last["base"]
    else:
        file.seek(0)
        base = hashlib.file_digest(file, "sha256").hexdigest()[:16]
    version = descriptor(args.shared, base, args.edition)
    if bool(version) != bool(last.get("shared")) and latest:
        raise ValueError("Use a separate index when changing the measurement scope")
    # Keep the national areas layer small even with a complete street extract.
    # Each point represents measured tiles in one state and one zoom-8 cell.
    clusters = {}
    totals = defaultdict(lambda: [0] * 11)
    updated = size = count = 0
    matcher = hashlib.sha256(Path(__file__).read_bytes())
    for source in ("survey.ts", "survey-index.ts", "survey_archive.py", "../api/address.ts"):
        matcher.update((Path(__file__).parent / source).read_bytes())
    states = set("AL AK AZ AR CA CO CT DE DC FL GA HI ID IL IN IA KS KY LA ME MD MA MI MN MS MO MT NE NV NH NJ NM NY NC ND OH OK OR PA RI SC SD TN TX UT VT VA WA WV WI WY".split())
    with args.areas.open(newline="", encoding="utf-8") as stream:
        for record in csv.DictReader(stream):
            x, y = int(record["x"]), int(record["y"])
            state, name = record["state"], record["name"].strip()
            if not (0 <= x < 16384 and 0 <= y < 16384 and state in states
                    and 0 < len(name) <= 80):
                raise ValueError("Invalid area")
            key = x * 16384 + y
            db.execute("INSERT INTO included VALUES(?)", (key,))
            stored = db.execute("SELECT state,signature,counts,series,name FROM cells WHERE id=?", (key,)).fetchone()
            if stored and stored[0] != state:
                raise ValueError("Changing a cell's state requires a new baseline")
            street = args.streets / f"{x}-{y}.pbf"
            if not street.exists():
                street = args.streets / f"{x}_{y}.pbf"
            extras = shared_tiles(args.shared / version if version else None, x, y)
            signature, scan = inputs(archive, base, matcher, name, street, args.edition, x, y,
                                     extras, stored[1] if stored else None)
            if scan is None:
                if signature != stored[1]:
                    db.execute("UPDATE cells SET signature=? WHERE id=?", (signature, key))
                counts = json.loads(stored[2]) + [0] * 5
            else:
                raw, tiles = scan
                result = measure(worker, raw, x, y, tiles)
                row = db.execute("SELECT data FROM details WHERE id=?", (key,)).fetchone()
                previous = json.loads(gzip.decompress(row[0]))["roofs"] if row else []
                counts, data, roofs = history(previous, result, args.day)
                # Public street history is append-only. Only a renamed area
                # can retire a search key. Avoid a second index over all streets.
                if stored and stored[4] != name:
                    db.executemany("DELETE FROM places WHERE term=? AND id=?",
                                   ((term, key) for term in place_names(stored[4], state)))
                index_places(db, key, name, state, roofs)
                if len(data) > 4_000_000 or len(gzip.decompress(data)) > 16_000_000:
                    raise ValueError("Measurement tile exceeds serving limit")
                if not row or row[0] != data:
                    size += len(data)
                    db.execute("REPLACE INTO details VALUES(?,?)", (key, data))
                series = json.loads(stored[3]) if stored else []
                if not series or series[-1][1:] != counts[:3]:
                    series.append([args.day, *counts[:3]])
                db.execute("REPLACE INTO cells VALUES(?,?,?,?,?,?)",
                           (key, state, name, signature, encode(counts[:6]), encode(series)))
                updated += 1
            for i, value in enumerate(counts):
                totals[state][i] += value
            if counts[0]:
                group = (state, x // 64, y // 64)
                bucket = clusters.setdefault(group, [state, key, 0, 0, 0])
                bucket[1] = min(key, bucket[1])
                for i in range(3):
                    bucket[i + 2] += counts[i]
            count += 1
    if not count or db.execute("SELECT id FROM cells EXCEPT SELECT id FROM included LIMIT 1").fetchone():
        raise ValueError("Incomplete area inventory")
    end = args.archive.stat()
    if (end.st_dev, end.st_ino, end.st_ctime_ns) != (stat.st_dev, stat.st_ino, stat.st_ctime_ns):
        raise ValueError("Map archive changed during publication")
    if descriptor(args.shared, base, args.edition) != version:
        raise ValueError("Shared generation changed")
    dots = packed([clusters[k] for k in sorted(clusters)])
    prior = db.execute("SELECT data FROM clusters ORDER BY day DESC LIMIT 1").fetchone()
    if not prior or prior[0] != dots:
        db.execute("INSERT INTO clusters VALUES(?,?)", (args.day, dots))
    report = dict(day=args.day, states=totals, base=base, edition=args.edition, shared=version,
                  stamp=stamp, archive=stat.st_size, cells=count, updated=updated, written=size, seconds=round(time.monotonic()-start, 2),
                  published=datetime.datetime.now(datetime.timezone.utc).isoformat())
    db.execute("INSERT INTO days VALUES(?,?)", (args.day, encode(report)))
    db.commit()
    print(args.day, base, count, "cells,", updated, "scanned,", size, "bytes written")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ("areas", "streets", "archive", "output", "shared"):
        parser.add_argument("--" + key, type=Path, required=key != "shared")
    parser.add_argument("--edition", required=True)
    parser.add_argument("--day", default=datetime.datetime.now(ZoneInfo("America/Los_Angeles")).date().isoformat())
    args = parser.parse_args()
    if not re.fullmatch(r"\d{8}_\d{6}_pt", args.edition) or datetime.date.fromisoformat(args.day).isoformat() != args.day:
        parser.error("Expected a street edition and ISO date")
    os.umask(0o077)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    db = sqlite3.connect(args.output)
    try:
        with args.archive.open("rb") as file, subprocess.Popen(
            ["node", Path(__file__).with_name("survey.ts")],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True, encoding="utf-8"
        ) as worker:
            try:
                publish(args, db, file, worker)
            finally:
                worker.stdin.close()
    finally:
        db.close()


if __name__ == "__main__":
    main()
