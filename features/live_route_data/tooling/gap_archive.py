"""Offline PMTiles update for sparse zoom-16 additions to a public address archive."""

import gzip
import hashlib
import json
import shutil
from pathlib import Path
from tempfile import NamedTemporaryFile, TemporaryFile

from pmtiles.reader import MmapSource, Reader
from pmtiles.tile import (
    Compression,
    Entry,
    TileType,
    deserialize_directory,
    serialize_directory,
    serialize_header,
    tileid_to_zxy,
)


def update(base, output, changes):
    # Keep the source immutable. Read one directory at a time, preserving
    # unaffected payloads (including every protected zoom-15 tile) byte for byte.
    output.mkdir(parents=True, exist_ok=True)
    with (
        base.open("rb") as src,
        TemporaryFile(dir=output) as extra,
        TemporaryFile(dir=output) as leaves,
    ):
        data = MmapSource(src)
        reader = Reader(data)
        h = reader.header()
        if (
            h["tile_type"] != TileType.MVT
            or h["tile_compression"] != Compression.GZIP
            or h["internal_compression"] != Compression.GZIP
            or h["max_zoom"] != 16
            or h["min_zoom"] != 15
        ):
            raise ValueError("Expected a zoom 15/16 house number archive")
        metadata = reader.metadata()
        if any(layer["id"] == "footprint" for layer in metadata["vector_layers"]):
            raise ValueError("Start with the original archive for each edition")
        metadata["vector_layers"].append(
            {"id": "footprint", "minzoom": 16, "maxzoom": 16, "fields": {}}
        )
        # Track only patched parents. Bound metadata on very large builds,
        # where the survey can still compare the actual tile contents.
        changed = set()
        roots = deserialize_directory(data(h["root_offset"], h["root_length"]))
        if all(not e.run_length for e in roots):
            groups = roots
        elif all(e.run_length for e in roots):
            groups = [None]
        else:
            raise ValueError("Mixed directory levels")
        patches = iter(changes.execute("SELECT id, tile FROM changes ORDER BY id"))
        patch = next(patches, None)
        new_root = []
        for i, group in enumerate(groups):
            last = groups[i + 1].tile_id if i + 1 < len(groups) else 1 << 63
            raw = data(h["leaf_directory_offset"] + group.offset, group.length) if group else None
            if group and (not patch or patch[0] >= last):
                first = group.tile_id
            else:
                entries = deserialize_directory(raw) if raw else roots
                if any(e.run_length != 1 for e in entries):
                    raise ValueError("Expected individual address tile entries")
                rows = {e.tile_id: e for e in entries}
                while patch and patch[0] < last:
                    ident, layer = patch
                    z, x, y = tileid_to_zxy(ident)
                    if z != 16:
                        raise ValueError("Invalid footprint zoom")
                    if changed is not None:
                        changed.add((x // 4) * 16384 + y // 4)
                        if len(changed) > 65536:
                            changed = None
                    old = rows.get(ident)
                    if old:
                        labels = gzip.decompress(
                            data(h["tile_data_offset"] + old.offset, old.length)
                        )
                    else:
                        labels = b""
                        h["addressed_tiles_count"] += 1
                        h["tile_entries_count"] += 1
                    # A vector tile is a sequence of protobuf layer fields.
                    payload = gzip.compress(labels + layer, compresslevel=6, mtime=0)
                    rows[ident] = Entry(
                        ident, h["tile_data_length"] + extra.tell(), len(payload), 1
                    )
                    extra.write(payload)
                    patch = next(patches, None)
                first = min(rows)
                raw = serialize_directory(sorted(rows.values(), key=lambda e: e.tile_id))
            new_root.append(Entry(first, leaves.tell(), len(raw), 0))
            leaves.write(raw)
        if patch is not None:
            raise ValueError("Unapplied footprint tiles")
        metadata.pop("dispatch_patch", None)
        if changed:
            src.seek(0)
            parent = hashlib.file_digest(src, "sha256").hexdigest()[:16]
            metadata["dispatch_patch"] = {"base": parent, "cells": sorted(changed)}
        meta = gzip.compress(json.dumps(metadata).encode(), mtime=0)
        root = serialize_directory(new_root)
        if len(root) > 16384 - 127:
            raise ValueError("Root directory exceeds the PMTiles header budget")
        # Old tile bytes can be shared. The distinct count is unknown after replacement.
        h.update(
            clustered=False,
            tile_contents_count=0,
            root_offset=127,
            root_length=len(root),
            metadata_offset=127 + len(root),
            metadata_length=len(meta),
            leaf_directory_offset=127 + len(root) + len(meta),
            leaf_directory_length=leaves.tell(),
        )
        src.seek(h["tile_data_offset"])
        if base.stat().st_size != h["tile_data_offset"] + h["tile_data_length"]:
            raise ValueError("Unexpected source archive layout")
        h.update(
            tile_data_offset=h["leaf_directory_offset"] + leaves.tell(),
            tile_data_length=h["tile_data_length"] + extra.tell(),
        )
        with NamedTemporaryFile(dir=output, delete=False) as tmp:
            path = Path(tmp.name)
            tmp.write(serialize_header(h) + root + meta)
            leaves.seek(0)
            extra.seek(0)
            for stream in (leaves, src, extra):
                shutil.copyfileobj(stream, tmp, 1024 * 1024)
    with path.open("rb") as file:
        version = hashlib.file_digest(file, "sha256").hexdigest()[:16]
    return path.replace(output / (version + ".pmtiles"))
