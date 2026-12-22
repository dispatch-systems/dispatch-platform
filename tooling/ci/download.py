"""Downloads a pinned file, for the scripts that keep a tool of their own and check it."""
from __future__ import annotations

import http.client
import urllib.error
import urllib.request


def fetch(url: str, limit: int, tries: int = 3) -> bytes:
    """What `url` holds, up to one byte past `limit`, so its caller can refuse anything longer. A
    gateway's failure (502, 504) or a connection that drops, partway through the file included, is
    tried again, `tries` times in all; any other answer is final."""
    try:
        with urllib.request.urlopen(url, timeout=60) as response:
            data = response.read(limit + 1)
            # A read of at most so many bytes ends quietly where the connection did.
            length = int(response.headers.get("Content-Length", 0))
            if len(data) < min(length, limit + 1):
                raise http.client.IncompleteRead(data, length - len(data))
            return data
    except urllib.error.HTTPError as error:
        error.close()
        if error.code not in (502, 504) or tries == 1:
            raise
    except (OSError, http.client.HTTPException):
        if tries == 1:
            raise
    return fetch(url, limit, tries - 1)
