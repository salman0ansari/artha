"""Offline contract tests. The fake Cargo and shell fixtures never leave a tempdir."""

import hashlib
import io
import os
from pathlib import Path
import subprocess
import sys
import tarfile
import tempfile
import unittest
from unittest.mock import patch

import package_linux as pkg


CLI = """#!/bin/sh
set -eu
[ "$PWD" = "$HOME" ] && [ "$XDG_DATA_HOME" = "$HOME" ] || exit 1
[ "$ARTHA_DB" = "$PWD/test.sqlite3" ] || exit 1
case "$*" in
    "--demo --json quote NSE:ALPHA")
        echo '{"synthetic_demo":true,"data":{"bar":{"instrument":"NSE:ALPHA"},"sources":["Synthetic demo"]}}' ;;
    "--json lab check "*)
        test -s "$4"
        test "$(basename "$4")" = strategy-demo.json
        echo '{"data":{"id":"demo-swing"}}' ;;
    "--demo --json lab walk-forward BSE:900001 --plugin "*)
        test -s "$7"
        test "$(basename "$7")" = walk-forward.json
        echo '{"synthetic_demo":true,"data":{"folds":[{},{"validation_result":{"ending_equity_paise":993606,"ending_shares":34,"trades":[{}],"pending_side":"sell"}}]}}' ;;
    "--json import prices.csv")
        test -f prices.csv
        if test -f "$ARTHA_DB"; then
            echo '{"data":{"duplicates":1}}'
        else
            : > "$ARTHA_DB"
            echo '{"data":{"inserted":1}}'
        fi ;;
    "--json quote NSE:EXAMPLE")
        test -f "$ARTHA_DB"
        echo '{"data":{"bar":{"close_paise":10432},"sources":["fixture"]}}' ;;
    *) exit 1 ;;
esac
"""

DESKTOP = """#!/bin/sh
test "$*" = "--help" || exit 1
echo 'artha-desktop [--db PATH] [--demo]'
"""


