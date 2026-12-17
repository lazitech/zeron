#!/usr/bin/env bash
set -euo pipefail

if [[ "${CONDA_PREFIX:-}" != */envs/zeron-dev ]]; then
  echo "Activate the zeron-dev Conda environment first." >&2
  exit 1
fi

skip_zgx_cli=0
case "${1:-}" in
  --skip-zgx-cli) skip_zgx_cli=1 ;;
  '') ;;
  *) echo 'Usage: bootstrap-conda-rust.sh [--skip-zgx-cli]' >&2; exit 2 ;;
esac
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

# Keep rustup, its toolchains, Cargo's registry, and installed components inside
# the Conda environment instead of writing to ~/.cargo or ~/.rustup.
export CARGO_HOME="$CONDA_PREFIX"
export RUSTUP_HOME="$CONDA_PREFIX/share/rustup"

case "$(uname -m)" in
  x86_64) rust_target=x86_64-unknown-linux-gnu ;;
  aarch64) rust_target=aarch64-unknown-linux-gnu ;;
  *) echo "Unsupported Rust bootstrap architecture: $(uname -m)" >&2; exit 1 ;;
esac

if [[ ! -x "$CARGO_HOME/bin/rustup" ]]; then
  tmp_dir="$(mktemp -d)"
  trap 'rm -rf "$tmp_dir"' EXIT
  curl --proto '=https' --tlsv1.2 -fsSL \
    "https://static.rust-lang.org/rustup/dist/${rust_target}/rustup-init" \
    -o "$tmp_dir/rustup-init"
  chmod +x "$tmp_dir/rustup-init"
  "$tmp_dir/rustup-init" -y --no-modify-path --profile minimal --default-toolchain stable
fi

export PATH="/home/lazic/.local/share/codex-flow-shims/zeron:$CARGO_HOME/bin:$PATH"
export PKG_CONFIG=/usr/bin/pkg-config LUAU_CXXFLAGS=-DNDEBUG CARGO_INCREMENTAL=0
jobs="${CARGO_BUILD_JOBS:-8}"
[[ "$jobs" =~ ^[1-8]$ ]] || jobs=8
export CARGO_BUILD_JOBS="$jobs"
rustup toolchain install stable --component rustfmt --component clippy

echo "Rust toolchain installed in $CONDA_PREFIX"
rustc --version
cargo --version

if (( ! skip_zgx_cli )); then
  # This CLI survives build cleanup and provides `zgx test ui` for Luau.
  export ZGX_CLI_ROOT="${ZGX_CLI_ROOT:-$HOME/.local/share/zgx-cli}"
  bash "$repo_root/scripts/ci/fetch-zgx-cli.sh"
  echo "zgx CLI installed in $ZGX_CLI_ROOT/bin (Luau tests: LANG=en_US.UTF-8 LANGUAGE=en)."
fi
