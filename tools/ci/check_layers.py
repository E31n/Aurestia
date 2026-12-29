"""Compare `cargo metadata` with the crate table in `plan/architecture.md`.

  python tools/ci/check_layers.py [--metadata FILE] [--root DIR]

A crate may only depend on workspace crates its row in the table allows.
"""
from __future__ import annotations

import argparse
import fnmatch
import json
import re
import sys
from pathlib import Path

from workspace_metadata import (
    cargo_metadata,
    relative_dir,
    workspace_dependencies,
    workspace_packages,
)

ROOT = Path(__file__).resolve().parents[2]
BACKTICK = re.compile(r"`([^`]+)`")
EVERY_CRATE = re.compile(r"every\s+`([^`]+)`\s+crate")


def _backticks(text: str) -> list[str]:
    return BACKTICK.findall(text)


def _expand_braces(token: str) -> list[str]:
    match = re.search(r"\{([^{}]+)\}", token)
    if not match:
        return [token]
    expanded: list[str] = []
    for choice in match.group(1).split(","):
        filled = token[: match.start()] + choice.strip() + token[match.end() :]
        expanded.extend(_expand_braces(filled))
    return expanded


def _table_rows(markdown: str) -> list[tuple[str, str]]:
    """The (crate, may depend on) cells of the Crates table."""
    rows: list[tuple[str, str]] = []
    inside = False
    for line in markdown.splitlines():
        if line.startswith("## "):
            inside = line.strip().lower() == "## crates"
            continue
        if not inside:
            continue
        stripped = line.strip()
        if not stripped.startswith("|"):
            if rows:
                break
            continue
        cells = [cell.strip() for cell in stripped.strip("|").split("|")]
        if len(cells) < 3:
            continue
        first = cells[0]
        if first.lower() == "crate" or (first and set(first) <= set("-: ")):
            continue
        rows.append((first, cells[2]))
    return rows


def _selector_matches(selector: str, name: str, directory: str) -> bool:
    for part in _expand_braces(selector.strip()):
        part = part.strip().strip("/")
        if not part:
            continue
        if fnmatch.fnmatchcase(name, part) or fnmatch.fnmatchcase(directory, part):
            return True
    return False


def _allowed_names(cell: str, crates: list[dict], above: set[str]) -> set[str]:
    lower = cell.lower()
    all_names = {crate["name"] for crate in crates}
    if "anything" in lower:
        return all_names
    if "nothing in the workspace" in lower:
        return set()
    if "everything above" in lower:
        return set(above)
    allowed: set[str] = set()
    match = EVERY_CRATE.search(cell)
    if match:
        prefix = match.group(1).replace("\\", "/").strip("/")
        if prefix:
            allowed.update(
                crate["name"]
                for crate in crates
                if crate["dir"] == prefix or crate["dir"].startswith(prefix + "/")
            )
    for token in _backticks(cell):
        for crate in crates:
            if _selector_matches(token, crate["name"], crate["dir"]):
                allowed.add(crate["name"])
    return allowed


def check(metadata: dict, markdown: str) -> list[str]:
    """Every workspace crate whose dependencies its table row does not allow."""
    packages = workspace_packages(metadata)
    root = str(metadata.get("workspace_root", ""))
    crates = [
        {"name": pkg["name"], "dir": relative_dir(pkg, root), "pkg": pkg}
        for pkg in packages
    ]
    names = {crate["name"] for crate in crates}
    allowed_by_crate: dict[str, set[str]] = {}
    dev_only: dict[str, set[str]] = {}
    above: set[str] = set()
    for crate_cell, allowed_cell in _table_rows(markdown):
        selectors = _backticks(crate_cell)
        matched = {
            crate["name"]
            for crate in crates
            if any(_selector_matches(selector, crate["name"], crate["dir"]) for selector in selectors)
        }
        normal, _, development = allowed_cell.partition("Development dependencies include")
        allowed = _allowed_names(normal, crates, above)
        extra = _allowed_names(development, crates, above)
        for name in matched:
            allowed_by_crate.setdefault(name, set()).update(allowed)
            dev_only.setdefault(name, set()).update(extra)
        above.update(matched)
    violations: list[str] = []
    for crate in crates:
        name = crate["name"]
        if name not in allowed_by_crate:
            violations.append(f"{name} is not listed in plan/architecture.md")
            continue
        allowed = allowed_by_crate[name]
        reported: set[str] = set()
        for dep_name, kind in workspace_dependencies(crate["pkg"], names):
            if dep_name == name:
                continue
            # Test-only helpers are dev-dependencies of every crate.
            if kind == "dev" and (dep_name in ("au-contracts", "au-testkit") or dep_name in dev_only[name]):
                continue
            if dep_name in allowed or dep_name in reported:
                continue
            reported.add(dep_name)
            violations.append(f"{name} depends on {dep_name}, which plan/architecture.md does not allow")
    return sorted(violations)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="check_layers.py", description=__doc__)
    parser.add_argument("--metadata", type=Path, help="read cargo metadata JSON from this file instead of running cargo")
    parser.add_argument("--root", type=Path, default=ROOT, help="repository root with plan/architecture.md")
    args = parser.parse_args(argv)
    root = args.root.resolve()
    try:
        if args.metadata:
            metadata = json.loads(args.metadata.read_text(encoding="utf-8"))
        else:
            metadata = cargo_metadata(root)
        markdown = (root / "plan" / "architecture.md").read_text(encoding="utf-8")
    except (OSError, RuntimeError, json.JSONDecodeError) as exc:
        print(f"check_layers: {exc}", file=sys.stderr)
        return 1
    violations = check(metadata, markdown)
    if violations:
        for line in violations:
            print(line)
        return 1
    print(f"layers: ok ({len(workspace_packages(metadata))} workspace crates)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
