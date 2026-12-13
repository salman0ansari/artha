# Linux candidate checklist

This is an opt-in local build for **Linux x86_64**. It produces an unsigned
archive of the CLI and native GPUI desktop. It does not install anything, tag a
commit, upload files or declare a release. Use a trusted, clean checkout and
synthetic data for every check below.

## 1. Check the source and tools

Use the Rust toolchain in [rust-toolchain.toml](../rust-toolchain.toml), Python
3.11+ (standard library), POSIX sh and awk, GNU tar, gzip and coreutils. On
Ubuntu 24.04, install the [Linux CI](../.github/workflows/ci.yml) build dependencies:

```sh
sudo apt-get update
sudo apt-get install -y build-essential pkg-config libfontconfig1-dev libfreetype6-dev \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan-dev
```

Run the format, test and Clippy jobs in CI against the exact commit being
tested. From the repository root, run the packaging tests:

```sh
python3 -B -m unittest discover -s scripts -p 'test_*.py' -v
```

Those tests use disposable command fixtures. They do not build Rust or verify
that a GPUI window renders. Allow several GiB for a fresh release build.

## 2. Build, verify and compare

Choose a **new directory** under a trusted parent on a filesystem allowing
execution and hard links. Existing files, directories and dangling symlinks
are refused. Do not run as root. Cargo can fetch missing dependencies. For a
cached build, install the pinned toolchain and fetch locked dependencies first,
then set `CARGO_NET_OFFLINE=true`.

```sh
python3 -B scripts/package_linux.py "$HOME/artha-candidate"
(cd "$HOME/artha-candidate" && sha256sum --check --strict SHA256SUMS)
```

The script builds both binaries in one locked Cargo release invocation with
default features. There is no market data download or credential requirement.
It reads Cargo's reported executable paths, checks the native architecture and
packages only the two executables, the two bundled synthetic JSON recipes
under `examples/`, and their `SHA256SUMS`. No prices or real history are included.
It then checks the archived files and runs them with a private temporary home:

- desktop `--help` loads without opening a display;
- CLI `--demo --json quote NSE:ALPHA` reports a synthetic source without
  creating a workspace;
- the archived recipe copies validate and replay the audited synthetic equity fold
  with one fill, 34 marked shares, and an unexecuted sell;
- an invented CSV imports once, counts as a duplicate on reimport and returns
  the expected source and close of 10,432 paise after reopening SQLite.

Use only a successful run with both `artha-linux-x86_64.tar.gz` and its outer
`SHA256SUMS`. To check repeatability, rebuild into a different new directory:

```sh
python3 -B scripts/package_linux.py "$HOME/artha-repeat"
cmp "$HOME/artha-candidate/artha-linux-x86_64.tar.gz" "$HOME/artha-repeat/artha-linux-x86_64.tar.gz"
```

Archive order, permissions, ownership, timestamps and gzip filename are fixed.
Expect the same bytes for identical binaries and the same Python/zlib versions.
This does not guarantee identical Rust binaries across machines, build paths,
toolchains or system libraries. Record the commit, tool versions, OS and hashes
when comparing clean builds. Checksums detect corruption, not authorship.

## 3. Install privately

Use the trusted candidate you just built. Extract into a **fresh** directory;
keep the previous installation intact for rollback. The subshell stops on any
failure. No system directories or shell profiles change.

```sh
(
  set -eu
  cd "$HOME/artha-candidate"
  sha256sum --check --strict SHA256SUMS
  prefix="$HOME/.local/opt/artha-linux-x86_64"
  mkdir -p "$HOME/.local/opt"
  mkdir -m 700 "$prefix"
  tar --extract --gzip --keep-old-files --no-same-owner \
    --file artha-linux-x86_64.tar.gz --directory "$prefix"
  cd "$prefix"
  sha256sum --check --strict SHA256SUMS
  ./bin/artha --demo quote NSE:ALPHA
  ./bin/artha --demo lab walk-forward BSE:900001 \
    --plugin examples/walk-forward.json --through 2025-04-03 \
    --train 44 --validation 10 --step 10
  ./bin/artha-desktop --help
)
```

