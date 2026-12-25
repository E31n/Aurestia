"""Pack selected, cleared parametric files from a pinned local Git commit."""

import argparse
import gzip
import re
import subprocess
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("repository", type=Path)
    parser.add_argument("commit")
    parser.add_argument("manifest", type=Path, help="UTF-8 TSV with key, model, author and path")
    parser.add_argument("output", type=Path, help="use .gz for a compressed index")
    args = parser.parse_args()
    if not re.fullmatch(r"[0-9a-f]{40}(?:[0-9a-f]{24})?", args.commit):
        parser.error("provide a full commit hash")

    rows = ["AUEQ1"]
    keys = set()
    for line in args.manifest.read_text(encoding="utf-8-sig").splitlines():
        key, name, author, path = (s.strip() for s in line.split("\t"))
        if not all((key, name, author, path)) or key in keys:
            parser.error("empty field or duplicate key")
        keys.add(key)
        blob = subprocess.check_output(
            ["git", "--no-lazy-fetch", "-C", str(args.repository), "cat-file", "blob", f"{args.commit}:{path}"]
        )
        lines = blob.decode("utf-8-sig").splitlines()
        settings = [" ".join(s.partition("#")[0].split()) for s in lines]
        rows.append("\t".join([key, name, author, *filter(None, settings)]))

    data = ("\n".join(rows) + "\n").encode()
    if args.output.suffix == ".gz":
        data = gzip.compress(data, mtime=0)
    with args.output.open("xb") as output:
        output.write(data)


if __name__ == "__main__":
    main()
