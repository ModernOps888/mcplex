#!/bin/sh
# One-command installer for MCPlex (Linux and macOS).
#
# Usage:
#   f="$(mktemp)" && curl -fsSL https://github.com/ModernOps888/mcplex/releases/latest/download/install.sh -o "$f" && sh "$f"; rm -f "$f"
#
# Optional environment overrides:
#   MCPLEX_VERSION=v0.8.3
#   MCPLEX_INSTALL_DIR=$HOME/.local/bin
#   MCPLEX_ALLOW_UNVERIFIED=1   # Opt-in only for legacy releases without checksums.txt
#   MCPLEX_FORCE=1              # Allow cargo fallback to overwrite an existing mcplex binary

set -eu

REPO="ModernOps888/mcplex"
INSTALL_DIR="${MCPLEX_INSTALL_DIR:-$HOME/.local/bin}"
VERSION="${MCPLEX_VERSION:-}"
ALLOW_UNVERIFIED="${MCPLEX_ALLOW_UNVERIFIED:-0}"
FORCE_OVERWRITE="${MCPLEX_FORCE:-0}"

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
    if [ "$ALLOW_UNVERIFIED" = "1" ]; then
      echo "Warning: neither sha256sum nor shasum found; MCPLEX_ALLOW_UNVERIFIED=1 set, skipping SHA-256 verification." >&2
      return 0
    fi
    echo "Error: neither sha256sum nor shasum is installed; cannot verify SHA-256 checksum." >&2
    return 1
  fi

  if [ "$actual" != "$expected" ]; then
    echo "Error: SHA-256 checksum mismatch. Expected $expected, got $actual." >&2
    return 1
  fi
  echo "Verified SHA-256 checksum: $actual"
}

fallback_cargo_install() {
  if command -v cargo >/dev/null 2>&1; then
    existing_bin="${CARGO_HOME:-$HOME/.cargo}/bin/mcplex"
    if [ -x "$existing_bin" ] && [ "$FORCE_OVERWRITE" != "1" ]; then
      echo "Error: existing binary found at $existing_bin." >&2
      echo "Refusing to overwrite without confirmation (note: crates.io 'mcplex' is a separate project)." >&2
      echo "Re-run with MCPLEX_FORCE=1 to replace it with ModernOps888/mcplex." >&2
      exit 1
    fi
    echo "Prebuilt binary for $(uname -s)/$(uname -m) is not published on this release yet."
    echo "Installing from GitHub via Cargo (note: crates.io 'mcplex' is a separate project)..."
    if [ "$FORCE_OVERWRITE" = "1" ]; then
      if [ -n "$VERSION" ]; then
        cargo install --git "https://github.com/$REPO" --tag "$VERSION" --locked --force
      else
        cargo install --git "https://github.com/$REPO" --locked --force
      fi
    else
      if [ -n "$VERSION" ]; then
        cargo install --git "https://github.com/$REPO" --tag "$VERSION" --locked
      else
        cargo install --git "https://github.com/$REPO" --locked
      fi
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
  if [ "$ALLOW_UNVERIFIED" != "1" ]; then
    echo "Error: failed to download checksums.txt for release $LABEL; refusing unverified install." >&2
    echo "Set MCPLEX_ALLOW_UNVERIFIED=1 only if intentionally installing a legacy release without checksums." >&2
    exit 1
  fi
  echo "Warning: MCPLEX_ALLOW_UNVERIFIED=1 set; proceeding without SHA-256 verification for release $LABEL." >&2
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
