"""Offline release checks using only disposable local Git repositories."""
import os
from pathlib import Path
import subprocess
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import release


class ReleaseTests(unittest.TestCase):
    def git(self, *args, cwd=None):
        return subprocess.check_output(
            ["git", "-c", "user.name=Fixture", "-c", "user.email=test@example.invalid",
             "-c", "commit.gpgsign=false", "-c", "tag.gpgSign=false", *args],
            cwd=cwd or self.origin, text=True, stderr=subprocess.PIPE,
        ).strip()

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.origin = Path(tmp.name) / "origin"
        self.origin.mkdir()
        self.git("init", "-q", "-b", "main")
        (self.origin / "Cargo.toml").write_text(
            '[package]\nname = "fixture"\nversion = "1.2.3"\n', encoding="utf-8"
        )
        self.git("add", "Cargo.toml")
        self.git("commit", "-qm", "release")
        self.sha = self.git("rev-parse", "HEAD")
        self.git("tag", "-a", "v1.2.3", "-m", "release")
        checkout = Path(tmp.name) / "checkout"
        self.git("clone", "-q", str(self.origin), str(checkout))
        self.addCleanup(os.chdir, Path.cwd())
        os.chdir(checkout)
        # Isolate the event without clearing process-wide Git settings.
        self.event = {
            "GITHUB_EVENT_NAME": "push",
            "GITHUB_REF": "refs/tags/v1.2.3",
            "GITHUB_SHA": self.sha,
            "GITHUB_REPOSITORY": "codixor/sys-geo",
        }
        event = patch.object(release, "os", SimpleNamespace(environ=self.event))
        event.start()
        self.addCleanup(event.stop)

    def test_matching_tag_stays_valid_after_main_advances(self):
        self.git("commit", "--allow-empty", "-qm", "later work")
        with patch.object(release, "registry_commit", return_value=None), \
             patch.object(release, "fetch", return_value=None):
            self.assertEqual(release.inspect(), {
                "version": "1.2.3", "publish": "true",
                "create_release": "true", "required": "true",
            })

    def test_wrong_event_ref_or_sha_cannot_reach_registry(self):
        for change in (
            {"GITHUB_EVENT_NAME": "pull_request"},
            {"GITHUB_REF": "refs/heads/main"},
            {"GITHUB_REF": "refs/tags/v1.2.4"},
            {"GITHUB_SHA": "0" * 40},
        ):
            with self.subTest(change=change), patch.dict(self.event, change), \
                 patch.object(release, "registry_commit") as registry:
                with self.assertRaises(SystemExit):
                    release.inspect()
                registry.assert_not_called()

    def test_moved_or_deleted_tag_overrides_stale_checkout(self):
        self.git("commit", "--allow-empty", "-qm", "another commit")
        self.git("tag", "-f", "v1.2.3")
        with self.assertRaisesRegex(SystemExit, "Live tag"):
            release.verify_source("v1.2.3")
        self.git("tag", "-d", "v1.2.3")
        with self.assertRaisesRegex(SystemExit, "Cannot verify release refs"):
            release.verify_source("v1.2.3")

    def test_lightweight_tag_off_main_is_rejected_until_merged(self):
        self.git("switch", "-qc", "topic")
        self.git("commit", "--allow-empty", "-qm", "unmerged")
        head = self.git("rev-parse", "HEAD")
        self.git("tag", "-f", "v1.2.3")
        self.git("fetch", "origin", "topic", cwd=Path.cwd())
        self.git("checkout", "-q", "--detach", head, cwd=Path.cwd())
        with patch.dict(self.event, GITHUB_SHA=head):
            with self.assertRaisesRegex(SystemExit, "on main"):
                release.verify_source("v1.2.3")
            self.git("switch", "-q", "main")
            self.git("merge", "--ff-only", "topic")
            self.assertEqual(release.verify_source("v1.2.3"), head)


if __name__ == "__main__":
    unittest.main()
