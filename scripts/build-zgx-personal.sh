#!/usr/bin/env bash
# Build and retain the production zgx package. Installation is always explicit.
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/build-zgx-personal.sh [--install [DIR]] [--link-launcher]

Build the release engine and zgx app in zeron-dev, then verify and retain the
package in target/package/. No app is started and ~/.zeron is never touched.
  --install [DIR]  Copy to DIR/<version>, update DIR/current; keep prior versions.
                   Default DIR: ~/.local/share/zeron-app
  --link-launcher  With --install only, repoint ~/.local/bin/zeron to current.
                   Existing desktop entries using that launcher follow it.
EOF
}

install_requested=0
install_dir="$HOME/.local/share/zeron-app"
link_launcher=0
while (($#)); do
  case "$1" in
    --install)
      install_requested=1
      if (($# > 1)) && [[ "$2" != --* ]]; then install_dir="$2"; shift; fi
      ;;
    --link-launcher) link_launcher=1 ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; exit 2 ;;
  esac
  shift
done
if ((link_launcher && !install_requested)); then
  echo '--link-launcher requires --install.' >&2
  exit 2
fi

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$repo_root"
if [[ "${CONDA_DEFAULT_ENV:-}" != zeron-dev || "${CONDA_PREFIX:-}" != */envs/zeron-dev ]]; then
  source /home/lazic/miniconda3/etc/profile.d/conda.sh
  conda activate zeron-dev
fi
export CARGO_HOME="$CONDA_PREFIX" RUSTUP_HOME="$CONDA_PREFIX/share/rustup"
export PATH="/home/lazic/.local/share/codex-flow-shims/zeron:$CONDA_PREFIX/bin:$PATH"
export PKG_CONFIG=/usr/bin/pkg-config LUAU_CXXFLAGS=-DNDEBUG CARGO_INCREMENTAL=0
# Each workspace retains its own target; never share another worktree's cache.
unset CARGO_TARGET_DIR
jobs="${CARGO_BUILD_JOBS:-8}"
[[ "$jobs" =~ ^[1-8]$ ]] || jobs=8
export CARGO_BUILD_JOBS="$jobs"
[[ "$(command -v cargo)" == "$CONDA_PREFIX/bin/cargo" ]] || { echo 'Cargo must come from zeron-dev.' >&2; exit 1; }
[[ "$(command -v rustc)" == "$CONDA_PREFIX/bin/rustc" ]] || { echo 'Rust must come from zeron-dev.' >&2; exit 1; }
[[ -d "$RUSTUP_HOME/toolchains" ]] || { echo 'Restore Rust with ./scripts/bootstrap-conda-rust.sh first.' >&2; exit 1; }
cargo --version
rustc --version
version="$(python3 -c 'import pathlib, tomllib; print(tomllib.loads(pathlib.Path("Cargo.toml").read_text())["workspace"]["package"]["version"])')"
stage="$repo_root/target/package/zeron-$version-linux-$(uname -m)"
# Upstream packaging replaces this stage and archive. Do not follow a user link.
python3 - "$stage" "$repo_root/apps/zgx/target" "$repo_root/target/release/zeron-engine" <<'PY'
import importlib.util, pathlib, sys
spec = importlib.util.spec_from_file_location("package", "scripts/zgx-personal-package.py")
package = importlib.util.module_from_spec(spec)
spec.loader.exec_module(package)
for argument in sys.argv[1:]:
    package.regular_path(pathlib.Path(argument))
package.regular_path(pathlib.Path(sys.argv[1] + ".tar.gz"))
PY

SECONDS=0
cargo build --release --locked -p zeron --bin zeron-engine -j "$jobs"
engine_seconds="$SECONDS"
ZGX_VERSION="$version" ZGX_ENGINE="$repo_root/target/release/zeron-engine" PROFILE=release \
  bash scripts/package-linux.sh
package_seconds="$((SECONDS - engine_seconds))"
# package-linux.sh leaves a tarball and deletes its stage. Restore it safely.
python3 scripts/zgx-personal-package.py unpack "$stage.tar.gz" "$stage" "$version"
python3 scripts/zgx-personal-package.py verify "$stage" "$version"
printf 'Release engine: %ss; zgx build + packaging: %ss\n' "$engine_seconds" "$package_seconds"
du -sh -- target apps/zgx/target
# A second du call is necessary: du suppresses a child already counted above.
du -sh -- "$stage"
if ((install_requested)); then
  install_args=(install "$stage" "$install_dir")
  ((link_launcher)) && install_args+=(--link-launcher)
  python3 scripts/zgx-personal-package.py "${install_args[@]}"
fi
