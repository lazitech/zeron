# Zeron development environment (Linux)

The personal desktop is the zgx app (`apps/zgx`, a separate Cargo workspace)
plus the root workspace's `zeron-engine`. Rust follows `rust-toolchain.toml`.
Setup installs rustup, rustfmt, Clippy and the pinned zgx CLI for Luau tests.
Cargo downloads and Rust stay under `zeron-dev`; the CLI stays in
`~/.local/share/zgx-cli/bin/zgx` (`ZGX_CLI_ROOT` overrides that root).

## Create the environment

```sh
./scripts/setup-conda-dev.sh
source "$HOME/miniconda3/etc/profile.d/conda.sh"
conda activate zeron-dev
```

For a different Conda installation, source its `<base>/etc/profile.d/conda.sh`.
Set `CONDA_EXE` to its executable if Conda is not on PATH.

## Linux system libraries

zgx and its Linux browser helper need Ubuntu headers and runtime libraries.
This includes `.github/workflows/zgx-tests.yml`'s packages, plus OpenSSL and
packaging tools:

```sh
sudo apt-get install \
  build-essential pkg-config cmake rsync binutils python3 tar gzip \
  libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
  libx11-dev libxcb1-dev libx11-xcb-dev \
  libfontconfig1-dev libfreetype-dev libasound2-dev \
  libvulkan-dev libwebkit2gtk-4.1-dev libjson-glib-dev libssl-dev \
  mesa-vulkan-drivers mold
```

Python 3.11 or newer is required by the personal scripts (`tomllib`). Conda
supplies `cmake` and `ninja`. Use Ubuntu's `/usr/bin/pkg-config`: Conda's can
rewrite system include paths and miss GLib headers. The compiler and desktop
libraries come from Ubuntu to keep their runtime ABI compatible. Setup adds
Ubuntu's multiarch pkg-config directories to this environment. The personal
builder also puts `/home/lazic/.local/share/codex-flow-shims/zeron` on PATH
(its `pkg-config` symlink points to `/usr/bin/pkg-config`) and sets
`PKG_CONFIG=/usr/bin/pkg-config` explicitly.

The desktop dictation dependency also needs OpenSSL development files. If
administrator access is unavailable, extract Ubuntu's `libssl-dev` package
inside the Conda prefix and link its library names to Ubuntu's installed
OpenSSL runtime. Use development headers from the same OpenSSL version as
the installed `libssl3t64` package:

```sh
mkdir -p "$CONDA_PREFIX/share/ubuntu-openssl"
cd "$CONDA_PREFIX/share/ubuntu-openssl"
apt download libssl-dev
dpkg-deb -x libssl-dev_*.deb .
triplet="$(gcc -dumpmachine)"
ln -s "../$triplet/openssl/opensslconf.h" usr/include/openssl/opensslconf.h
ln -s "../$triplet/openssl/configuration.h" usr/include/openssl/configuration.h
ln -s "/usr/lib/$triplet/libssl.so.3" "usr/lib/$triplet/libssl.so.3"
ln -s "/usr/lib/$triplet/libcrypto.so.3" "usr/lib/$triplet/libcrypto.so.3"
conda env config vars set --name zeron-dev \
  "OPENSSL_INCLUDE_DIR=$CONDA_PREFIX/share/ubuntu-openssl/usr/include" \
  "OPENSSL_LIB_DIR=$CONDA_PREFIX/share/ubuntu-openssl/usr/lib/$triplet" \
  OPENSSL_STATIC=0
conda deactivate
conda activate zeron-dev
```

Return to the repository before building. This keeps the resulting application
on Ubuntu's OpenSSL runtime libraries.

## Development builds and UI tests

From the repository root, with the environment active:

```sh
export PATH=/home/lazic/.local/share/codex-flow-shims/zeron:$PATH
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=8 LUAU_CXXFLAGS=-DNDEBUG
unset CARGO_TARGET_DIR
cargo build --locked -p zeron --bin zeron-engine -j 8
(cd apps/zgx && cargo build --locked -j 8)
(cd apps/zgx && LANG=en_US.UTF-8 LC_ALL=en_US.UTF-8 LANGUAGE=en \
  ~/.local/share/zgx-cli/bin/zgx test ui "personal settings search")
```

Run Cargo and UI tests sequentially, with at most eight build jobs. Each
worktree keeps its own two target directories. Luau UI tests need
`LANG=en_US.UTF-8 LANGUAGE=en` (also set `LC_ALL=en_US.UTF-8`); otherwise this
machine's Chinese locale changes labels matched by tests. See
`apps/zgx/README.md` for running development builds against staging.

Bootstrap fetches the CLI using `scripts/ci/fetch-zgx-cli.sh`, with the rev in
`apps/zgx/Cargo.toml` and `ZGX_CLI_ROOT=~/.local/share/zgx-cli` by default.
Use `./scripts/bootstrap-conda-rust.sh --skip-zgx-cli` to restore Rust without
fetching the CLI when it is already provisioned. Setup accepts the same flag.
Restoring Rust and downloads normally needs network.

## Build, verify and optionally install the personal release

```sh
./scripts/build-zgx-personal.sh
# Install when ready; omit --link-launcher to keep the existing launcher.
./scripts/build-zgx-personal.sh --install --link-launcher
# Or choose another installation root:
./scripts/build-zgx-personal.sh --install /path/to/zeron-app
```

