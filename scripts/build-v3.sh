#!/usr/bin/env bash
# Devnet için SBPF v3 derlemesi (SIMD-0500). WSL içinde çalıştırın: bash scripts/build-v3.sh
set -euo pipefail
[ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
cd "$(dirname "$0")/.."
export PATH="$HOME/.local/share/solana/install/releases/4.4.1/solana-release/bin:$PATH"
solana --version
for p in roofline_oracle roofline_perp; do
  CARGO_TARGET_DIR="$HOME/rl-target-v3" cargo-build-sbf --arch v3 \
    --manifest-path "programs/$p/Cargo.toml" --sbf-out-dir target/deploy-v3 2>&1 | tail -2
done
ls -l target/deploy-v3/*.so
solana balance keys/deployer.json --url devnet
