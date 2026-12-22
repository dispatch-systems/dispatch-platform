"""Downloads a pinned file, for the scripts that keep a tool of their own and check it."""
from __future__ import annotations

import http.client
import urllib.error
import urllib.request


def fetch(url: str, limit: int, tries: int = 3) -> bytes:
    """What `url` holds, up to one byte past `limit`, so its caller can refuse anything longer. A
    gateway's failure (502, 504) or a connection that drops is tried again, `tries` times in all;
    any other answer is final."""
    try:
        with urllib.request.urlopen(url, timeout=60) as response:
            return response.read(limit + 1)
    except urllib.error.HTTPError as error:
        error.close()
        if error.code not in (502, 504) or tries == 1:
            raise
    except (OSError, http.client.HTTPException):
        if tries == 1:
            raise
    return fetch(url, limit, tries - 1)
