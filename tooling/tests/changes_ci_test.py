import importlib.util
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
spec = importlib.util.spec_from_file_location("changes_ci", ROOT / "tooling/ci/changes.py")
changes = importlib.util.module_from_spec(spec)
spec.loader.exec_module(changes)

EVERY = set(changes.SUITES)


class NeededTest(unittest.TestCase):
    def assertRuns(self, paths, suites, pull_request=True):
        found, _ = changes.needed(paths, pull_request)
        self.assertEqual({suite for suite, runs in found.items() if runs}, suites, paths)

    def test_a_suite_skips_only_when_every_change_is_of_a_kind_it_never_reads(self):
        for paths, suites in [
            (["android/relay/build.gradle.kts"], {"android"}),
            (["README.md", "features/dvic/README.md"], {"api", "scaffold"}),
            (["features/dvic/frontend/DvicPage.tsx"], EVERY - {"core", "collectors", "android"}),
            (["app/frontend/main.tsx", "README.md"], EVERY - {"core", "collectors", "android"}),
            # The backend's export test writes the manifests' list from the manifests.
            (["features/dvic/frontend/feature.ts"], EVERY - {"android"}),
            (["app/frontend/features.ts"], EVERY - {"android"}),
            (["android/README.md", "README.md"], {"android", "api", "scaffold"}),
            # The support worker ships its skills' Markdown.
            (["services/support-worker/hermes/skills/dispatch-context/SKILL.md"], EVERY - {"android"}),
            # Only a folder named frontend holds frontend code.
            (["features/dvic/backend/frontend.rs"], EVERY - {"android"}),
            # TypeScript and CSS elsewhere, tests and tools: no Rust reads them.
            (
                ["features/dvic/tests/api/dvic.test.ts", "tooling/scaffold/cli.ts", "vite.config.ts"],
                EVERY - {"core", "android"},
            ),
            # But the bindings the backend's export test generates, and what the core job runs.
            (["features/dvic/api/generated/Dvic.ts"], EVERY - {"android"}),
            (["mcp/api/generated/tools.ts"], EVERY - {"android"}),
            (["tooling/ci/checks.ts"], EVERY - {"android"}),
            (["tooling/testing/ci-tools.ts"], EVERY - {"android"}),
            # Embedded scripts are JavaScript, which collectors compile in.
            (["collectors/cortex/scripts/timecard.js"], EVERY - {"android"}),
            (["features/dvic/backend/dvic.rs", "android/app/x.kt"], EVERY),
            (["tooling/ci/changes.py"], EVERY),
            ([".github/workflows/checks.yml"], EVERY),
        ]:
            self.assertRuns(paths, suites)

    def test_a_push_runs_every_suite_and_the_android_apps_only_for_their_change(self):
        self.assertRuns(["README.md"], EVERY - {"android"}, pull_request=False)
        self.assertRuns(["android/relay/build.gradle.kts"], EVERY, pull_request=False)

    def test_every_suite_runs_when_the_change_is_unknown(self):
        for pull_request in (True, False):
            self.assertRuns(None, EVERY, pull_request)
            self.assertRuns([], EVERY, pull_request)


class RebuildsTest(unittest.TestCase):
    def test_a_pr_builds_the_debug_backend_only_for_what_it_compiles_from(self):
        for paths, builds in [
            (["features/dvic/backend/dvic.rs"], True),
            (["Cargo.lock"], True),
            (["ops/launchers/update-dev.py"], True),
            (["services/support-worker/hermes/skills/dispatch-context/SKILL.md"], True),
            (["features/dvic/frontend/DvicPage.tsx", "features/dvic/api/client.ts"], False),
            (["features/dvic/tests/backend/dvic.rs", "tooling/cli/src/main.rs"], False),
            (["tooling/cli/src/commands.rs", "tooling/cli/src/line.rs"], False),
            (["README.md", "android/relay/build.gradle.kts", ".github/workflows/checks.yml"], False),
        ]:
            self.assertEqual(changes.rebuilds(paths, pull_request=True), builds, paths)

    def test_builds_it_outside_a_pr_or_for_an_unknown_change(self):
        self.assertTrue(changes.rebuilds(["README.md"], pull_request=False))
        self.assertTrue(changes.rebuilds(None, pull_request=True))
        self.assertTrue(changes.rebuilds([], pull_request=True))


class ChangedTest(unittest.TestCase):
    def test_reads_a_path_git_would_quote(self):
        with tempfile.TemporaryDirectory() as root:
            git = lambda *args: subprocess.run(
                ["git", "-c", "user.name=t", "-c", "user.email=t@t", *args],
                cwd=root, check=True, capture_output=True,
            )
            git("init", "-q")
            Path(root, "README.md").write_text("one")
            git("add", "-A")
            git("commit", "-qm", "base")
            Path(root, "android").mkdir()
            Path(root, "android", "réponse.json").write_text("{}")
            git("add", "-A")
            git("commit", "-qm", "change")
            printed = subprocess.run(
                [sys.executable, str(ROOT / "tooling/ci/changes.py"), "pull_request"],
                cwd=root, check=True, capture_output=True, text=True,
            ).stdout.splitlines()
        self.assertIn("android=true", printed)
        self.assertIn("changed=android", printed)


if __name__ == "__main__":
    unittest.main()