The desktop still needs compatible shared libraries, fonts, a working graphics
driver and a display. A successful help command alone does not test rendering.

## 4. Record the remaining checks

On a clean test machine, run the installed binaries without the source tree.
Keep results per environment: commit, hash, OS, graphics driver, display
protocol, pass/fail and open issues. Omit personal paths, credentials and
workspace contents.

- [ ] Test X11 and Wayland separately. Start
  `"$HOME/.local/opt/artha-linux-x86_64/bin/artha-desktop" --demo` in a
  disposable account. Check the demo label, prices, sources, charts, resizing,
  high DPI and recovery after a cancelled file picker in local mode.
- [ ] Use only the keyboard to search, select instruments, inspect the chart,
  navigate watchlists and close the window. Check visible focus, contrast,
  error text, non-colour cues and accessible names with a screen reader.
- [ ] Repeat the [isolated import](local-workspace.md) using the installed CLI.
  Open that same disposable database in the desktop with `--db PATH`. Verify
  persistence after restart, duplicate handling and rollback on conflicting
  data. Check supported prior schemas and rejection of unknown schemas on
  disposable copies. Close all clients and back up the database and associated
  files before trying any upgrade.
- [ ] Compare cold start, peak memory, import time and search responsiveness
  against the previous build using the same machine and synthetic dataset.
  Record row counts and timings. Investigate regressions before sign-off.
- [ ] Verify install, uninstall and rollback. Review dependency licences,
  required notices, embedded build paths, signatures and provenance before
  considering redistribution.

Other Linux architectures, macOS and Windows need separate native builds,
packaging, runtime and accessibility checks. This procedure supplies no
binaries or compatibility claims for those targets.

## Verification coverage

Synthetic Linux X11/Xvfb smoke covered the native chart, research, portfolio, and report paths. Independent native Wayland smoke with a private headless compositor and software Vulkan confirmed keyboard navigation, a compact resize, the separate book viewers, and a dated report at 1× and 2× scale. A repeat export did not overwrite the first report, and demo runs did not create workspace or ledger files. These were native development builds, not hardware-driver coverage, and do not verify a graphical desktop portal or screen-reader behavior.

## 5. Uninstall or roll back

Close Artha. A truncated checksum list can still pass a strict check. First
require all four installed paths exactly once, without extra entries or
symlinks. If verification fails, inspect the directory instead of deleting it.
Reopen the previous installation with a compatible workspace copy for rollback.

```sh
(
  set -eu
  prefix="$HOME/.local/opt/artha-linux-x86_64"
  test ! -L "$prefix"
  cd "$prefix"
  test ! -L bin
  test ! -L examples
  set -- bin/artha bin/artha-desktop examples/strategy-demo.json examples/walk-forward.json
  for file in "$@" SHA256SUMS; do
    test ! -L "$file"
    test -f "$file"
  done
  LC_ALL=C awk '
    BEGIN {
      count = ARGC - 1
      for (i = 1; i <= count; i++) required[ARGV[i]] = 1
      ARGC = 1  # Read only the manifest on stdin.
    }
    length($1) != 64 || $1 !~ /^[0-9a-f]+$/ ||
      !($2 in required) || $0 != $1 "  " $2 { exit 1 }
    { delete required[$2] }
    END { if (NR != count) exit 1 }
  ' "$@" < SHA256SUMS || {
    echo "Invalid or incomplete SHA256SUMS. Nothing removed." >&2
    exit 1
  }
  sha256sum --check --strict SHA256SUMS
  rm -- "$@" SHA256SUMS
  rmdir bin examples
  cd ..
  rmdir artha-linux-x86_64
)
```

If a directory contains other files, `rmdir` stops without removing them.
Inspect the remaining files rather than forcing removal.

These commands leave local databases, ledgers, exports, backups and candidate
archives alone. See [workspace locations](local-workspace.md) before moving data.
