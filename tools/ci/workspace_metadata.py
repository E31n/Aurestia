"""Reading `cargo metadata` for the checks under `tools/ci`."""
from __future__ import annotations

import json
import posixpath
import subprocess
from pathlib import Path


def cargo_metadata(root: Path, env: dict[str, str] | None = None) -> dict:
    """The workspace part of `cargo metadata`; no dependency resolution or network."""
    result = subprocess.run(
        ["cargo", "metadata", "--no-deps", "--format-version", "1", "--locked"],
        cwd=root,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdin=subprocess.DEVNULL,
    )
    if result.returncode != 0:
        message = result.stderr.strip() or result.stdout.strip() or "cargo metadata failed"
        raise RuntimeError(message)
    return json.loads(result.stdout)


def posix(path: str) -> str:
    return path.replace("\\", "/").rstrip("/")


def workspace_packages(metadata: dict) -> list[dict]:
    packages = metadata.get("packages", [])
    members = metadata.get("workspace_members")
    if not members:
        return [pkg for pkg in packages if pkg.get("source") is None]
    wanted = set(members)
    return [pkg for pkg in packages if pkg.get("id") in wanted]


def relative_dir(pkg: dict, workspace_root: str) -> str:
    """Crate directory relative to the workspace root, with forward slashes."""
    root = posix(workspace_root)
    manifest = posix(pkg.get("manifest_path", ""))
    prefix = root + "/"
    if root and manifest.lower().startswith(prefix.lower()):
        manifest = manifest[len(prefix) :]
    return posixpath.dirname(manifest)


def package_dirs(metadata: dict) -> dict[str, str]:
    root = str(metadata.get("workspace_root", ""))
    return {pkg["name"]: relative_dir(pkg, root) for pkg in workspace_packages(metadata)}


def workspace_dependencies(pkg: dict, workspace_names: set[str]) -> list[tuple[str, str | None]]:
    """Workspace crates `pkg` depends on, with the dependency kind (None means normal)."""
    found: list[tuple[str, str | None]] = []
    seen: set[tuple[str, str | None]] = set()
    for dep in pkg.get("dependencies", []):
        name = dep.get("name")
        if not isinstance(name, str) or name not in workspace_names:
            continue
        if dep.get("source") not in (None, ""):
            continue
        kind = dep.get("kind")
        if kind is not None and not isinstance(kind, str):
            kind = None
        pair = (name, kind)
        if pair not in seen:
            seen.add(pair)
            found.append(pair)
    return found
