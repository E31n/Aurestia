"""One command proves a change is healthy before it is merged.

  python tools/check.py [--base develop] [--all] [--fast]

Without --all it checks what changed since --base: format, clippy, tests of the affected
crates, the layer check, plan.py check, lobby.py check, workflow triggers, cargo deny and
a browser type check. --all checks the whole workspace, as the hand-started workflow does.
--fast skips clippy, tests and the browser check.
"""
from __future__ import annotations

import argparse
import base64
import binascii
import json
import os
import subprocess
import sys
import threading
import time
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
from pathlib import Path

TOOLS = Path(__file__).resolve().parent
CI = TOOLS / "ci"
ROOT = TOOLS.parent
if str(CI) not in sys.path:
    sys.path.insert(0, str(CI))

import changed_crates
import workflows

NATIVE_ONLY = frozenset({"au-cast", "au-ffi", "aurestia-desktop", "aurestia-ctl", "aurestia-relay"})
ENV_MARKER = "<<<AU_ENV>>>"


@dataclass(frozen=True)
class Check:
    name: str
    cargo: bool
    argv: tuple[str, ...] = ()
    kind: str = "command"


@dataclass(frozen=True)
class Result:
    ok: bool
    output: str


def docs_only(changed_files: list[str]) -> bool:
    return all(path.startswith("plan/") or path.endswith(".md") for path in changed_files)


def _package_args(crates: list[str]) -> list[str]:
    args: list[str] = []
    for crate in crates:
        args.extend(("-p", crate))
    return args


def select_checks(
    changed_files: list[str],
    affected: list[str],
    *,
    all_: bool = False,
    fast: bool = False,
) -> list[Check]:
    plan = Check("plan.py check", False, (sys.executable, "plan/tools/plan.py", "check"))
    lobby = Check("lobby.py check", False, (sys.executable, "plan/tools/lobby.py", "check"))
    if not all_ and docs_only(changed_files):
        return [plan, lobby]
    checks = [
        plan,
        lobby,
        Check("layers", False, (sys.executable, "tools/ci/check_layers.py")),
        Check("no_automatic_triggers", False, kind="workflows"),
    ]
    if not all_ and not affected:
        return checks
    checks.append(Check("fmt", True, ("cargo", "fmt", "--all", "--check")))
    if not fast:
        if all_:
            checks.append(
                Check(
                    "clippy",
                    True,
                    ("cargo", "clippy", "--locked", "--workspace", "--all-targets", "--", "-D", "warnings"),
                )
            )
            checks.append(Check("tests", True, ("cargo", "test", "--locked", "--workspace", "--no-fail-fast")))
            checks.append(
                Check(
                    "browser",
                    True,
                    (
                        "cargo",
                        "check",
                        "--locked",
                        "--target",
                        "wasm32-unknown-unknown",
                        "--workspace",
                        "--exclude",
                        "au-cast",
                        "--exclude",
                        "au-ffi",
                        "--exclude",
                        "aurestia-desktop",
                        "--exclude",
                        "aurestia-ctl",
                        "--exclude",
                        "aurestia-relay",
                    ),
                )
            )
        else:
            packages = _package_args(affected)
            checks.append(
                Check(
                    "clippy",
                    True,
                    ("cargo", "clippy", "--locked", "--all-targets", *packages, "--", "-D", "warnings"),
                )
            )
            checks.append(Check("tests", True, ("cargo", "test", "--locked", "--no-fail-fast", *packages)))
            wasm = [crate for crate in affected if crate not in NATIVE_ONLY]
            if wasm:
                checks.append(
                    Check(
                        "browser",
                        True,
                        (
                            "cargo",
                            "check",
                            "--locked",
                            "--target",
                            "wasm32-unknown-unknown",
                            *_package_args(wasm),
                        ),
                    )
                )
    checks.append(Check("deny", True, ("cargo", "deny", "check")))
    return checks


