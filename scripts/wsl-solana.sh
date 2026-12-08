#!/usr/bin/env bash
# WSL'den Solana 4.4.1 CLI'ı çalıştırır: bash scripts/wsl-solana.sh <solana argümanları>
export PATH="$HOME/.local/share/solana/install/releases/4.4.1/solana-release/bin:$PATH"
cd "$(dirname "$0")/.."
exec solana "$@"
