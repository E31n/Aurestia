"""Manual workflow triggers and the two stable package publication hooks (ADR-24)."""
from __future__ import annotations

import re
from pathlib import Path

ON_LINE = re.compile(r"""^["']?on["']?\s*:\s*(.*)$""")
KEY_LINE = re.compile(r"""^["']?([A-Za-z0-9_-]+)["']?\s*:""")


def _strip_comment(line: str) -> str:
    quote: str | None = None
    for index, char in enumerate(line):
        if char in ("'", '"'):
            if quote is None:
                quote = char
            elif quote == char:
                quote = None
        elif char == "#" and quote is None:
            return line[:index]
    return line


def workflow_triggers(text: str) -> set[str]:
    lines = [_strip_comment(line).rstrip() for line in text.splitlines()]
    triggers: set[str] = set()
    for index, line in enumerate(lines):
        if not line or line[0] in " \t":
            continue
        match = ON_LINE.match(line)
        if not match:
            continue
        rest = match.group(1).strip()
        if rest:
            if rest.startswith("[") and rest.endswith("]"):
                for part in rest[1:-1].split(","):
                    name = part.strip().strip("'\"")
                    if name:
                        triggers.add(name)
            elif rest.startswith("{") and rest.endswith("}"):
                for part in rest[1:-1].split(","):
                    name = part.split(":", 1)[0].strip().strip("'\"")
                    if name:
                        triggers.add(name)
            else:
                name = rest.strip("'\"")
                if name:
                    triggers.add(name)
            return triggers
        entries: list[tuple[int, str]] = []
        for current in lines[index + 1 :]:
            if not current.strip():
                continue
            if current[0] not in " \t":
                break
            indent = len(current) - len(current.lstrip(" \t"))
            entries.append((indent, current.strip()))
        if entries:
            base = min(indent for indent, _ in entries)
            for indent, content in entries:
                if indent != base:
                    continue
                if content.startswith("- "):
                    triggers.add(content[2:].strip().strip("'\""))
                else:
                    key = KEY_LINE.match(content)
                    if key:
                        triggers.add(key.group(1))
        return triggers
    return triggers


def check_workflows(root: Path) -> list[str]:
    """Problems with the workflows under `.github/workflows`."""
    folder = root / ".github" / "workflows"
    if not folder.is_dir():
        return [".github/workflows: no workflow directory"]
    files = sorted(path for path in folder.rglob("*") if path.is_file())
    if not files:
        return [".github/workflows: no workflow files"]
    problems: list[str] = []
    for path in files:
        rel = path.relative_to(root).as_posix()
        try:
            text = path.read_text(encoding="utf-8")
            triggers = workflow_triggers(text)
        except OSError as exc:
            problems.append(f"{rel}: cannot read: {exc}")
            continue
        if "workflow_dispatch" not in triggers:
            problems.append(f"{rel}: missing workflow_dispatch trigger")
        for name in sorted(triggers - {"workflow_dispatch"}):
            if name == "release" and rel in (".github/workflows/aur.yml", ".github/workflows/winget.yml"):
                # Restrict the exception to the repository's published-only
                # release block and its explicit prerelease guard.
                guard = "    if: github.event_name == 'workflow_dispatch' || !github.event.release.prerelease"
                if (re.search(r"(?m)^  release:\s*\n    types: \[published\]\s*$", text)
                        and f"\n  guard:\n{guard}\n" in text
                        and f"\n  {path.stem}:\n    needs: guard\n" in text):
                    continue
            problems.append(f"{rel}: automatic trigger '{name}' is not allowed")
    return problems
