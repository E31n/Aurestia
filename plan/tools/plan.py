"""Task graph for Aurestia. Reads plan/tasks/*.md, asks tri who holds what. Python 3.11+, no packages.

  python plan/tools/plan.py ready [--lane AUD] [--all]        what can start now
  python plan/tools/plan.py show ID                           card facts and live status
  python plan/tools/plan.py claim ID --owner O --env E        lock a task through tri
  python plan/tools/plan.py brief ID [--review] [-o FILE]     one self-contained brief for the builder, or for a reviewer
  python plan/tools/plan.py verify ID                         did task/ID change only its own files?
  python plan/tools/plan.py done ID COMMIT [--approved-by NAME]   release a task whose approved commit is merged
  python plan/tools/plan.py drop ID --reason WHY              release without finishing
  python plan/tools/plan.py check                             validate cards, graph, coverage, links
  python plan/tools/plan.py index                             rewrite plan/TASKS.md
  python plan/tools/plan.py paths [PREFIX...]                 every path the cards own (FND-02 creates them)
"""
from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

MILESTONES = ["M0", "M1", "M2", "M3", "M4", "M5", "M6", "M7"]
LANES = {
    "FND": "Foundations", "SPK": "Spikes", "DSN": "Design", "LIB": "Store and library", "SRC": "Sources", "AUD": "Audio engine",
    "DSP": "Sound processing", "ENG": "Queue and engine", "LYR": "Lyrics", "THM": "Themes and skins", "HOM": "Lobby", "WGT": "Script widgets",
    "UIX": "App UI", "PLT": "Platform", "APP": "App assembly", "AND": "Android", "DIS": "Discovery", "CON": "Connected", "REL": "Quality and release",
}
SHARED = {"Cargo.toml": {"FND-02"}, "Cargo.lock": {"FND-02"}, "crates/au-contracts/": {"FND-02", "FND-03"}}
SECTIONS = ["## Tests first", "## Build", "## Verify", "## Done when"]
REQUIRED = {"id": str, "title": str, "milestone": str, "size": str, "role": str, "review": str, "gate": str,
            "depends": list, "resources": list, "requirements": list}
CHOICES = {"milestone": MILESTONES, "size": ["S", "M", "L"], "role": ["developer", "coordinator"],
           "review": ["standard", "deep"], "gate": ["none", "owner"]}
BRANCH = "develop"


class PlanError(Exception):
    pass


@dataclass
class Task:
    id: str
    title: str
    milestone: str
    size: str
    role: str
    review: str
    gate: str
    depends: list[str]
    resources: list[str]
    requirements: list[str]
    body: str = field(repr=False)
    path: Path = field(repr=False)

    @property
    def lane(self) -> str:
        return self.id.split("-")[0]


def overlap(a: str, b: str) -> bool:
    """tri's rule for plain paths: equal, or one contains the other."""
    a, b = a.rstrip("/"), b.rstrip("/")
    return a == b or a.startswith(b + "/") or b.startswith(a + "/")