class Candidate(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="artha package ")
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.out = self.root / "out"
        self.executable("artha", CLI)
        self.executable("artha-desktop", DESKTOP)
        self.executable("cargo", f"""#!{sys.executable}
import json, sys
from pathlib import Path
assert sys.argv[1] == 'build'
assert {{'--locked', '--release', '--bins', 'artha', 'artha-desktop'}} <= set(sys.argv)
assert '--all-features' not in sys.argv
print(json.dumps({{'reason': 'build-script-executed'}}))
for name in ['artha-desktop', 'unrelated', 'artha']:
    print(json.dumps({{'reason':'compiler-artifact', 'target':{{'kind':['bin'], 'name':name}},
                      'executable':str(Path(__file__).parent / name)}}))
""")
        self.enterContext(patch.dict(os.environ, {
            "PATH": str(self.root) + os.pathsep + os.defpath,
            "ARTHA_DB": str(self.root / "outside.sqlite3"),
        }))

    def executable(self, name, code):
        path = self.root / name
        path.write_text(code)
        path.chmod(0o700)

    def run_fixture(self, out):
        # Only substitute ELF detection. Execute all smoke commands as subprocesses.
        with patch.object(pkg, "check_binary"):
            pkg.package(out)

    def test_repeatable_archive_and_checksums(self):
        self.run_fixture(self.out)
        self.assertEqual({p.name for p in self.out.iterdir()}, {pkg.ARCHIVE, pkg.SUMS})
        archive = self.out / pkg.ARCHIVE
        outer = hashlib.sha256(archive.read_bytes()).hexdigest()
        self.assertEqual((self.out / pkg.SUMS).read_text(), f"{outer}  {pkg.ARCHIVE}\n")
        with tarfile.open(archive) as tar:
            self.assertEqual(tar.getnames(), [
                "bin/artha", "bin/artha-desktop",
                "examples/strategy-demo.json", "examples/walk-forward.json", pkg.SUMS,
            ])
            inner = ""
            for item in tar:
                self.assertEqual((item.uid, item.gid, item.mtime), (0, 0, 0))
                self.assertEqual((item.uname, item.gname), ("", ""))
                self.assertEqual(item.mode, 0o755 if item.name.startswith("bin/") else 0o644)
                if item.name != pkg.SUMS:
                    contents = tar.extractfile(item).read()
                    digest = hashlib.sha256(contents).hexdigest()
                    inner += f"{digest}  {item.name}\n"
                    if item.name.startswith("examples/"):
                        self.assertEqual(contents, (
                            pkg.ROOT / "crates" / "cli" / "fixtures" / Path(item.name).name
                        ).read_bytes())
            self.assertEqual(tar.extractfile(pkg.SUMS).read().decode(), inner)
        self.assertFalse((self.root / "outside.sqlite3").exists())
        os.utime(self.root / "artha", (100, 200))
        (self.root / "artha-desktop").chmod(0o755)
        second = self.root / "repeat"
        self.run_fixture(second)
        self.assertEqual(archive.read_bytes(), (second / pkg.ARCHIVE).read_bytes())

    def test_existing_directory_file_and_dangling_link_refused_before_build(self):
        self.out.mkdir()
        original = self.out / pkg.SUMS
        original.write_bytes(b"original")
        link = self.root / "link"
        link.symlink_to(self.root / "absent")
        with patch.object(pkg, "build") as build:
            for existing in (self.out, original, link):
                with self.assertRaises(FileExistsError):
                    pkg.package(existing)
            build.assert_not_called()
        self.assertEqual(original.read_bytes(), b"original")
        self.assertTrue(link.is_symlink())

    def test_native_only(self):
        pkg.check_binary(Path(sys.executable).resolve())
        with self.assertRaisesRegex(ValueError, "x86-64"):
            pkg.package(self.out)
        self.assertFalse(self.out.exists())
        link = self.root / "linked"
        link.symlink_to(sys.executable)
        with self.assertRaisesRegex(ValueError, "regular executable"):
            pkg.check_binary(link)

    def test_missing_artifact_even_if_stale_file_exists(self):
        self.executable("cargo", "#!/bin/sh\nexit 0\n")
        with self.assertRaisesRegex(ValueError, "both Artha binaries"):
            pkg.package(self.out)
        self.assertFalse(self.out.exists())

    def test_cross_build_not_started(self):
        with patch.object(pkg.platform, "machine", return_value="aarch64"):
            with self.assertRaisesRegex(ValueError, "native Linux x86_64"):
                pkg.package(self.out)
        self.assertFalse(self.out.exists())

    def test_smoke_failures_leave_no_candidate(self):
        for bad in (
            CLI.replace("993606", "993607"),
            CLI.replace("10432", "10433"),
            CLI.replace('"synthetic_demo":true', '"synthetic_demo":false'),
            CLI.replace("case ", ': > "$ARTHA_DB"\ncase '),
            "#!/bin/sh\nexit 1\n",
        ):
            self.executable("artha", bad)
            with self.assertRaises((ValueError, subprocess.CalledProcessError)):
                self.run_fixture(self.out)
            self.assertFalse(self.out.exists())

    def test_unexpected_desktop_help(self):
        self.executable("artha-desktop", DESKTOP.replace("--demo", ""))
        with self.assertRaisesRegex(ValueError, "desktop help"):
            self.run_fixture(self.out)
        self.assertFalse(self.out.exists())

    def test_example_files_must_be_small_and_regular(self):
        source = self.root / "simulated-source"
        fixtures = source / "crates" / "cli" / "fixtures"
        fixtures.mkdir(parents=True)
        for name in pkg.EXAMPLES:
            (fixtures / name).write_bytes((pkg.ROOT / "crates" / "cli" / "fixtures" / name).read_bytes())
        candidate = fixtures / "walk-forward.json"
        with patch.object(pkg, "ROOT", source):
            candidate.write_bytes(b"x" * (pkg.MAX_EXAMPLE_BYTES + 1))
            with self.assertRaisesRegex(ValueError, "invalid bundled example"):
                self.run_fixture(self.out)
            self.assertFalse(self.out.exists())
            candidate.unlink()
            candidate.symlink_to(fixtures / "strategy-demo.json")
            with self.assertRaisesRegex(ValueError, "invalid bundled example"):
                self.run_fixture(self.out)
            self.assertFalse(self.out.exists())
            # Reject directory redirects too, even for a correctly named file.
            candidate.unlink()
            candidate.write_bytes(b"{}")
            elsewhere = self.root / "redirect-target"
            fixtures.rename(elsewhere)
            fixtures.symlink_to(elsewhere, target_is_directory=True)
            with self.assertRaisesRegex(ValueError, "invalid bundled example"):
                self.run_fixture(self.out)
            self.assertFalse(self.out.exists())

    def test_archive_with_extra_path_is_rejected_before_smoke(self):
        archive = self.root / "wrong.tar.gz"
        with tarfile.open(archive, "w:gz") as tar:
            info = tarfile.TarInfo("../outside")
            info.size = 1
            tar.addfile(info, io.BytesIO(b"!"))
        with self.assertRaisesRegex(ValueError, "unexpected archive entry"):
            pkg.verify(archive, self.root)

    def test_wrong_archive_checksum_is_rejected_before_smoke(self):
        with patch.object(pkg, "manifest", side_effect=[b"tampered", b"actual"]):
            with self.assertRaisesRegex(ValueError, "archive checksum mismatch"):
                self.run_fixture(self.out)
        self.assertFalse(self.out.exists())

    def test_truncated_gzip_rejected_before_smoke(self):
        self.run_fixture(self.out)
        archive = self.out / pkg.ARCHIVE
        archive.write_bytes(archive.read_bytes()[:-8])
        with tempfile.TemporaryDirectory(dir=self.root) as scratch:
            with self.assertRaises(EOFError):
                pkg.verify(archive, Path(scratch))
