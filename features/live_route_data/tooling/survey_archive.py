"""Read one immutable survey input. Share only decoded directories between cells."""

import hashlib
import os
import re
from functools import lru_cache

from pmtiles.reader import Reader
from pmtiles.tile import Compression, TileType, deserialize_directory, find_tile, zxy_to_tileid


def children(x, y, z):
    scale = 1 << (z - 14)
    for a in range(x * scale, (x + 1) * scale):
        for b in range(y * scale, (y + 1) * scale):
            yield a, b


class Archive:
    def __init__(self, file):
        def read(offset, length):
            file.seek(offset)
            data = file.read(length)
            if len(data) != length:
                raise ValueError("Short archive read")
            return data

        reader = Reader(read)
        h = self.header = reader.header()
        if (h["tile_type"] != TileType.MVT or h["tile_compression"] != Compression.GZIP
                or h["internal_compression"] != Compression.GZIP
                or h["min_zoom"] != 15 or h["max_zoom"] != 16):
            raise ValueError("Expected an address and number archive")
        if h["tile_data_offset"] + h["tile_data_length"] > os.fstat(file.fileno()).st_size:
            raise ValueError("Truncated map archive")
        self.read = read
        self.directory = lru_cache(maxsize=16)(
            lambda offset, length: deserialize_directory(read(offset, length))
        )
        # A gap build embeds its changed cells in the versioned archive itself.
        # Other archives (including older gap builds) have no shortcut.
        self.parent = None
        patch = reader.metadata().get("dispatch_patch")
        if patch is not None:
            cells = patch["cells"]
            if (not isinstance(cells, list) or not 0 < len(cells) <= 65536
                    or any(type(k) is not int or not 0 <= k < 16384**2 for k in cells)
                    or not isinstance(patch["base"], str) or not re.fullmatch("[0-9a-f]{16}", patch["base"])):
                raise ValueError("Invalid archive change list")
            self.parent = patch["base"]
            self.changed = set(cells)

    def version(self, base, key):
        return self.parent if self.parent and key not in self.changed else base

    def get(self, z, x, y):
        tile = zxy_to_tileid(z, x, y)
        h = self.header
        offset, size = h["root_offset"], h["root_length"]
        for _ in range(4):
            entry = find_tile(self.directory(offset, size), tile)
            if not entry:
                return None
            if entry.run_length:
                return self.read(h["tile_data_offset"] + entry.offset, entry.length)
            offset, size = h["leaf_directory_offset"] + entry.offset, entry.length
        raise ValueError("Invalid PMTiles directory")

    def tiles(self, x, y):
        result = {}
        for z in (15, 16):
            for a, b in children(x, y, z):
                data = self.get(z, a, b)
                if data:
                    result[f"{z}-{a}-{b}"] = data
        return result


def fingerprint(matcher, name, streets, tiles):
    # A new national archive or street edition can still have identical inputs
    # here. Include the positions, omissions and shared tiles, not just the bytes.
    digest = matcher.copy()
    digest.update(name.encode() + b"\0")
    digest.update(hashlib.sha256(streets).digest())
    for key, data in sorted(tiles.items()):
        digest.update(key.encode() + b"\0")
        digest.update(hashlib.sha256(data).digest())
    return digest.digest()