class Plan:
    def __init__(self, root: Path):
        self.root = root
        self.errors: list[str] = []
        self.tasks: dict[str, Task] = {}
        for path in sorted((root / "tasks").glob("*.md")):
            self._load(path)
        self._above: dict[str, set[str]] = {}

    def _load(self, path: Path) -> None:
        text = path.read_text(encoding="utf-8")
        parts = text.split("+++\n", 2)
        if len(parts) != 3 or parts[0].strip():
            self.errors.append(f"{path.name}: no +++ front matter")
            return
        try:
            meta = tomllib.loads(parts[1])
        except tomllib.TOMLDecodeError as exc:
            self.errors.append(f"{path.name}: bad front matter: {exc}")
            return
        bad = [k for k, kind in REQUIRED.items() if not isinstance(meta.get(k), kind)]
        bad += [k for k in meta if k not in REQUIRED]
        bad += [f"{k}={meta[k]}" for k, allowed in CHOICES.items() if k in meta and meta[k] not in allowed]
        if bad:
            self.errors.append(f"{path.name}: wrong or missing fields: {', '.join(bad)}")
            return
        task = Task(**meta, body=parts[2], path=path)
        if task.id != path.stem or task.lane not in LANES:
            self.errors.append(f"{path.name}: id '{task.id}' does not match the file name or a known lane")
        self.tasks[task.id] = task

    # ---- graph -------------------------------------------------------------
    def above(self, tid: str, trail: tuple[str, ...] = ()) -> set[str]:
        """Everything that must finish before `tid`."""
        if tid in trail:
            raise PlanError("dependency cycle: " + " -> ".join((*trail[trail.index(tid):], tid)))
        if tid not in self._above:
            found: set[str] = set()
            for dep in self.tasks[tid].depends:
                if dep in self.tasks:
                    found |= {dep} | self.above(dep, (*trail, tid))
            self._above[tid] = found
        return self._above[tid]

    def unlocks(self, tid: str) -> int:
        return sum(tid in self.above(other) for other in self.tasks)

    def waves(self) -> list[list[str]]:
        depth: dict[str, int] = {}

        def level(tid: str) -> int:
            if tid not in depth:
                depth[tid] = 1 + max((level(d) for d in self.tasks[tid].depends), default=0)
            return depth[tid]

        for tid in self.tasks:
            level(tid)
        return [[t for t in self.tasks if depth[t] == n] for n in range(1, max(depth.values(), default=0) + 1)]

    # ---- checks ------------------------------------------------------------
    def check(self) -> list[str]:
        out = list(self.errors)
        for t in self.tasks.values():
            for dep in t.depends:
                if dep not in self.tasks:
                    out.append(f"{t.id}: depends on unknown task {dep}")
                elif MILESTONES.index(self.tasks[dep].milestone) > MILESTONES.index(t.milestone):
                    out.append(f"{t.id} ({t.milestone}): depends on later milestone {dep} ({self.tasks[dep].milestone})")
            if not t.resources:
                out.append(f"{t.id}: no resources")
            for r in t.resources:
                if re.search(r"[*?\[\\]|^/|^\./|\.\.", r):
                    out.append(f"{t.id}: resource '{r}' must be a plain repo-relative path")
                for shared, owners in SHARED.items():
                    if overlap(r, shared) and t.id not in owners:
                        out.append(f"{t.id}: '{r}' touches shared path '{shared}'")
            out += [f"{t.id}: missing section '{s}'" for s in SECTIONS if s not in t.body]
            if "**Goal:**" not in t.body or "**Read:**" not in t.body:
                out.append(f"{t.id}: missing **Goal:** or **Read:**")
        try:
            for t in self.tasks:
                self.above(t)
        except PlanError as exc:
            return [*out, str(exc)]
        ids = list(self.tasks)
        for i, a in enumerate(ids):
            for b in ids[i + 1:]:
                if a in self.above(b) or b in self.above(a):
                    continue
                for ra in self.tasks[a].resources:
                    for rb in self.tasks[b].resources:
                        if overlap(ra, rb):
                            out.append(f"{a} and {b} can run together but both own '{ra}' / '{rb}'")
        return out + self._coverage() + self._links() + self._references()

    def _coverage(self) -> list[str]:
        source = self.root / "requirements.md"
        if not source.is_file():
            return []
        known = set(re.findall(r"^\| (R-[A-Z]+-\d\d) \|", source.read_text(encoding="utf-8"), re.M))
        used = {r for t in self.tasks.values() for r in t.requirements}
        return [f"requirement {r} has no task" for r in sorted(known - used)] + \
               [f"unknown requirement {r}" for r in sorted(used - known)]

    def _links(self) -> list[str]:
        out = []
        docs = [*self.root.rglob("*.md"), *(p for p in [self.root.parent / "AGENTS.md"] if p.is_file())]
        for doc in docs:
            text = re.sub(r"```.*?```", "", doc.read_text(encoding="utf-8"), flags=re.S)
            for target in re.findall(r"\]\(([^)\s]+)\)", text):
                if re.match(r"[a-z]+:", target):
                    continue
                name, _, anchor = target.partition("#")
                dest = (doc.parent / name).resolve() if name else doc
                if not dest.exists():
                    out.append(f"{doc.relative_to(self.root.parent)}: broken link {target}")
                elif anchor and dest.suffix == ".md" and anchor not in _anchors(dest):
                    out.append(f"{doc.relative_to(self.root.parent)}: no heading #{anchor} in {name or doc.name}")
        return out

    def _references(self) -> list[str]:
        out, lanes = [], "|".join(LANES)
        for doc in sorted(self.root.rglob("*.md")):
            named = set(re.findall(rf"(?<!R-)\b((?:{lanes})-\d\d)\b", doc.read_text(encoding="utf-8")))
            out += [f"{doc.relative_to(self.root).as_posix()}: mentions unknown card {i}" for i in sorted(named - self.tasks.keys())]
        for t in self.tasks.values():
            verify = t.body.partition("## Verify")[2].partition("## Done when")[0]
            for r in t.resources:
                m = re.fullmatch(r"(?:crates|ui|apps)/([^/]+)/tests/(\w+)\.rs", r)
                if m and f"--test {m[2]}" not in verify and not re.search(rf"-p \S*{re.escape(m[1])} --locked$", verify, re.M) and "gradlew" not in verify:
                    out.append(f"{t.id}: Verify never runs {r}")
        return out

    # ---- output ------------------------------------------------------------
    def index(self) -> str:
        waves = self.waves()
        lines = ["# Tasks", "", "Generated by `python plan/tools/plan.py index`. Edit the cards, not this file.", "",
                 f"{len(self.tasks)} tasks. Live status: `python plan/tools/plan.py ready`.", "", "## Waves", "",
                 "What could run at the same time with unlimited agents. A task sits in the first wave where everything before it is done.", "",
                 "| Wave | Tasks | |", "|---|---|---|"]
        for n, ids in enumerate(waves, 1):
            lines.append(f"| {n} | {len(ids)} | {' '.join(f'[{i}](tasks/{i}.md)' for i in ids)} |")
        for m in MILESTONES:
            rows = [t for t in self.tasks.values() if t.milestone == m]
            if not rows:
                continue
            lines += ["", f"## {m} · {len(rows)} tasks", "", "| Task | | Size | After | Marks |", "|---|---|---|---|---|"]
            for t in sorted(rows, key=lambda t: (list(LANES).index(t.lane), t.id)):
                marks = ", ".join(x for x in ("deep review" if t.review == "deep" else "", "owner approves" if t.gate == "owner" else "") if x)
                lines.append(f"| [{t.id}](tasks/{t.id}.md) | {t.title} | {t.size} | {', '.join(t.depends) or 'nothing'} | {marks} |")
        return "\n".join(lines) + "\n"

    def brief(self, tid: str, review: bool = False) -> str:
        t = self.tasks[tid]
        read = re.search(r"\*\*Read:\*\*(.*)", t.body)
        docs, seen = [], set()
        for target in re.findall(r"\]\(([^)#\s]+)", read.group(1) if read else ""):
            doc = (t.path.parent / target).resolve()
            if doc.suffix == ".md" and doc not in seen and doc.name != "COMMON.md":
                seen.add(doc)
                docs.append(doc)
        owned = "\n".join(f"- `{r}`" for r in t.resources) + "\n\nEverything you need is below. Links point into the repository.\n"
        head = (f"# Review of {t.id}\n\nReview branch `task/{t.id}` against this card. Change nothing on it. The builder could change only:\n\n" if review else
                f"# Brief for {t.id}\n\nWork only in this worktree, on branch `task/{t.id}`. You may change only:\n\n") + owned
        rules = ["REVIEW.md", "COMMON.md"] if review else ["COMMON.md"]
        parts = [head, t.body.strip(), *((self.root / r).read_text(encoding="utf-8").strip() for r in rules)]
        parts += [f"<!-- {d.relative_to(self.root.parent).as_posix()} -->\n" + d.read_text(encoding="utf-8").strip() for d in docs]
        return "\n\n---\n\n".join(parts) + "\n"


