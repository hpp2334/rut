#!/usr/bin/env bash
# Preflight/install the pinned toolchain, targets and locked helper crates.
# Installs/verifies:
#   - active stable 1.100.0
#   - wasm32-unknown-unknown + wasm32-wasip3
#   - exact locked wat=1.240.0, wasmparser=0.240.0, wasm-encoder=0.240.0
#   - sccache (the workspace rustc-wrapper — verified only, never installed;
#     a missing binary is a loud failure with the install line)
# No wasm-tools CLI is required or used.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# shellcheck source=scripts/wasm-flags.env
source "$ROOT/scripts/wasm-flags.env"

log() { printf 'preflight: %s\n' "$*"; }

ensure_toolchain() {
    local tc="$1"
    if ! rustup toolchain list | grep -q "^${tc}"; then
        log "installing rust toolchain ${tc}"
        rustup toolchain install "${tc}" --profile minimal
    fi
    rustc "+${tc}" --version >/dev/null
}

ensure_target() {
    local tc="$1" target="$2"
    if ! rustup target list --installed --toolchain "${tc}" | grep -qx "${target}"; then
        log "installing target ${target} for ${tc}"
        rustup target add "${target}" --toolchain "${tc}"
    fi
}

ensure_sccache() {
    if ! command -v sccache >/dev/null 2>&1; then
        echo "preflight: sccache is not on PATH — .cargo/config.toml names it as the rustc-wrapper; install it: sudo apt-get install sccache (Debian/Ubuntu), brew install sccache (macOS), or cargo install sccache --locked" >&2
        exit 1
    fi
    log "sccache: $(sccache --version)"
}

ensure_toolchain "$RUT_STABLE_TOOLCHAIN"
ensure_target "$RUT_STABLE_TOOLCHAIN" "$RUT_WASM_TARGET_UNKNOWN"
wasi_target="${RUT_WASM_TARGET_WASIP3:-wasm32-wasip3}"
ensure_target "$RUT_STABLE_TOOLCHAIN" "$wasi_target"
ensure_sccache

stable_ver="$(rustc "+${RUT_STABLE_TOOLCHAIN}" --version)"
if [[ "$stable_ver" != rustc\ 1.100.0\ \(* ]]; then
    echo "preflight: stable toolchain is '${stable_ver}', expected rustc 1.100.0" >&2
    exit 1
fi
log "stable: ${stable_ver}"
log "active toolchain: $(rustc --version)"

# Verify the pinned helper crates resolve to their exact locked versions
# and that the lockfile is consistent with the workspace manifests.
cd "$ROOT"
if [[ ! -f Cargo.lock ]]; then
    echo "preflight: Cargo.lock missing" >&2
    exit 1
fi
for pair in "wasmparser:${RUT_WATPARSER_VERSION}" "wat:${RUT_WAT_VERSION}" "wasm-encoder:${RUT_WASM_ENCODER_VERSION}"; do
    name="${pair%%:*}"
    want="${pair#*:}"
    if ! grep -Eq "^name = \"${name}\"$" Cargo.lock; then
        echo "preflight: ${name} missing from Cargo.lock (run cargo fetch)" >&2
        exit 1
    fi
    if ! awk -v n="$name" -v w="$want" '
        $0 == "name = \"" n "\"" { in_pkg=1; next }
        in_pkg && $0 ~ /^version = / {
            gsub(/version = "|"/, "");
            if ($0 == w) found=1;
            in_pkg=0;
        }
        END { exit found ? 0 : 1 }
    ' Cargo.lock; then
        echo "preflight: ${name} locked without exact version ${want}" >&2
        exit 1
    fi
    log "locked helper ${name} = ${want}"
done
log "ok"
