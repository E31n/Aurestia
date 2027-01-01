"""Tests for tools/check.py and tools/ci. Run with python -m unittest discover -s tools/ci."""
from __future__ import annotations

import contextlib
import io
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

CI_DIR = Path(__file__).resolve().parent
ROOT = CI_DIR.parents[1]
for _path in (CI_DIR, ROOT / "tools"):
    if str(_path) not in sys.path:
        sys.path.insert(0, str(_path))

import changed_crates
import check as check_tool
import check_layers
import workflows


def package(name: str, directory: str, deps: list[tuple[str, str | None]] | None = None) -> dict:
    return {
        "name": name,
        "id": f"path+file:///repo/{directory}#0.1.0",
        "source": None,
        "manifest_path": f"/repo/{directory}/Cargo.toml",
        "dependencies": [
            {"name": dep, "source": None, "kind": kind, "path": f"/repo/crates/{dep}"}
            for dep, kind in (deps or [])
        ],
    }


def metadata_for(packages: list[dict]) -> dict:
    return {
        "packages": packages,
        "workspace_members": [pkg["id"] for pkg in packages],
        "workspace_root": "/repo",
    }


class Checks(unittest.TestCase):
    def test_changed_paths_keep_whitespace_and_git_special_characters(self):
        paths = ["crates/demo/one\ttwo.rs", 'crates/demo/a"b.rs', "crates/demo/three\nfour.rs", " spaced "]
        outputs = ["abc123\n", "\0".join(paths) + "\0", paths[0] + "\0new file\0"]
        with patch.object(changed_crates, "_git", side_effect=outputs) as git:
            self.assertEqual(changed_crates.changed_files_from_git("base"), [*paths, "new file"])
        for call in git.call_args_list[1:]:
            self.assertIn("-z", call.args)

    def test_failed_setup_omits_encoded_environment(self):
        payload = check_tool.ENV_MARKER + "c3ludGhldGlj"
        for stdout, stderr, expected in (
            ("setup warning\n" + payload, "", "setup warning"),
            ("", "setup failed\n" + payload, "setup failed"),
            (payload, "", "exit code 7"),
        ):
            result = subprocess.CompletedProcess([], 7, stdout, stderr)
            with self.subTest(expected=expected), patch.object(subprocess, "run", return_value=result):
                with self.assertRaises(RuntimeError) as error:
                    check_tool.load_enter_environment(ROOT)
                self.assertEqual(str(error.exception), f"loading tools/enter failed: {expected}")

    def test_benchmark_dependency_is_development_only(self):
        table = (ROOT / "plan" / "architecture.md").read_text(encoding="utf-8")
        for kind in ("dev", "build", None):
            fixture = metadata_for([
                package("au-dsp", "crates/au-dsp"),
                package("au-library", "crates/au-library", [("au-dsp", kind)]),
            ])
            self.assertEqual(len(check_layers.check(fixture, table)), 0 if kind == "dev" else 1)

    def layer_violation_fails(self):
        fixture = metadata_for(
            [
                package("au-contracts", "crates/au-contracts"),
                package("au-engine", "crates/au-engine", [("au-contracts", None)]),
                package(
                    "au-ui-home",
                    "ui/au-ui-home",
                    [("au-contracts", None), ("au-engine", None)],
                ),
            ]
        )
        table = (ROOT / "plan" / "architecture.md").read_text(encoding="utf-8")
        problems = check_layers.check(fixture, table)
        text = "\n".join(problems)
        self.assertIn("au-ui-home", text)
        self.assertIn("au-engine", text)
        self.assertEqual(len(problems), 1)

        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "metadata.json"
            path.write_text(json.dumps(fixture), encoding="utf-8")
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = check_layers.main(["--metadata", str(path), "--root", str(ROOT)])
            self.assertEqual(code, 1)
            self.assertIn("au-ui-home", out.getvalue())
            self.assertIn("au-engine", out.getvalue())

    def changed_dependents(self):
        fixture = metadata_for(
            [
                package("au-contracts", "crates/au-contracts"),
                package("au-dsp", "crates/au-dsp", [("au-contracts", None)]),
                package(
                    "au-audio",
                    "crates/au-audio",
                    [("au-contracts", None), ("au-dsp", None)],
                ),
                package(
                    "au-analysis",
                    "crates/au-analysis",
                    [("au-contracts", None), ("au-dsp", None), ("au-audio", None)],
                ),
                package(
                    "au-engine",
                    "crates/au-engine",
                    [
                        ("au-contracts", None),
                        ("au-dsp", None),
                        ("au-audio", None),
                        ("au-analysis", None),
                    ],
                ),
                package("au-lyrics", "crates/au-lyrics", [("au-contracts", None)]),
            ]
        )
        selected = changed_crates.selected_crates(fixture, ["crates/au-dsp/src/lib.rs"])
        self.assertEqual(set(selected), {"au-dsp", "au-audio", "au-analysis", "au-engine"})
        self.assertNotIn("au-lyrics", selected)

    def docs_only_is_quick(self):
        checks = check_tool.select_checks(["plan/quality.md"], [])
        self.assertEqual([check.name for check in checks], ["plan.py check", "lobby.py check"])

    def no_automatic_triggers(self):
        self.assertEqual(workflows.check_workflows(ROOT), [])
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / ".github" / "workflows"
            folder.mkdir(parents=True)
            (folder / "good.yml").write_text("on:\n  workflow_dispatch:\n", encoding="utf-8")
            (folder / "bad.yml").write_text(
                "on:\n  workflow_dispatch:\n  push:\n  pull_request:\n  schedule:\n",
                encoding="utf-8",
            )
            problems = workflows.check_workflows(Path(tmp))
            self.assertEqual(len(problems), 3)
            self.assertTrue(all("bad.yml" in problem for problem in problems))
            for trigger in ("push", "pull_request", "schedule"):
                self.assertTrue(any(trigger in problem for problem in problems), trigger)

    def test_only_manual_dispatch_is_allowed(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / ".github" / "workflows"
            folder.mkdir(parents=True)
            path = folder / "events.yml"
            for event, text in (
                ("issues", "on: [workflow_dispatch, issues]"),
                ("release", "on:\n  - workflow_dispatch\n  - release\n"),
                ("workflow_run", "on:\n  workflow_dispatch:\n  'workflow_run':\n"),
            ):
                with self.subTest(event=event):
                    path.write_text(text, encoding="utf-8")
                    errors = workflows.check_workflows(Path(tmp))
                    self.assertEqual(len(errors), 1)
                    self.assertIn(event, errors[0])

    def test_only_package_jobs_may_follow_stable_publication(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp) / ".github" / "workflows"
            folder.mkdir(parents=True)
            header = ("on:\n  release:\n    types: [published]\n  workflow_dispatch:\n"
                      "jobs:\n  guard:\n    if: github.event_name == 'workflow_dispatch' || !github.event.release.prerelease\n")
            for name in ("aur.yml", "winget.yml"):
                path = folder / name
                config = header + f"  {path.stem}:\n    needs: guard\n"
                for content, allowed in (
                    (config, True),
                    (config.replace("[published]", "[created]"), False),
                    (config.replace("!github.event.release.prerelease", "true"), False),
                    (config.replace("    needs: guard\n", ""), False),
                    (config.replace("  release:", "  push:\n  release:"), False),
                ):
                    path.write_text(content, encoding="utf-8")
                    self.assertEqual(not workflows.check_workflows(Path(tmp)), allowed)
                path.unlink()
            (folder / "ci.yml").write_text(header + "  ci:\n    needs: guard\n", encoding="utf-8")
            self.assertTrue(workflows.check_workflows(Path(tmp)))

    test_layer_violation_fails = layer_violation_fails
    test_changed_dependents = changed_dependents
    test_docs_only_is_quick = docs_only_is_quick
    test_no_automatic_triggers = no_automatic_triggers


if __name__ == "__main__":
    unittest.main()
