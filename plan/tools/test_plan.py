"""python -m unittest discover -s plan/tools

The last test drives the real `tri` against a throwaway repository and a local bare remote.
"""
import contextlib
import io
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

import plan as P

BODY = "\n# {id}\n\n**Goal:** x\n\n**Read:** [c](../COMMON.md)\n\n## Tests first\n\n- x\n\n## Build\n\n- x\n\n## Verify\n\n- x\n\n## Done when\n\n- x\n"


def card(root: Path, tid: str, depends=(), resources=("a/",), milestone="M1", gate="none", reqs=()) -> None:
    listing = lambda xs: "[" + ", ".join(f'"{x}"' for x in xs) + "]"
    (root / "tasks").mkdir(parents=True, exist_ok=True)
    (root / "tasks" / f"{tid}.md").write_text(
        f'+++\nid = "{tid}"\ntitle = "T {tid}"\nmilestone = "{milestone}"\nsize = "S"\nrole = "developer"\nreview = "standard"\ngate = "{gate}"\n'
        f"depends = {listing(depends)}\nresources = {listing(resources)}\nrequirements = {listing(reqs)}\n+++\n" + BODY.format(id=tid), encoding="utf-8")


class Graph(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, self.tmp, ignore_errors=True)
        self.root = self.tmp / "plan"
        self.root.mkdir()
        (self.root / "COMMON.md").write_text("# Common\n", encoding="utf-8")

    def problems(self) -> str:
        return "\n".join(P.Plan(self.root).check())

    def test_clean_graph_passes(self):
        card(self.root, "AUD-01", resources=["crates/a/"])
        card(self.root, "AUD-02", ["AUD-01"], ["crates/a/src/x.rs"])  # overlap is fine: it runs after
        self.assertEqual(self.problems(), "")

    def test_parallel_overlap_is_reported(self):
        card(self.root, "AUD-01", resources=["crates/a/"])
        card(self.root, "AUD-02", resources=["crates/a/src/x.rs"])
        self.assertIn("AUD-01 and AUD-02 can run together", self.problems())

    def test_similar_prefix_is_not_overlap(self):
        self.assertFalse(P.overlap("crates/a/", "crates/ab/"))
        self.assertTrue(P.overlap("crates/a", "crates/a/src/x.rs"))

    def test_cycle_unknown_dependency_and_later_milestone(self):
        card(self.root, "AUD-01", ["AUD-02"], ["a/"])
        card(self.root, "AUD-02", ["AUD-01"], ["b/"])
        self.assertIn("dependency cycle", self.problems())
        card(self.root, "AUD-01", ["AUD-09"], ["a/"])
        card(self.root, "AUD-02", ["AUD-01"], ["b/"], milestone="M0")
        text = self.problems()
        self.assertIn("unknown task AUD-09", text)
        self.assertIn("depends on later milestone", text)

    def test_shared_files_globs_and_requirements(self):
        (self.root / "requirements.md").write_text("| R-X-01 | a | M1 | D |\n| R-X-02 | b | M1 | D |\n", encoding="utf-8")
        card(self.root, "AUD-01", resources=["Cargo.lock", "a/*.rs"], reqs=["R-X-01", "R-X-09"])
        text = self.problems()
        for part in ("touches shared path", "plain repo-relative path", "requirement R-X-02 has no task", "unknown requirement R-X-09"):
            self.assertIn(part, text)

    def test_broken_link_and_missing_section(self):
        card(self.root, "AUD-01")
        path = self.root / "tasks" / "AUD-01.md"
        path.write_text(path.read_text(encoding="utf-8").replace("COMMON.md", "NOPE.md").replace("## Verify", "## Other"), encoding="utf-8")
        text = self.problems()
        self.assertIn("broken link", text)
        self.assertIn("missing section '## Verify'", text)

    def test_unknown_card_ids_and_tests_that_never_run(self):
        card(self.root, "AUD-01", resources=["crates/au-x/tests/one.rs"])
        (self.root / "COMMON.md").write_text("# Common\n\nSee AUD-07 and R-AUD-08.\n", encoding="utf-8")
        text = self.problems()
        self.assertIn("COMMON.md: mentions unknown card AUD-07", text)
        self.assertNotIn("AUD-08", text)
        self.assertIn("AUD-01: Verify never runs crates/au-x/tests/one.rs", text)
        path = self.root / "tasks" / "AUD-01.md"
        path.write_text(path.read_text(encoding="utf-8").replace("## Verify\n\n- x", "## Verify\n\ncargo test -p au-x --locked --test one"), encoding="utf-8")
        self.assertNotIn("never runs", self.problems())

    def test_brief_contains_card_rules_and_docs(self):
        card(self.root, "AUD-01", resources=["crates/a/"])
        text = P.Plan(self.root).brief("AUD-01")
        self.assertIn("`crates/a/`", text)
        self.assertEqual(text.count("# Common"), 1)

    def test_review_brief_adds_the_guide_and_forbids_changes(self):
        card(self.root, "AUD-01", resources=["crates/a/"])
        (self.root / "REVIEW.md").write_text("# Reviewing\n", encoding="utf-8")
        text = P.Plan(self.root).brief("AUD-01", review=True)
        self.assertIn("Change nothing on it", text)
        self.assertNotIn("Work only in this worktree", text)
        self.assertLess(text.index("# Reviewing"), text.index("# Common"))
        self.assertNotIn("# Reviewing", P.Plan(self.root).brief("AUD-01"))


