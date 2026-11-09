#!/usr/bin/env python3
"""Turn Cargo.lock into flatpak-builder sources, so the sandboxed build can
compile offline.

Every crate in the lockfile becomes a `tar-gzip` source unpacked into
`cargo/vendor/<name>-<version>/` with the `.cargo-checksum.json` cargo wants for
a directory source, plus a cargo `config.toml` that points crates.io at that
directory. The manifest then sets CARGO_HOME to `<module dir>/cargo`.

    packaging/flatpak/generate-cargo-sources.py [Cargo.lock] > packaging/flatpak/cargo-sources.json

Only crates.io dependencies are supported (the lockfile has no git ones); it
refuses anything else rather than guessing. Standard library only (3.11+).
"""
import json
import sys
import tomllib
from pathlib import Path

REGISTRY = "registry+https://github.com/rust-lang/crates.io-index"
CONFIG = """\
[source.vendored-sources]
directory = "cargo/vendor"

[source.crates-io]
replace-with = "vendored-sources"
"""


def main() -> None:
    lock = Path(sys.argv[1] if len(sys.argv) > 1 else "Cargo.lock")
    sources = []
    for pkg in sorted(tomllib.loads(lock.read_text())["package"], key=lambda p: (p["name"], p["version"])):
        source = pkg.get("source")
        if source is None:  # a workspace member, built from the tree
            continue
        if source != REGISTRY:
            sys.exit(f"{pkg['name']}: unsupported source {source!r} (only crates.io is handled)")
        name, version, checksum = pkg["name"], pkg["version"], pkg["checksum"]
        dest = f"cargo/vendor/{name}-{version}"
        sources.append(
            {
                "type": "archive",
                "archive-type": "tar-gzip",
                "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
                "sha256": checksum,
                "dest": dest,
            }
        )
        sources.append(
            {
                "type": "inline",
                "contents": json.dumps({"package": checksum, "files": {}}),
                "dest": dest,
                "dest-filename": ".cargo-checksum.json",
            }
        )
    sources.append({"type": "inline", "contents": CONFIG, "dest": "cargo", "dest-filename": "config.toml"})
    json.dump(sources, sys.stdout, indent=2)
    print()


if __name__ == "__main__":
    main()
