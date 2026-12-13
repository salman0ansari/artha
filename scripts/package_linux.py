"""Build and smoke-test a local Artha Linux candidate. Does not publish anything."""

import argparse
from contextlib import suppress
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tarfile
import tempfile

ROOT = Path(__file__).resolve().parents[1]
BINS = ("artha", "artha-desktop")
EXAMPLES = ("strategy-demo.json", "walk-forward.json")
MAX_EXAMPLE_BYTES = 32 * 1024
ARCHIVE = "artha-linux-x86_64.tar.gz"
SUMS = "SHA256SUMS"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def build():
    # Cargo knows the target directory, including config and environment overrides.
    result = subprocess.run(
        [
            "cargo", "build", "--locked", "--release", "--bins",
            "-p", "artha", "-p", "artha-desktop", "--message-format=json-render-diagnostics",
        ],
        cwd=ROOT,
        stdout=subprocess.PIPE,
        check=True,
    )
    paths = {}
    for line in result.stdout.splitlines():
        item = json.loads(line)
        if item["reason"] != "compiler-artifact" or not item.get("executable"):
            continue
        target = item["target"]
        name = target["name"]
        if target["kind"] == ["bin"] and name in BINS:
            require(name not in paths, f"ambiguous Cargo artifact: {name}")
            paths[name] = Path(item["executable"])
    require(set(paths) == set(BINS), "Cargo did not report both Artha binaries")
    return paths


def check_binary(path):
    require(
        path.is_file() and not path.is_symlink() and os.access(path, os.X_OK),
        f"expected a regular executable: {path}",
    )
    with path.open("rb") as src:
        header = src.read(20)
    # ELF64 little-endian, EM_X86_64. Prevent mislabelling a cross-build.
    require(
        header[:6] == b"\x7fELF\x02\x01" and header[18:20] == b"\x3e\x00",
        f"not an x86-64 Linux executable: {path}",
    )


def checksum(path, label):
    with path.open("rb") as src:
        digest = hashlib.file_digest(src, "sha256").hexdigest()
    return f"{digest}  {label}\n".encode("ascii")


def items(paths, examples):
    """Only these two executables and two bundled synthetic recipe grids."""
    return [(f"bin/{name}", paths[name], 0o755) for name in BINS] + [
        (f"examples/{name}", examples[name], 0o644) for name in EXAMPLES
    ]


def manifest(paths, examples):
    return b"".join(checksum(path, name) for name, path, _mode in items(paths, examples))


def pack(archive, paths):
    examples = {name: ROOT / "crates" / "cli" / "fixtures" / name for name in EXAMPLES}
    for path in paths.values():
        check_binary(path)
    for name, path in examples.items():
        require(
            path.is_file() and path.resolve(strict=True) == path.absolute()
            and 0 < path.stat().st_size <= MAX_EXAMPLE_BYTES,
            f"invalid bundled example: {name}",
        )
    # TarInfo defaults to zero uid/gid/mtime and empty owner/group names.
    with (
        archive.open("xb") as raw,
        gzip.GzipFile(filename="", fileobj=raw, mode="wb", mtime=0, compresslevel=6) as gz,
        tarfile.open(fileobj=gz, mode="w|", format=tarfile.USTAR_FORMAT) as tar,
    ):
        for name, path, mode in items(paths, examples):
            info = tarfile.TarInfo(name)
            info.size, info.mode = path.stat().st_size, mode
            with path.open("rb") as src:
                tar.addfile(info, src)
        sums = manifest(paths, examples)
        info = tarfile.TarInfo(SUMS)
        info.size, info.mode = len(sums), 0o644
        tar.addfile(info, io.BytesIO(sums))