def _anchors(doc: Path) -> set[str]:
    heads = re.findall(r"^#+ (.+)$", re.sub(r"```.*?```", "", doc.read_text(encoding="utf-8"), flags=re.S), re.M)
    return {re.sub(r"[^\w\- ]", "", re.sub(r"[`*]", "", h).lower()).strip().replace(" ", "-") for h in heads}


# ---- git and tri -----------------------------------------------------------
def git(*args: str, cwd: Path, ok: bool = True) -> str:
    res = subprocess.run(["git", *args], cwd=cwd, capture_output=True, text=True, encoding="utf-8")
    if ok and res.returncode:
        raise PlanError(f"git {' '.join(args)}: {res.stderr.strip()}")
    return res.stdout.strip() if res.returncode == 0 else ""


def primary(root: Path) -> Path:
    """Main checkout, also when called from a worktree. Tokens and briefs live there."""
    return Path(git("rev-parse", "--path-format=absolute", "--git-common-dir", cwd=root)).parent


def tri(*args: str, cwd: Path) -> dict:
    env = {**os.environ, "GIT_DEFAULT_HASH": git("rev-parse", "--show-object-format", cwd=cwd)}
    try:
        res = subprocess.run(["tri", *args, "--json"], cwd=cwd, capture_output=True, text=True, encoding="utf-8", env=env)
    except FileNotFoundError:
        raise PlanError("tri is not on PATH") from None
    try:
        data = json.loads(res.stdout)
    except json.JSONDecodeError:
        raise PlanError(f"tri {args[0]} failed ({res.returncode}): {(res.stderr or res.stdout).strip()}") from None
    if not data.get("ok"):
        err = data.get("error", {})
        extra = "".join(f"\n  '{c['requested']}' is held by {c['heldById']} ({c['heldByOwner']}@{c['heldByEnvironment']})"
                        for c in err.get("details", {}).get("conflicts", []))
        files = (err.get("details", {}).get("scope") or {}).get("unauthorizedFiles") or []
        extra += "".join(f"\n  not yours: {f}" for f in files)
        raise PlanError(f"tri {args[0]} refused (exit {err.get('exitCode')}): {err.get('message')}{extra}")
    return data


