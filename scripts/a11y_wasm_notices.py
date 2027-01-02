#!/usr/bin/env python3
"""Writes THIRD-PARTY-NOTICES.txt for the browser build of the accessibility engine.

    scripts/a11y_wasm_notices.py <out-file> [--package rs_office_a11y_wasm]
                                            [--metadata <cargo-metadata.json>]

Lists every crate in the normal and build dependency closure of the package
(dev-dependencies left out, for every target platform), with its name,
version, declared licence and repository, and appends the licence and notice
files found at the top of that crate's source directory. The engine's own
crates come first, with the licence files of this repository.

The closure is wider than what is linked into the module: it holds crates
used only while building, or only on other platforms. A crate too many in a
notices file does no harm; one too few does.

Fails (exit 1, nothing written) when a crate has neither a licence file nor a
declared licence. The same inputs give the same bytes: crates are ordered by
name and version, files by name, and no date, path or commit is written.

Standard library only. Reads crates from the local cargo cache (--offline).
"""
import argparse
import json
import os
import subprocess
import sys

PREFIXES = ("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")
RULE = "=" * 78
THIN = "-" * 78


def metadata(root, path):
    if path:
        with open(path, encoding="utf-8") as handle:
            return json.load(handle)
    out = subprocess.run(
        ["cargo", "metadata", "--offline", "--locked", "--format-version", "1",
         "--manifest-path", os.path.join(root, "Cargo.toml")],
        check=True, stdout=subprocess.PIPE)
    return json.loads(out.stdout.decode("utf-8"))


def closure(meta, package):
    """Ids reached from the package through normal and build dependencies."""
    starts = [p["id"] for p in meta["packages"]
              if p["name"] == package and p["id"] in meta["workspace_members"]]
    if len(starts) != 1:
        sys.exit("a11y_wasm_notices: no workspace package named %s" % package)
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    seen, todo = set(), [starts[0]]
    while todo:
        current = todo.pop()
        if current in seen:
            continue
        seen.add(current)
        for dep in nodes[current]["deps"]:
            if any(k["kind"] in (None, "build") for k in dep["dep_kinds"]):
                todo.append(dep["pkg"])
    return seen


def licence_files(directory, named=None):
    """(name, text) of the licence and notice files at the top of a directory."""
    names = set()
    for entry in os.listdir(directory):
        if entry.upper().startswith(PREFIXES) and os.path.isfile(os.path.join(directory, entry)):
            names.add(entry)
    # A crate may name its licence file outright; take it when it sits in the crate.
    if named and os.path.dirname(named) == "" and os.path.isfile(os.path.join(directory, named)):
        names.add(named)
    found = []
    for name in sorted(names, key=lambda n: (n.upper(), n)):
        with open(os.path.join(directory, name), "rb") as handle:
            text = handle.read().decode("utf-8", errors="replace")
        text = text.replace("\r\n", "\n").replace("\r", "\n").lstrip("\ufeff")
        found.append((name, text.rstrip() + "\n"))
    return found


def entry(lines, package, files, note=None):
    lines.append(RULE)
    lines.append("%s %s" % (package["name"], package["version"]))
    lines.append("Declared licence: %s" % (package.get("license") or "none declared; see the files below"))
    lines.append("Repository: %s" % (package.get("repository") or "none declared"))
    if package.get("authors"):
        lines.append("Authors: %s" % "; ".join(package["authors"]))
    if note:
        lines.append(note)
    elif not files:
        lines.append("No licence or notice file is in this crate's source directory.")
    lines.append(RULE)
    for name, text in files:
        lines.append("")
        lines.append("%s %s: %s" % (package["name"], package["version"], name))
        lines.append(THIN)
        lines.append(text.rstrip("\n"))
    lines.append("")


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("out")
    parser.add_argument("--package", default="rs_office_a11y_wasm")
    parser.add_argument("--metadata", help="a saved `cargo metadata --format-version 1` result, for tests")
    args = parser.parse_args()

    root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    meta = metadata(root, args.metadata)
    ids = closure(meta, args.package)
    packages = sorted((p for p in meta["packages"] if p["id"] in ids),
                      key=lambda p: (p["name"], p["version"], p["id"]))
    own = [p for p in packages if p["id"] in meta["workspace_members"]]
    third = [p for p in packages if p["id"] not in meta["workspace_members"]]

    third_files, missing, unfiled = {}, [], []
    for package in third:
        files = licence_files(os.path.dirname(package["manifest_path"]), package.get("license_file"))
        third_files[package["id"]] = files
        if not files and not package.get("license"):
            missing.append("%s %s" % (package["name"], package["version"]))
        elif not files:
            unfiled.append("%s %s" % (package["name"], package["version"]))
    if missing:
        sys.exit("a11y_wasm_notices: no licence file and no declared licence for: %s" % ", ".join(missing))

    workspace_root = meta["workspace_root"]
    root_files = licence_files(workspace_root)
    for package in own:
        if not package.get("license") and not root_files \
                and not licence_files(os.path.dirname(package["manifest_path"])):
            sys.exit("a11y_wasm_notices: the engine crate %s states no licence" % package["name"])

    lines = [
        "THIRD-PARTY NOTICES",
        "",
        "For the browser module of the accessibility engine (%s)." % args.package,
        "",
        "Part 1 names the engine's own crates and the licence they declare.",
        "Part 2 names every crate in their normal and build dependency closure,",
        "%d in all, with the licence each declares and the licence and notice" % len(third),
        "files found in its source. Crates used only while building, or only on",
        "other platforms, are listed too. Declared licences are copied from each",
        "crate's manifest and were not compared with the files beside them.",
        "",
        "Written by scripts/a11y_wasm_notices.py from `cargo metadata`.",
        "",
        "",
        "PART 1. THE ENGINE",
        "",
    ]
    for package in own:
        crate_files = licence_files(os.path.dirname(package["manifest_path"]))
        in_root = os.path.dirname(package["manifest_path"]) == workspace_root
        note = None
        if not crate_files and not in_root:
            note = ("This crate's directory holds no licence file. The files at the root of\n"
                    "its repository follow the list of engine crates.")
        if in_root:
            crate_files, note = [], "This crate is the root of the repository; its files follow the list of engine crates."
        entry(lines, package, crate_files, note)
    lines.append(RULE)
    lines.append("Licence and notice files at the root of the engine's repository")
    lines.append(RULE)
    if not root_files:
        lines.append("None found.")
    for name, text in root_files:
        lines.append("")
        lines.append("repository root: %s" % name)
        lines.append(THIN)
        lines.append(text.rstrip("\n"))
    lines += ["", "", "PART 2. THIRD-PARTY CRATES", ""]
    for package in third:
        entry(lines, package, third_files[package["id"]])

    text = "\n".join(lines).rstrip("\n") + "\n"
    os.makedirs(os.path.dirname(os.path.abspath(args.out)), exist_ok=True)
    with open(args.out, "w", encoding="utf-8", newline="\n") as handle:
        handle.write(text)
    print("%s: %d third-party crates, %d engine crates, %d bytes"
          % (os.path.basename(args.out), len(third), len(own), len(text.encode("utf-8"))))
    if unfiled:
        print("  declared licence but no licence file in the crate: %s" % ", ".join(unfiled), file=sys.stderr)


if __name__ == "__main__":
    main()
