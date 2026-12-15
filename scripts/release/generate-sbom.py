#!/usr/bin/env python3
"""Generate a CycloneDX 1.5 SBOM for the external crates in Cargo.lock.

Pure standard library, offline: the script itself never accesses the
network. It reads Cargo.lock with tomllib and lists every package that
comes from a registry or git source (workspace/path members, which have
no ``source`` in the lockfile, are excluded).

Cargo.lock contains no license metadata, so licenses are looked up in
the local Cargo registry cache only, in this order:

1. ``$CARGO_HOME/registry/src/*/<name>-<version>/Cargo.toml``
2. ``$CARGO_HOME/registry/cache/*/<name>-<version>.crate``
   (a gzipped tarball; its ``<name>-<version>/Cargo.toml`` is read
   in-memory via tarfile, nothing is extracted to disk)

``$CARGO_HOME`` defaults to ``~/.cargo``. Run ``cargo fetch --locked``
beforehand (e.g. in CI) to populate that cache. When no license can be
found locally the component gets ``NOASSERTION`` instead of a guessed
license.

An SPDX license expression found in a crate manifest is kept as-is,
with one limited normalisation: top-level commas (old-style separator,
outside any parentheses) split the expression into separate entries.
``OR`` / ``AND`` / ``WITH`` logic inside each entry is preserved
verbatim in a CycloneDX ``expression`` license object.

Usage:
    python3 scripts/release/generate-sbom.py
    python3 scripts/release/generate-sbom.py Cargo.lock sbom-rust.cdx.json
    python3 scripts/release/generate-sbom.py --lockfile Cargo.lock \
        --output sbom-rust.cdx.json
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import sys
import tarfile
import tomllib
import uuid
from datetime import datetime, timezone
from pathlib import Path
from urllib.parse import quote


def split_spdx_expressions(expression: str) -> list[str]:
    """Split an SPDX expression on top-level commas only.

    Parenthesised groups are kept intact, surrounding whitespace is
    trimmed and empty fragments are dropped. No other parsing of the
    expression is attempted.
    """
    parts: list[str] = []
    depth = 0
    current: list[str] = []
    for char in expression:
        if char == "(":
            depth += 1
        elif char == ")" and depth > 0:
            depth -= 1
        if char == "," and depth == 0:
            parts.append("".join(current))
            current = []
        else:
            current.append(char)
    parts.append("".join(current))
    return [part.strip() for part in parts if part.strip()]


def cargo_homes() -> list[Path]:
    homes: list[Path] = []
    env_home = os.environ.get("CARGO_HOME")
    if env_home:
        homes.append(Path(env_home))
    homes.append(Path.home() / ".cargo")
    seen: set[Path] = set()
    unique: list[Path] = []
    for home in homes:
        if home not in seen:
            seen.add(home)
            unique.append(home)
    return unique


def license_from_manifest_text(text: bytes) -> tuple[str | None, str | None]:
    """Return (license expression, license-file) from a crate Cargo.toml."""
    try:
        data = tomllib.loads(text.decode("utf-8", "replace"))
    except Exception:
        return None, None
    package = data.get("package", {})
    if not isinstance(package, dict):
        return None, None
    license_expr = package.get("license")
    license_file = package.get("license-file")
    return (
        license_expr if isinstance(license_expr, str) and license_expr.strip() else None,
        license_file if isinstance(license_file, str) and license_file.strip() else None,
    )


def lookup_license(name: str, version: str) -> tuple[str | None, str | None]:
    """Find (license, license-file) for one crate in the local registry cache."""
    dirname = f"{name}-{version}"
    for home in cargo_homes():
        src_dir = home / "registry" / "src"
        if src_dir.is_dir():
            for manifest in sorted(src_dir.glob(f"*/{dirname}/Cargo.toml")):
                try:
                    found = license_from_manifest_text(manifest.read_bytes())
                except OSError:
                    continue
                if found != (None, None):
                    return found
        cache_dir = home / "registry" / "cache"
        if cache_dir.is_dir():
            for crate_file in sorted(cache_dir.glob(f"*/{dirname}.crate")):
                try:
                    with tarfile.open(crate_file, "r:gz") as tar:
                        member = tar.extractfile(f"{dirname}/Cargo.toml")
                        if member is None:
                            continue
                        found = license_from_manifest_text(member.read())
                except (OSError, tarfile.TarError, EOFError):
                    continue
                if found != (None, None):
                    return found
    return None, None


def licenses_for(name: str, version: str) -> list[dict]:
    license_expr, license_file = lookup_license(name, version)
    if license_expr:
        return [
            {"expression": token}
            for token in split_spdx_expressions(license_expr)
        ] or [{"expression": "NOASSERTION"}]
    if license_file:
        return [{"license": {"name": license_file}}]
    return [{"expression": "NOASSERTION"}]


def workspace_version(manifest: Path) -> str | None:
    try:
        data = tomllib.loads(manifest.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError):
        return None
    workspace = data.get("workspace", {})
    if isinstance(workspace, dict):
        package = workspace.get("package", {})
        if isinstance(package, dict):
            version = package.get("version")
            if isinstance(version, str) and version:
                return version
    return None


def build_sbom(lockfile: Path) -> dict:
    try:
        with lockfile.open("rb") as handle:
            lock = tomllib.load(handle)
    except (OSError, tomllib.TOMLDecodeError) as exc:
        raise SystemExit(f"generate-sbom.py: cannot read {lockfile}: {exc}") from exc

    packages = lock.get("package", [])
    components: list[dict] = []
    seen: set[tuple[str, str]] = set()
    for package in packages:
        if not isinstance(package, dict):
            continue
        source = package.get("source")
        if not isinstance(source, str) or not source:
            # No source in Cargo.lock: workspace/path member, not external.
            continue
        name = package.get("name")
        version = package.get("version")
        if not isinstance(name, str) or not isinstance(version, str):
            continue
        key = (name, version)
        if key in seen:
            continue
        seen.add(key)
        purl_name = quote(name, safe=".-_")
        purl_version = quote(version, safe=".-_")
        purl = f"pkg:cargo/{purl_name}@{purl_version}"
        components.append(
            {
                "type": "library",
                "bom-ref": purl,
                "name": name,
                "version": version,
                "purl": purl,
                "licenses": licenses_for(name, version),
            }
        )
    components.sort(key=lambda c: (c["name"].lower(), c["version"]))

    # Deterministic serial number derived from the component purl list.
    digest = hashlib.sha256(
        "\n".join(c["purl"] for c in components).encode("utf-8")
    ).digest()
    serial = uuid.uuid5(uuid.NAMESPACE_URL, "PassGen-Next/sbom-rust/" + digest.hex())

    bom: dict = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "serialNumber": f"urn:uuid:{serial}",
        "version": 1,
        "metadata": {
            "timestamp": datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ"),
            "tools": [
                {
                    "vendor": "PassGen-Next",
                    "name": "scripts/release/generate-sbom.py",
                    "version": "1.0",
                }
            ],
        },
        "components": components,
    }

    version = workspace_version(lockfile.parent / "Cargo.toml")
    if version:
        bom["metadata"]["component"] = {
            "type": "application",
            "name": "PassGen-Next",
            "version": version,
        }
    return bom


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description="Generate a CycloneDX 1.5 SBOM from Cargo.lock (offline)."
    )
    parser.add_argument(
        "paths",
        nargs="*",
        help="optional [lockfile] [output]; defaults: Cargo.lock and "
        "sbom-rust.cdx.json in the current directory",
    )
    parser.add_argument("--lockfile", help="path to Cargo.lock")
    parser.add_argument("--output", help="path of the SBOM JSON to write")
    args = parser.parse_args(argv)

    lockfile = Path(args.lockfile) if args.lockfile else None
    output = Path(args.output) if args.output else None
    paths = [Path(p) for p in args.paths]
    if lockfile is None and output is None:
        if len(paths) >= 2:
            lockfile, output = paths[0], paths[1]
        elif len(paths) == 1:
            if paths[0].suffix == ".lock" or paths[0].name == "Cargo.lock":
                lockfile = paths[0]
            else:
                output = paths[0]
    elif lockfile is None and paths:
        lockfile = paths[0]
    elif output is None and paths:
        output = paths[0]

    if lockfile is None:
        lockfile = Path("Cargo.lock")
    if output is None:
        output = Path("sbom-rust.cdx.json")
    if not lockfile.is_file():
        parser.error(f"Cargo.lock not found: {lockfile}")

    bom = build_sbom(lockfile)
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_text(
        json.dumps(bom, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"Wrote {output} ({len(bom['components'])} components)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