class Live:
    """Who holds what, from tri/state."""

    def __init__(self, repo: Path):
        self.records = tri("status", cwd=repo)["tasks"]
        self.done = {i for i, r in self.records.items() if r["status"] == "released" and str(r.get("releaseReason", "")).startswith("merged")}
        self.active = {i: r for i, r in self.records.items() if r["status"] == "active"}

    def blockers(self, plan: Plan, t: Task) -> list[str]:
        out = [f"waits for {d}" for d in t.depends if d not in self.done]
        for other, rec in self.active.items():
            if other != t.id and any(overlap(a, b) for a in t.resources for b in rec.get("resources", [])):
                out.append(f"files held by {other} ({rec['owner']}@{rec['environment']})")
        return out


def claim_file(repo: Path, tid: str) -> Path:
    return repo / ".tri" / ".local" / "claims" / f"{tid}.json"


def token(repo: Path, tid: str) -> str:
    path = claim_file(repo, tid)
    if not path.is_file():
        raise PlanError(f"no saved token for {tid}. It was claimed on another machine, or not at all")
    return json.loads(path.read_text(encoding="utf-8"))["reservation"]["token"]


def has_branch(repo: Path, tid: str) -> bool:
    return bool(git("rev-parse", "--verify", "--quiet", f"refs/heads/task/{tid}", cwd=repo, ok=False))