def load_enter_environment(root: Path) -> dict[str, str]:
    """Run tools/enter in a child shell and return the environment it prepared."""
    if sys.platform == "win32":
        command = (
            "$ErrorActionPreference = 'Stop'\n"
            "& ./tools/enter.ps1 > $null\n"
            "$map = [ordered]@{}\n"
            "Get-ChildItem Env: | ForEach-Object { $map[$_.Name] = $_.Value }\n"
            "$json = $map | ConvertTo-Json -Compress\n"
            "$b64 = [Convert]::ToBase64String([Text.Encoding]::UTF8.GetBytes($json))\n"
            "Write-Output ('<<<AU_ENV>>>' + $b64)\n"
        )
        result = subprocess.run(
            ["powershell", "-NoProfile", "-Command", command],
            cwd=root,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            stdin=subprocess.DEVNULL,
        )
    else:
        helper = (
            "import base64,json,os;"
            "print('<<<AU_ENV>>>'+base64.b64encode(json.dumps(dict(os.environ)).encode()).decode())"
        )
        env = dict(os.environ)
        env["AU_CHECK_PYTHON"] = sys.executable
        env["AU_CHECK_HELPER"] = helper
        result = subprocess.run(
            [
                "bash",
                "-c",
                '. ./tools/enter.sh >/dev/null || exit 1; exec "$AU_CHECK_PYTHON" -c "$AU_CHECK_HELPER"',
            ],
            cwd=root,
            env=env,
            capture_output=True,
            text=True,
            encoding="utf-8",
            errors="replace",
            stdin=subprocess.DEVNULL,
        )
    if result.returncode != 0:
        # The marker introduces a reversible copy of the entire child environment.
        detail = (result.stderr or result.stdout).partition(ENV_MARKER)[0].strip()
        if not detail:
            detail = f"exit code {result.returncode}"
        raise RuntimeError(f"loading tools/enter failed: {detail}")
    for line in result.stdout.splitlines():
        if not line.startswith(ENV_MARKER):
            continue
        encoded = line[len(ENV_MARKER) :].strip()
        try:
            payload = base64.b64decode(encoded).decode("utf-8")
            data = json.loads(payload)
        except (binascii.Error, ValueError, UnicodeError) as exc:
            raise RuntimeError(f"loading tools/enter produced unreadable environment: {exc}") from exc
        if not isinstance(data, dict):
            raise RuntimeError("loading tools/enter produced no environment mapping")
        return {
            str(key): "" if value is None else str(value)
            for key, value in data.items()
            if str(key) and not str(key).startswith("=")
        }
    raise RuntimeError("loading tools/enter produced no environment")


def run_check(check: Check, env: dict[str, str] | None) -> Result:
    if check.kind == "workflows":
        problems = workflows.check_workflows(ROOT)
        return Result(not problems, "\n".join(problems))
    result = subprocess.run(
        check.argv,
        cwd=ROOT,
        env=env,
        capture_output=True,
        text=True,
        encoding="utf-8",
        errors="replace",
        stdin=subprocess.DEVNULL,
    )
    output = result.stdout
    if result.stderr:
        output = f"{output}\n{result.stderr}" if output else result.stderr
    return Result(result.returncode == 0, output)


def run_all(checks: list[Check], env: dict[str, str] | None) -> int:
    results: dict[str, tuple[bool, float, str]] = {}
    lock = threading.Lock()

    def run_and_record(check: Check) -> None:
        started = time.monotonic()
        try:
            result = run_check(check, env)
        except Exception as exc:  # one broken check must not hide the others
            result = Result(False, str(exc))
        elapsed = time.monotonic() - started
        with lock:
            results[check.name] = (result.ok, elapsed, result.output)
            status = "ok  " if result.ok else "FAIL"
            print(f"{status} {check.name} ({elapsed:.1f}s)", flush=True)

    others = [check for check in checks if not check.cargo]
    cargo = [check for check in checks if check.cargo]
    with ThreadPoolExecutor(max_workers=max(1, len(others))) as pool:
        futures = [pool.submit(run_and_record, check) for check in others]
        for check in cargo:
            run_and_record(check)
        for future in futures:
            future.result()
    failed = [check for check in checks if not results[check.name][0]]
    passed = len(checks) - len(failed)
    print(f"\nsummary: {passed} passed, {len(failed)} failed, {len(checks)} total")
    for check in failed:
        _, _, output = results[check.name]
        print(f"\n--- {check.name} ---")
        print(output.rstrip() if output.strip() else "(no output)")
    return 1 if failed else 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        prog="check.py",
        description=__doc__,
        formatter_class=argparse.RawDescriptionHelpFormatter,
    )
    parser.add_argument(
        "--base",
        default="develop",
        help="branch or commit to compare the working tree with (default: develop)",
    )
    parser.add_argument("--all", action="store_true", dest="all_", help="check the whole workspace")
    parser.add_argument("--fast", action="store_true", help="skip clippy, tests and the browser check")
    args = parser.parse_args(argv)
    env: dict[str, str] | None = None
    try:
        if args.all_:
            checks = select_checks([], [], all_=True, fast=args.fast)
        else:
            files = changed_crates.changed_files_from_git(args.base, ROOT)
            if docs_only(files):
                checks = select_checks(files, [], fast=args.fast)
            else:
                env = load_enter_environment(ROOT)
                metadata = changed_crates.cargo_metadata(ROOT, env)
                affected = changed_crates.selected_crates(metadata, files)
                checks = select_checks(files, affected, fast=args.fast)
        if env is None and any(check.cargo or check.name == "layers" for check in checks):
            env = load_enter_environment(ROOT)
    except (OSError, RuntimeError, ValueError) as exc:
        print(f"check: {exc}", file=sys.stderr)
        return 1
    return run_all(checks, env)


if __name__ == "__main__":
    raise SystemExit(main())
