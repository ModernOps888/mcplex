#!/bin/sh
# One-command installer for MCPlex (Linux and macOS).
#
# Usage:
#   curl -fsSL https://github.com/ModernOps888/mcplex/releases/latest/download/install.sh -o install.sh && sh install.sh
#
# Optional environment overrides:
#   MCPLEX_VERSION=v0.8.2
#   MCPLEX_INSTALL_DIR=$HOME/.local/bin

set -eu

REPO="ModernOps888/mcplex"
INSTALL_DIR="${MCPLEX_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${MCPLEX_VERSION:-}"

detect_artifact() {
  os="$(uname -s)"
  arch="$(uname -m)"

  case "$os" in
    Linux)
      case "$arch" in
        x86_64|amd64) echo "mcplex-linux-x86_64" ;;
        *) echo "" ;;
      esac
      ;;
    Darwin)
      case "$arch" in
        arm64|aarch64) echo "mcplex-macos-aarch64" ;;
        x86_64) echo "mcplex-macos-x86_64" ;;
        *) echo "" ;;
      esac
      ;;
    *)
      echo ""
      ;;
  esac
}

verify_sha256() {
  file_path="$1"
  expected="$2"
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$file_path" | awk '{print $1}')"
  elif command -v shasum >/dev/null 2>&1; then
    actual="$(shasum -a 256 "$file_path" | awk '{print $1}')"
  else
    echo "Warning: neither sha256sum nor shasum found; skipping SHA-256 verification." >&2
    return 0
  fi

  if [ "$actual" != "$expected" ]; then
    echo "Error: SHA-256 checksum mismatch. Expected $expected, got $actual." >&2
    return 1
  fi
  echo "Verified SHA-256 checksum: $actual"
}

fallback_cargo_install() {
  if command -v cargo >/dev/null 2>&1; then
    echo "Prebuilt binary for $(uname -s)/$(uname -m) is not published on this release yet."
    echo "Installing from GitHub via Cargo (note: crates.io 'mcplex' is a separate project)..."
    if [ -n "$VERSION" ]; then
      cargo install --git "https://github.com/$REPO" --tag "$VERSION" --locked --force
    else
      cargo install --git "https://github.com/$REPO" --locked --force
    fi
    echo "MCPlex installed via Cargo. Verify with: mcplex --version"
    exit 0
  fi

  echo "Error: No prebuilt binary found for $(uname -s)/$(uname -m), and 'cargo' is not installed." >&2
  echo "Install Rust from https://rustup.rs/ and run:" >&2
  echo "  cargo install --git https://github.com/$REPO --locked" >&2
  exit 1
}

ARTIFACT="$(detect_artifact)"
if [ -z "$ARTIFACT" ]; then
  fallback_cargo_install
fi

if [ -n "$VERSION" ]; then
  case "$VERSION" in
    v*) ;;
    *) VERSION="v$VERSION" ;;
  esac
  BASE_URL="https://github.com/$REPO/releases/download/$VERSION"
  LABEL="$VERSION"
else
  BASE_URL="https://github.com/$REPO/releases/latest/download"
  LABEL="latest"
fi

TMP_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "$TMP_DIR"
}
trap cleanup EXIT INT TERM

TMP_BIN="$TMP_DIR/$ARTIFACT"
TMP_SUMS="$TMP_DIR/checksums.txt"

echo "Downloading MCPlex ($LABEL) binary '$ARTIFACT'..."
if ! curl -fsSL "$BASE_URL/$ARTIFACT" -o "$TMP_BIN"; then
  fallback_cargo_install
fi

if curl -fsSL "$BASE_URL/checksums.txt" -o "$TMP_SUMS" 2>/dev/null; then
  EXPECTED_HASH="$(awk -v target="$ARTIFACT" '$2 == target {print $1; exit}' "$TMP_SUMS")"
  if [ -z "$EXPECTED_HASH" ]; then
    echo "Error: $ARTIFACT entry missing from checksums.txt." >&2
    exit 1
  fi
  verify_sha256 "$TMP_BIN" "$EXPECTED_HASH"
else
  echo "Warning: checksums.txt not found for release $LABEL; skipping SHA-256 verification." >&2
fi

mkdir -p "$INSTALL_DIR"
cp "$TMP_BIN" "$INSTALL_DIR/mcplex"
chmod +x "$INSTALL_DIR/mcplex"

echo ""
echo "MCPlex installed successfully: $INSTALL_DIR/mcplex"
case ":${PATH:-}:" in
  *":$INSTALL_DIR:"*) ;;
  *)
    echo "Add it to your PATH:"
    echo "  export PATH=\"$INSTALL_DIR:\$PATH\""
    ;;
esac
echo "Verify with: $INSTALL_DIR/mcplex --version"
