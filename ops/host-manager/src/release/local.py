"""Runs only inside the Dev sandbox. Keep backend/config output away from release logs."""
from contextlib import closing
import json
import os
from pathlib import Path
import resource
import shutil
import sqlite3
import subprocess
import sys
import time

resource.setrlimit(resource.RLIMIT_CORE, (0, 0))
resource.setrlimit(resource.RLIMIT_FSIZE, (8 * 1024 ** 3, 8 * 1024 ** 3))
resource.setrlimit(resource.RLIMIT_NOFILE, (256, 256))
resource.setrlimit(resource.RLIMIT_AS, (4 * 1024 ** 3, 4 * 1024 ** 3))
BACKEND = "services/rust/dispatch-backend"
# Starts the runtime `$1` on the upgraded copy under Production's own startup config.
START = r'''
set -eu
set -a
. /input/config/platform.env
set +a
test "${DISPATCH_ENVIRONMENT:-}" = production
test "${NODE_ENV:-production}" = production
test "${DISPATCH_PROVIDER_MODE-native}" = native
export DISPATCH_STATE_ROOT=/work/upgrade DISPATCH_ARTIFACT_ROOT="$1"
cd "$1"
exec "$1/services/rust/dispatch-backend" upgrade-check /work/upgrade
'''


def run(args, env=None):
    # Files live only on the bounded disposable mount, including on a nonzero exit.
    with open("/work/stdout", "w+b") as out, open("/work/stderr", "w+b") as err:
        result = subprocess.run(args, env=env, stdout=out, stderr=err, check=False)
        if result.returncode:
            raise ValueError("backend exit failure")
        if out.tell() > 1024 * 1024:
            raise ValueError("oversized backend report")
        out.seek(0)
        return json.load(out)


def restore(target):
    return run([f"/runtime/{BACKEND}", "restore", "/input", target], {"PATH": "/usr/bin:/bin"})


def start(runtime):
    """What `runtime` reports of starting on the upgraded copy, and the seconds it took."""
    began = time.monotonic()
    report = run(["/bin/bash", "--noprofile", "--norc", "-c", START, "start", runtime],
                 {"PATH": "/usr/bin:/bin"})
    seconds = round(time.monotonic() - began, 1)
    if (not isinstance(report["carryOverFailures"], list)
            or not isinstance(report["errors"], list)
            or not isinstance(report["migrations"], dict)
            or not all(type(value) is int and value >= 0 for value in report["migrations"].values())
            or type(report["databases"]) is not int or report["databases"] < 0
            or report["stopped"] is not None and not isinstance(report["stopped"], str)):
        raise ValueError("invalid startup report")
    # Never export arbitrary fields from private data or credentials.
    answer = {key: report[key] for key in ("databases", "migrations", "stopped")}
    answer["carryOverFailures"] = [True for _ in report["carryOverFailures"]]
    answer["errors"] = [True for _ in report["errors"]]
    answer["seconds"] = seconds
    return answer


def main():
    os.umask(0o077)
    restored = restore("/work/restore")
    databases = sorted(Path("/work/restore").rglob("*.sqlite"))
    integrity = True
    for database in databases:
        try:
            with closing(sqlite3.connect(database.as_uri() + "?mode=ro", uri=True)) as db:
                checked = db.execute("PRAGMA integrity_check").fetchall() == [("ok",)]
                integrity = checked and integrity
        except sqlite3.DatabaseError:
            integrity = False
    answer = {"files": restored["files"], "databases": len(databases), "integrity": integrity}
    if integrity and databases:
        shutil.rmtree("/work/restore")
        restore("/work/upgrade")
        answer["upgrade"] = start("/runtime")
        # The release Production runs, which a rollback puts back on the data this one upgraded.
        try:
            answer["rollback"] = start("/running")
        except ValueError:
            answer["rollback"] = None
    print(json.dumps(answer))


if __name__ == "__main__":
    try:
        main()
    except Exception:
        sys.exit(1)
