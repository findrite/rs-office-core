#!/usr/bin/env python3
"""Tests of a11y_wasm_notices.py against a made-up dependency graph. Run: python3 scripts/a11y_wasm_notices_test.py"""
import json
import os
import subprocess
import sys
import tempfile
import unittest

SCRIPT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "a11y_wasm_notices.py")


def graph(root, licence_of_c="MIT", file_for_c=True):
    """engine -> a (normal) -> c (build); engine -> d (dev only). b is unrelated."""
    def crate(name, licence, files):
        directory = os.path.join(root, name)
        os.makedirs(directory, exist_ok=True)
        for file_name, text in files.items():
            with open(os.path.join(directory, file_name), "w", encoding="utf-8") as handle:
                handle.write(text)
        return {"id": name, "name": name, "version": "1.0.0", "license": licence, "license_file": None,
                "repository": "https://example.test/" + name, "authors": [],
                "manifest_path": os.path.join(directory, "Cargo.toml")}

    def dep(name, kind):
        return {"name": name, "pkg": name, "dep_kinds": [{"kind": kind, "target": None}]}

    with open(os.path.join(root, "LICENSE-MIT"), "w", encoding="utf-8") as handle:
        handle.write("root licence text\n")
    packages = [
        crate("engine", "MIT OR Apache-2.0", {}),
        crate("a", "MIT", {"LICENSE-MIT": "licence of a\r\n", "README.md": "not a licence"}),
        crate("b", "MIT", {"LICENSE": "licence of b\n"}),
        crate("c", licence_of_c, {"COPYING": "licence of c\n"} if file_for_c else {}),
        crate("d", "MIT", {"LICENSE": "licence of d\n"}),
    ]
    return {
        "packages": packages, "workspace_members": ["engine"], "workspace_root": root,
        "resolve": {"nodes": [
            {"id": "engine", "deps": [dep("a", None), dep("d", "dev")]},
            {"id": "a", "deps": [dep("c", "build")]},
            {"id": "b", "deps": []}, {"id": "c", "deps": []}, {"id": "d", "deps": []},
        ]},
    }


def run(root, meta):
    path = os.path.join(root, "meta.json")
    with open(path, "w", encoding="utf-8") as handle:
        json.dump(meta, handle)
    out = os.path.join(root, "out", "NOTICES.txt")
    done = subprocess.run([sys.executable, SCRIPT, out, "--package", "engine", "--metadata", path],
                          stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    text = open(out, encoding="utf-8").read() if os.path.exists(out) else None
    return done, text


class Notices(unittest.TestCase):
    def test_closure_order_and_files(self):
        with tempfile.TemporaryDirectory() as root:
            done, text = run(root, graph(root))
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn(b"2 third-party crates, 1 engine crates", done.stdout)
            self.assertIn("a 1.0.0: LICENSE-MIT", text)
            self.assertIn("licence of a\n", text)
            self.assertNotIn("\r", text)
            self.assertIn("c 1.0.0: COPYING", text)          # reached through a build dependency
            self.assertNotIn("licence of b", text)           # not a dependency
            self.assertNotIn("licence of d", text)           # a dev-dependency only
            self.assertNotIn("not a licence", text)
            self.assertIn("root licence text", text)
            self.assertLess(text.index("a 1.0.0"), text.index("c 1.0.0"))
            self.assertNotIn(root, text)                     # no path of this computer
            again, second = run(root, graph(root))
            self.assertEqual(text, second)

    def test_declared_licence_without_a_file_is_listed(self):
        with tempfile.TemporaryDirectory() as root:
            done, text = run(root, graph(root, file_for_c=False))
            self.assertEqual(done.returncode, 0, done.stderr)
            self.assertIn("No licence or notice file is in this crate's source directory.", text)
            self.assertIn(b"c 1.0.0", done.stderr)

    def test_no_file_and_no_declared_licence_fails(self):
        with tempfile.TemporaryDirectory() as root:
            done, text = run(root, graph(root, licence_of_c=None, file_for_c=False))
            self.assertEqual(done.returncode, 1)
            self.assertIn(b"c 1.0.0", done.stderr)
            self.assertIsNone(text)


if __name__ == "__main__":
    unittest.main()