The builder activates `zeron-dev`, builds the release engine with
`LUAU_CXXFLAGS=-DNDEBUG`, then calls upstream `scripts/package-linux.sh` with
`ZGX_VERSION` equal to the root workspace version and `ZGX_ENGINE` pointing at
that engine. Upstream builds zgx with `--features beta`: this release targets
production (`~/.zeron`, port 27654) when subsequently launched. The builder
only invokes `--version`, never starts the app/engine normally, and never
reads or modifies `~/.zeron`. Debug builds keep their staging defaults.

Upstream removes its stage after archiving; the personal builder safely
restores it under `target/package/zeron-<version>-linux-<arch>/`. It verifies
both executable versions, the zgx marker, manifest inventories and SHA-256
hashes for UI and built-in plugins, plus the icon and desktop entry.

`--install [DIR]` copies and verifies the complete stage as `DIR/<version>/`
(default `~/.local/share/zeron-app`), then atomically updates `DIR/current`.
Previous version directories stay intact. Reinstalling an identical version
reuses it; a different build with the same version is refused to preserve
rollback, so use another install root for that build. Only `--link-launcher`
updates `~/.local/bin/zeron` to `DIR/current/zeron`; it requires `--install`
and refuses a regular file at the launcher path. An existing desktop entry
that executes that launcher follows it. The script prints each link change;
it does not register a desktop entry or invoke upstream's self-updating
`install.sh`. Keep installs outside either workspace's target tree.

Earlier measurements on this machine: the zgx debug target was about
**4.8 GiB**, the engine build about **1 minute**, and the zgx debug build about
**3.5 minutes**. These are observations, not guarantees. Release timing and
size have not yet been measured for this script; each successful run prints
engine/build-and-package seconds and `du` sizes for both targets and the
retained stage. Record these before cleanup. A release can need substantially
more temporary disk space than its installed package.

## Rollback

Switch a version without rebuilding (replace the example version):

```sh
app_root="$HOME/.local/share/zeron-app"
ln -s 0.3.31 "$app_root/.current-rollback"
mv -Tf "$app_root/.current-rollback" "$app_root/current"
"$app_root/current/zeron" --version
```

Before the first zgx installation/cleanup, preserve the old GPUI executable
outside **both** target directories: for example, copy the old checkout's
`target/debug/zeron` to `~/.local/share/zeron-gpui/zeron` and check its version.
Record the old launcher target (`readlink ~/.local/bin/zeron`) first. To
return to that saved executable:

```sh
ln -s "$HOME/.local/share/zeron-gpui/zeron" "$HOME/.local/bin/.zeron-rollback"
mv -Tf "$HOME/.local/bin/.zeron-rollback" "$HOME/.local/bin/zeron"
zeron --version
```

These links change the next launch; exit/relaunch your own app when ready.
Binary rollback does not undo data/schema changes from an app already run.

## Reclaim space after a verified build

Finish all builds and tests before previewing and running cleanup:

```sh
python3 scripts/test-build-zgx-personal.py
python3 scripts/test-cleanup-after-build.py
./scripts/cleanup-after-build.py --dry-run
./scripts/cleanup-after-build.py
```

Cleanup preserves the installed package selected by
`~/.local/share/zeron-app/current`, including UI, built-in plugins, manifest
and assets. Without an install, it preserves this checkout's staged package
for the current workspace version and architecture. For a custom install use
`--install-dir /path/to/zeron-app` on both preview and cleanup. A broken or
invalid installation is an error, not permission to erase it.

Cleanup removes DWARF debug symbols from the kept app **and engine**, then
removes intermediates in **both** `target/` and `apps/zgx/target/`, including
old debug/GPUI binaries and redundant package tarballs. Target directories and
Cargo lock inodes remain; the stage remains only when it is the retained
app. Previous installed versions stay intact for rollback. Launch directly
with `zeron` when linked, or the retained stage's `zeron` executable. zgx
needs its adjacent engine, UI and plugins. Never use `cargo clean` here.

By default cleanup also removes Cargo registry/git downloads (including the
zgx framework checkout) and Conda's Rust toolchains. It keeps Conda, Rustup's
entry point, native build dependencies and the separately installed zgx CLI.
It never touches Zeron's sessions, settings, statistics, or the system Cargo
cache. `--keep-rust` keeps downloads and toolchains; `--keep-debug-symbols`
keeps executable debugging information. Use `--dev-prefix /path/to/envs/zeron-dev`
for another environment location.

The script requires Python and binutils (`strip`). It validates versions,
manifest hashes and runtime libraries before removal and the kept package
afterward. It refuses active Cargo locks in either workspace or the Conda
cache, and refuses Rust running in zeron-dev even with `--keep-rust`. Symlink
cleanup roots/ancestors are refused; symlinks among disposable files are
unlinked without following them. `--dry-run` changes no files. Cleanup reports
freed bytes in GiB and both remaining targets' combined size. A running app
may retain its old binary's disk space until you restart your own app.

Before the next build, restore Rust in the same environment:

```sh
source "$HOME/miniconda3/etc/profile.d/conda.sh"
conda activate zeron-dev
./scripts/bootstrap-conda-rust.sh
./scripts/build-zgx-personal.sh
```

This downloads dependencies again and rebuilds both workspaces. Do not run
cleanup on a debug-only build: prepare a verified package or install first.
