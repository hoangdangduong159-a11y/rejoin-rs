#!/data/data/com.termux/files/usr/bin/env bash
# path: setup.sh
# context: Bash / Termux Android AArch64 1-command installer / Rejoin RS v5.0

set -euo pipefail

REPO_URL="${REPO_URL:-https://github.com/hoangdangduong159-a11y/rejoin-rs.git}"
BRANCH="${BRANCH:-main}"
INSTALL_DIR="${INSTALL_DIR:-$HOME/rejoin-rs}"
PREFIX_BIN="${PREFIX:-/data/data/com.termux/files/usr}/bin"

if [ "$(id -u)" = "0" ]; then
    echo "[!] Run setup.sh inside normal Termux (without su). The tool invokes root only when needed."
    exit 1
fi

if [ ! -d "$HOME/storage/shared" ] && command -v termux-setup-storage >/dev/null 2>&1; then
    termux-setup-storage || true
fi

echo "[*] Installing Termux dependencies (git, rust, clang, pkg-config, libsqlite)..."
pkg update -y
pkg install -y git rust clang pkg-config libsqlite

if [ -d "$INSTALL_DIR/.git" ]; then
    echo "[*] Updating $INSTALL_DIR ($BRANCH)..."
    git -C "$INSTALL_DIR" fetch --depth 1 origin "$BRANCH"
    git -C "$INSTALL_DIR" checkout -B "$BRANCH" "origin/$BRANCH"
else
    echo "[*] Cloning $REPO_URL..."
    git clone --depth 1 --branch "$BRANCH" "$REPO_URL" "$INSTALL_DIR"
fi

echo "[*] Building Rejoin RS v5.0 (release)..."
cd "$INSTALL_DIR"
cargo build --release --bin rejoin

mkdir -p "$PREFIX_BIN"
ln -sf "$INSTALL_DIR/target/release/rejoin" "$PREFIX_BIN/rejoin-rs"
chmod +x "$INSTALL_DIR/target/release/rejoin"

echo "[+] Installed: $PREFIX_BIN/rejoin-rs"
echo "    Run: rejoin-rs --help"
echo "    Start engine + web UI: rejoin-rs run --web"
