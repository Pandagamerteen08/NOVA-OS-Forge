"""Repository hygiene tests for tracked placeholder files."""

from __future__ import annotations

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import project


class TrackedPlaceholderTests(unittest.TestCase):
    def test_no_redundant_gitkeep_placeholders(self):
        tracked = project.tracked_files()
        placeholders = sorted(
            path
            for path in tracked
            if path == ".gitkeep" or path.endswith("/.gitkeep")
        )

        for placeholder in placeholders:
            directory = placeholder.rsplit("/", 1)[0] if "/" in placeholder else ""
            prefix = directory + "/" if directory else ""
            meaningful = [
                path
                for path in tracked
                if path.startswith(prefix)
                and Path(path).name not in (".gitkeep", ".gitignore")
            ]
            self.assertEqual(
                meaningful,
                [],
                "placeholder should have been removed because its tracked "
                "subtree contains real content: " + placeholder,
            )


if __name__ == "__main__":
    unittest.main()
