"""The crates a diff touches plus everything that depends on them.

  python tools/ci/changed_crates.py BASE [--metadata FILE]

Prints one workspace crate name per line, sorted.
"""
from __future__ import annotations

import argparse
import json
import subprocess
import sys
from pathlib import Path

from workspace_metadata import (
    cargo_metadata,
    package_dirs,
    posix,
    workspace_dependencies,
    workspace_packages,
)

ROOT = Path(__file__).resolve().parents[2]
GLOBAL_FILES = frozenset(
    {"Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml", "deny.toml", "rustfmt.toml"}
)
GLOBAL_PREFIXES = (".cargo/",)


def _git(root: Path, *args: str) -> str:
    result = subprocess.run(
        ["git", "-c", "core.quotePath=false", *args],
        cwd=root,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
    )
    if result.returncode != 0:
        message = result.stderr.strip() or f"git {' '.join(args)} failed"
        raise RuntimeError(message)
    return result.stdout


def changed_files_from_git(base: str, root: Path = ROOT) -> list[str]:
    """Files changed since the merge base with `base`, including uncommitted and untracked ones."""
    merge_base = _git(root, "merge-base", base, "HEAD").strip()
    if not merge_base:
        raise RuntimeError(f"no merge base between {base} and HEAD")
    names = _git(root, "diff", "--name-only", "--no-renames", merge_base).splitlines()
    names += _git(root, "ls-files", "--others", "--exclude-standard").splitlines()
    cleaned: list[str] = []
    for name in names:
        path = posix(name.strip())
        while path.startswith("./"):
            path = path[2:]
        if path and path not in cleaned:
            cleaned.append(path)
    return cleaned


def selected_crates(metadata: dict, changed_files: list[str]) -> list[str]:
    packages = workspace_packages(metadata)
    dirs = package_dirs(metadata)
    names = {pkg["name"] for pkg in packages}
    touched: set[str] = set()
    all_crates = False
    for raw in changed_files:
        path = posix(raw)
        while path.startswith("./"):
            path = path[2:]
        owners = [
            name
            for name, directory in dirs.items()
            if directory and (path == directory or path.startswith(directory + "/"))
        ]
        if owners:
            touched.update(owners)
        elif path in GLOBAL_FILES or path.startswith(GLOBAL_PREFIXES):
            all_crates = True
    if all_crates:
        return sorted(names)
    dependents: dict[str, set[str]] = {name: set() for name in names}
    for pkg in packages:
        for dep_name, _kind in workspace_dependencies(pkg, names):
            if dep_name != pkg["name"]:
                dependents[dep_name].add(pkg["name"])
    chosen = set(touched)
    pending = list(touched)
    while pending:
        name = pending.pop()
        for dependent in dependents.get(name, ()):
            if dependent not in chosen:
                chosen.add(dependent)
                pending.append(dependent)
    return sorted(chosen)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="changed_crates.py", description=__doc__)
    parser.add_argument("base", help="git branch or commit to compare against")
    parser.add_argument("--metadata", type=Path, help="read cargo metadata JSON from this file instead of running cargo")
    args = parser.parse_args(argv)
    try:
        if args.metadata:
            metadata = json.loads(args.metadata.read_text(encoding="utf-8"))
        else:
            metadata = cargo_metadata(ROOT)
        files = changed_files_from_git(args.base, ROOT)
        crates = selected_crates(metadata, files)
    except (OSError, RuntimeError, json.JSONDecodeError) as exc:
        print(f"changed_crates: {exc}", file=sys.stderr)
        return 1
    for name in crates:
        print(name)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
