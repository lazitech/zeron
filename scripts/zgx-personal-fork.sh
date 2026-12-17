#!/usr/bin/env bash
# (Re)build the local zgx copy that apps/zgx/.cargo/config.toml patches in:
# the zgx rev apps/zgx/Cargo.toml pins, plus patches/zgx/*.patch on a
# `personal` branch. Run it after an upstream merge moves that rev; it works
# offline from Cargo's own zgx checkout when one is there.
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
fork="${ZGX_PERSONAL_DIR:-$HOME/.local/share/zgx-personal}"
rev="$(sed -n 's/^zgx = { git = "https:\/\/github.com\/zeronsh\/zgx", rev = "\([0-9a-f]*\)".*/\1/p' "$repo_root/apps/zgx/Cargo.toml")"
[[ ${#rev} == 40 ]] || { echo "Couldn't read the zgx rev from apps/zgx/Cargo.toml." >&2; exit 1; }

cargo_home="${CARGO_HOME:-/home/lazic/miniconda3/envs/zeron-dev}"
local_checkout="$(ls -d "$cargo_home"/git/checkouts/zgx-*/"${rev:0:7}" 2>/dev/null | head -1 || true)"

if [[ ! -d "$fork/.git" ]]; then
  source="${local_checkout:-https://github.com/zeronsh/zgx}"
  git clone --quiet --no-hardlinks "$source" "$fork"
fi
if ! git -C "$fork" cat-file -e "$rev^{commit}" 2>/dev/null; then
  if [[ -n "$local_checkout" ]]; then
    git -C "$fork" fetch --quiet "$local_checkout" "$rev"
  else
    git -C "$fork" fetch --quiet https://github.com/zeronsh/zgx "$rev"
  fi
fi
[[ -z "$(git -C "$fork" status --porcelain --untracked-files=no)" ]] ||
  { echo "$fork has uncommitted changes; leave it clean first." >&2; exit 1; }

git -C "$fork" checkout --quiet -B personal "$rev"
for patch in "$repo_root"/patches/zgx/*.patch; do
  [[ -e "$patch" ]] || continue
  git -C "$fork" -c user.name=lazic -c user.email=lazic@localhost am --quiet --3way "$patch"
done
echo "zgx personal copy: $fork at $(git -C "$fork" rev-parse --short HEAD) on ${rev:0:8}"
git -C "$fork" log --oneline "$rev"..HEAD