def merged(repo: Path, tid: str, commit: str) -> bool:
    """Did a `merge(<ID>): …` on develop itself bring in exactly this commit?"""
    full = git("rev-parse", "--verify", "--quiet", f"{commit}^{{commit}}", cwd=repo, ok=False).strip()
    log = git("log", BRANCH, "--first-parent", "--merges", "--format=%P%x09%s", cwd=repo, ok=False)
    merges = (line.partition("\t") for line in log.splitlines())
    return bool(full) and any(subject.startswith(f"merge({tid}): ") and parents.split()[1:] == [full] for parents, _, subject in merges)


def left_behind(repo: Path, tid: str, commit: str) -> list[str]:
    """What was added to task/<ID> after the merged commit, so nobody approved it."""
    return git("log", "--oneline", f"{commit}..task/{tid}", cwd=repo).splitlines() if has_branch(repo, tid) else []


# ---- commands --------------------------------------------------------------
def run(args: argparse.Namespace, plan: Plan) -> int:
    if args.cmd == "check":
        problems = plan.check()
        index = plan.root / "TASKS.md"
        if not problems and (not index.is_file() or index.read_text(encoding="utf-8") != plan.index()):
            problems.append("TASKS.md is out of date: run plan.py index")
        for p in problems:
            print("  -", p)
        widths = [len(w) for w in plan.waves()] if not problems else []
        print(f"{len(problems)} problem(s)" if problems else f"ok: {len(plan.tasks)} tasks, {len(widths)} waves, widest {max(widths)}")
        return 1 if problems else 0
    if args.cmd == "index":
        (plan.root / "TASKS.md").write_text(plan.index(), encoding="utf-8", newline="\n")
        print("wrote plan/TASKS.md")
        return 0

    if args.cmd == "paths":
        owned = sorted({r for t in plan.tasks.values() for r in t.resources if not args.prefix or r.startswith(tuple(args.prefix))})
        print("\n".join(owned))
        return 0

    if getattr(args, "id", None) and args.id not in plan.tasks:
        raise PlanError(f"unknown task {args.id}")
    if args.cmd == "brief":
        text = plan.brief(args.id, args.review)
        if args.output:
            out = Path(args.output)
            out.parent.mkdir(parents=True, exist_ok=True)
            out.write_text(text, encoding="utf-8", newline="\n")
            print(f"wrote {out} ({len(text.splitlines())} lines)")
        else:
            sys.stdout.write(text)
        return 0

    repo = primary(plan.root)
    if args.cmd == "ready":
        live = Live(repo)
        rows = [t for t in plan.tasks.values() if t.id not in live.done and t.id not in live.active and (not args.lane or t.lane == args.lane)]
        free = sorted((t for t in rows if not live.blockers(plan, t)), key=lambda t: (MILESTONES.index(t.milestone), -plan.unlocks(t.id), t.id))
        print(f"{len(live.done)} done, {len(live.active)} running, {len(free)} ready, {len(rows) - len(free)} waiting")
        for i, r in live.active.items():
            print(f"  running  {i:<8} {r['owner']}@{r['environment']}")
        for t in free if args.all else free[:15]:
            marks = " ".join(x for x in ("deep-review" if t.review == "deep" else "", "OWNER-GATE" if t.gate == "owner" else "") if x)
            print(f"  ready    {t.id:<8} {t.milestone} {t.size} unlocks {plan.unlocks(t.id):<3} {t.title} {marks}".rstrip())
        if not args.all and len(free) > 15:
            print(f"  … {len(free) - 15} more, see --all")
        return 0

    t = plan.tasks[args.id]
    if args.cmd == "show":
        live = Live(repo)
        state = "done" if t.id in live.done else "running" if t.id in live.active else "; ".join(live.blockers(plan, t)) or "ready"
        print(f"{t.id} {t.title}\n  {t.milestone} size {t.size}, role {t.role}, review {t.review}, gate {t.gate}\n  state: {state}\n  after: {', '.join(t.depends) or 'nothing'}"
              f"\n  unlocks {plan.unlocks(t.id)} later task(s)\n  owns:\n" + "\n".join(f"    {r}" for r in t.resources))
        return 0
    if args.cmd == "claim":
        live = Live(repo)
        if t.id in live.done:
            raise PlanError(f"{t.id} is already merged")
        if t.id in live.active:
            r = live.active[t.id]
            raise PlanError(f"{t.id} is already running: {r['owner']}@{r['environment']}")
        if blocked := live.blockers(plan, t):
            raise PlanError(f"{t.id} cannot start yet: " + "; ".join(blocked))
        cmd = ["claim", "--kind", "task", "--id", t.id, "--feature", f"F-{t.lane}", "--owner", args.owner, "--env", args.env]
        cmd += ["--depends-on", *t.depends] if t.depends else []
        data = tri(*cmd, "--resources", *t.resources, cwd=repo)
        path = claim_file(repo, t.id)
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(json.dumps(data, indent=2), encoding="utf-8")
        print(f"locked {t.id} for {args.owner}@{args.env}\nnext:\n  git worktree add ../au-wt/{t.id} -b task/{t.id} {BRANCH}"
              f"\n  python plan/tools/plan.py brief {t.id} -o ../au-wt/briefs/{t.id}.md")
        return 0
    if args.cmd == "verify":
        tri("validate", "--base", BRANCH, "--head", f"task/{t.id}", "--task", t.id, "--token", token(repo, t.id), cwd=repo)
        print(f"ok: task/{t.id} changes only its own files")
        return 0
    if args.cmd == "done":
        if not merged(repo, t.id, args.commit):
            raise PlanError(f"{args.commit} is not merged into {BRANCH} as {t.id}. Merge with: git merge --no-ff {args.commit} -m \"merge({t.id}): {t.title}\"")
        if t.gate == "owner" and not args.approved_by:
            raise PlanError(f"{t.id} needs the owner's approval: add --approved-by <name> once they said yes")
        reason = f"merged, approved by {args.approved_by}" if args.approved_by else "merged"
        if late := left_behind(repo, t.id, args.commit):
            print(f"note: task/{t.id} has commits after the merged one. Nobody approved them and they are not in {BRANCH}:", *late, sep="\n  ")
    else:
        reason = f"dropped: {args.reason}"
    tri("release", "--kind", "task", "--id", t.id, "--token", token(repo, t.id), "--reason", reason, cwd=repo)
    claim_file(repo, t.id).unlink()
    print(f"released {t.id} ({reason})")
    return 0


def main(argv: list[str] | None = None, root: Path | None = None) -> int:
    ap = argparse.ArgumentParser(prog="plan.py", description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="cmd", required=True)
    for name in ("check", "index"):
        sub.add_parser(name)
    sub.add_parser("paths").add_argument("prefix", nargs="*")
    p = sub.add_parser("ready")
    p.add_argument("--lane", choices=list(LANES))
    p.add_argument("--all", action="store_true")
    for name in ("show", "claim", "brief", "verify", "done", "drop"):
        p = sub.add_parser(name)
        p.add_argument("id")
        if name == "claim":
            p.add_argument("--owner", required=True)
            p.add_argument("--env", required=True)
        if name == "brief":
            p.add_argument("-o", "--output")
            p.add_argument("--review", action="store_true")
        if name == "done":
            p.add_argument("commit", help="the commit with the approvals")
            p.add_argument("--approved-by")
        if name == "drop":
            p.add_argument("--reason", required=True)
    args = ap.parse_args(argv)
    try:
        return run(args, Plan(root or Path(__file__).resolve().parents[1]))
    except PlanError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.stdout.reconfigure(encoding="utf-8")
    raise SystemExit(main())