class Merged(unittest.TestCase):
    def test_counts_the_approved_commit_wherever_the_branch_is_now(self):
        repo = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, repo, ignore_errors=True)
        subprocess.run(["git", "init", "-q", "-b", P.BRANCH, "."], cwd=repo, check=True)
        sh = lambda *a: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *a], cwd=repo, check=True, capture_output=True, text=True).stdout.strip()

        def commit(text: str) -> str:
            sh("commit", "-q", "--allow-empty", "-m", text)
            return sh("rev-parse", "HEAD")

        commit("base")
        sh("checkout", "-qb", "task/AUD-01")
        approved = commit("reviewed work")
        self.assertIsNone(P.merged(repo, "AUD-01"))
        late = commit("added after the approvals")
        sh("checkout", "-q", P.BRANCH)
        sh("merge", "-q", "--no-ff", approved, "-m", "merge(AUD-01): T")
        self.assertEqual(P.merged(repo, "AUD-01"), approved)
        self.assertEqual([late[:7]], [line.split()[0][:7] for line in P.left_behind(repo, "AUD-01", approved)])
        sh("branch", "-D", "task/AUD-01")
        self.assertEqual(P.merged(repo, "AUD-01"), approved)
        self.assertEqual(P.left_behind(repo, "AUD-01", approved), [])

        sh("checkout", "-qb", "task/AUD-02", f"{P.BRANCH}~1")
        commit("other work")
        sh("checkout", "-qb", "stray")
        wrong = commit("not on the task branch")
        sh("checkout", "-q", P.BRANCH)
        sh("merge", "-q", "--no-ff", wrong, "-m", "merge(AUD-02): wrong commit")
        self.assertIsNone(P.merged(repo, "AUD-02"))
        commit("docs: how merge(AUD-03): works")
        self.assertIsNone(P.merged(repo, "AUD-03"))


@unittest.skipUnless(shutil.which("tri"), "tri is not installed")
class WithRealTri(unittest.TestCase):
    def test_lock_cycle(self):
        tmp = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, tmp, ignore_errors=True)
        repo, root = tmp / "repo", tmp / "repo" / "plan"
        sh = lambda *a: subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@example.invalid", *a], cwd=repo, check=True, capture_output=True)
        root.mkdir(parents=True)
        subprocess.run(["git", "init", "-q", "-b", P.BRANCH, "."], cwd=repo, check=True)
        subprocess.run(["git", "init", "-q", "--bare", str(tmp / "locks.git")], check=True)
        sh("remote", "add", "origin", str(tmp / "locks.git"))
        subprocess.run(["tri", "init", "--no-discover", "--no-ci"], cwd=repo, check=True, capture_output=True)
        (root / "COMMON.md").write_text("# Common\n", encoding="utf-8")
        card(root, "AUD-01", resources=["a/"], gate="owner")
        card(root, "AUD-02", ["AUD-01"], ["b/"])
        sh("add", "-A")
        sh("commit", "-qm", "base")

        def cli(*argv: str) -> tuple[int, str]:
            out = io.StringIO()
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(out):
                code = P.main(list(argv), root)
            return code, out.getvalue()

        who = ("--owner", "me", "--env", "lab")
        self.assertIn("AUD-02 cannot start yet: waits for AUD-01", cli("claim", "AUD-02", *who)[1])
        self.assertEqual(cli("claim", "AUD-01", *who)[0], 0)
        self.assertIn("already running", cli("claim", "AUD-01", *who)[1])
        self.assertNotIn("tok_", cli("ready")[1])

        sh("checkout", "-qb", "task/AUD-01")
        (repo / "a").mkdir()
        (repo / "a" / "x.rs").write_text("ok", encoding="utf-8")
        sh("add", "-A")
        sh("commit", "-qm", "work")
        sh("checkout", "-q", P.BRANCH)
        self.assertIn("not merged", cli("done", "AUD-01")[1])
        self.assertEqual(cli("verify", "AUD-01")[0], 0)
        sh("merge", "-q", "--no-ff", "task/AUD-01", "-m", "merge(AUD-01): T")
        sh("checkout", "-q", "task/AUD-01")
        sh("commit", "-q", "--allow-empty", "-m", "one more thing")
        sh("checkout", "-q", P.BRANCH)
        self.assertIn("needs the owner's approval", cli("done", "AUD-01")[1])
        code, text = cli("done", "AUD-01", "--approved-by", "me")
        self.assertEqual(code, 0)
        self.assertIn("one more thing", text)
        self.assertIn("already merged", cli("claim", "AUD-01", *who)[1])

        self.assertEqual(cli("claim", "AUD-02", *who)[0], 0)
        sh("checkout", "-qb", "task/AUD-02")
        (repo / "stray.txt").write_text("no", encoding="utf-8")
        sh("add", "-A")
        sh("commit", "-qm", "stray")
        sh("checkout", "-q", P.BRANCH)
        code, text = cli("verify", "AUD-02")
        self.assertEqual(code, 1)
        self.assertIn("not yours: stray.txt", text)
        self.assertEqual(cli("drop", "AUD-02", "--reason", "test")[0], 0)
        self.assertIn("ready    AUD-02", cli("ready")[1])


if __name__ == "__main__":
    unittest.main()