def smoke(paths, examples, work):
    work.mkdir()
    env = {
        "PATH": os.defpath,
        "HOME": str(work),
        "XDG_DATA_HOME": str(work),
        "TMPDIR": str(work),
        "ARTHA_DB": str(work / "test.sqlite3"),
    }

    def run(name, *args):
        return subprocess.run(
            [paths[name], *args],
            env=env,
            cwd=work,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            timeout=30,
            check=True,
        ).stdout

    def query(*args):
        return json.loads(run("artha", "--json", *args))["data"]

    help_text = run("artha-desktop", "--help")
    require(
        all(k in help_text for k in (b"artha-desktop", b"--demo", b"--db")),
        "unexpected desktop help",
    )
    demo = json.loads(run("artha", "--demo", "--json", "quote", "NSE:ALPHA"))
    require(
        demo["synthetic_demo"] is True
        and demo["data"]["bar"]["instrument"] == "NSE:ALPHA"
        and demo["data"]["sources"] == ["Synthetic demo"],
        "incorrect demo quote",
    )
    recipe = query("lab", "check", examples["strategy-demo.json"])
    require(recipe["id"] == "demo-swing", "invalid archived strategy recipe")
    walk = json.loads(run(
        "artha", "--demo", "--json", "lab", "walk-forward", "BSE:900001",
        "--plugin", examples["walk-forward.json"], "--through", "2025-04-03",
        "--train", "44", "--validation", "10", "--step", "10",
    ))
    require(walk["synthetic_demo"] is True and len(walk["data"]["folds"]) == 2,
            "archived walk-forward example did not return two synthetic holdouts")
    end = walk["data"]["folds"][1]["validation_result"]
    require(
        end["ending_equity_paise"] == 993606 and end["ending_shares"] == 34
        and len(end["trades"]) == 1 and end["pending_side"] == "sell",
        "archived walk-forward replay differs from the audited demo",
    )
    require(not any(work.iterdir()), "desktop help or demo wrote to the workspace")

    (work / "prices.csv").write_text(
        "instrument,date,open,high,low,close,volume,source\n"
        "NSE:EXAMPLE,2025-01-02,102.24,105,101.50,104.32,25000,fixture\n",
        encoding="ascii",
    )
    require(query("import", "prices.csv")["inserted"] == 1, "import failed")
    require(query("import", "prices.csv")["duplicates"] == 1, "reimport not idempotent")
    quote = query("quote", "NSE:EXAMPLE")
    require(
        quote["bar"]["close_paise"] == 10432 and quote["sources"] == ["fixture"],
        "incorrect price or provenance after reopening",
    )


def verify(archive, scratch):
    # Exercise the *archived* bytes. Never extract arbitrary member paths or links.
    paths = {name: scratch / name for name in BINS}
    (scratch / "examples").mkdir()
    examples = {name: scratch / "examples" / name for name in EXAMPLES}
    expected = {name: (path, mode) for name, path, mode in items(paths, examples)}
    expected[SUMS] = (scratch / "installed-sums", 0o644)
    with gzip.open(archive, "rb") as gz, tarfile.open(fileobj=gz, mode="r:") as tar:
        for member in tar:
            require(member.name in expected and member.isfile(), "unexpected archive entry")
            path, mode = expected.pop(member.name)
            if member.name.startswith("examples/"):
                require(0 < member.size <= MAX_EXAMPLE_BYTES, "invalid archived example size")
            require(member.mode == mode, f"wrong permissions: {member.name}")
            with tar.extractfile(member) as src, path.open("xb") as dst:
                shutil.copyfileobj(src, dst)
            path.chmod(mode)
        # Tar stops at its end marker. Read through gzip's CRC and size trailer too.
        while gz.read(65536):
            pass
    require(not expected, "incomplete archive")
    require(
        (scratch / "installed-sums").read_bytes() == manifest(paths, examples),
        "archive checksum mismatch",
    )
    smoke(paths, examples, scratch / "smoke")


def package(destination):
    require(
        sys.platform == "linux" and platform.machine() == "x86_64",
        "only native Linux x86_64 builds are supported",
    )
    destination = destination.absolute()
    destination.mkdir(mode=0o700)  # Reserve exclusively, even before calling Cargo.
    try:
        with tempfile.TemporaryDirectory(dir=destination) as tmp:
            stage = Path(tmp)
            archive = stage / ARCHIVE
            pack(archive, build())
            verify(archive, stage)
            (stage / SUMS).write_bytes(checksum(archive, ARCHIVE))
            # Publish only verified output locally. link() cannot replace existing files.
            for name in (ARCHIVE, SUMS):
                os.link(stage / name, destination / name)
    except BaseException:
        with suppress(OSError):  # Only remove an empty reservation, never caller files.
            destination.rmdir()
        raise


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path, help="new directory in an existing parent")
    args = parser.parse_args()
    try:
        package(args.destination)
    except (OSError, EOFError, subprocess.SubprocessError, tarfile.TarError, ValueError, KeyError) as e:
        parser.error(str(e))
    print(f"Verified {args.destination / ARCHIVE} and wrote {SUMS}. GUI checks still required.")
