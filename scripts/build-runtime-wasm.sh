#!/usr/bin/env bash
# Build (or --check) the committed rut_runtime.wasm artifact.
#
# Lane: pinned stable 1.100.0 + wasm32-unknown-unknown preflight ->
# cargo rustc rut-runtime core (no_std, --import-memory, runtime.ld) ->
# runtime-build helper (wat + wasmparser + wasm-encoder: merge glue.wat,
# insert stack-pointer guards, emit) -> rut-wasmcheck validation ->
# --check reproduces the committed bytes and validates them.
# No wasm-tools CLI is used.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUT_ROOT="$ROOT"
# shellcheck source=scripts/wasm-flags.env
source "$ROOT/scripts/wasm-flags.env"

CHECK=0
if [[ "${1:-}" == "--check" ]]; then
    CHECK=1
elif [[ -n "${1:-}" ]]; then
    echo "usage: scripts/build-runtime-wasm.sh [--check]" >&2
    exit 2
fi

# Target preflight (install if needed, fail loudly if unavailable).
if ! rustup target list --installed --toolchain "$RUT_STABLE_TOOLCHAIN" | grep -qx "$RUT_WASM_TARGET_UNKNOWN"; then
    rustup target add "$RUT_WASM_TARGET_UNKNOWN" --toolchain "$RUT_STABLE_TOOLCHAIN"
fi

cd "$ROOT"
ARTIFACT="$ROOT/crates/rut-runtime/artifacts/rut_runtime.wasm"
BUILD_DIR="$ROOT/target/runtime-wasm-build"
mkdir -p "$BUILD_DIR" "$(dirname "$ARTIFACT")"

# 1. Compile the no_std runtime core with the pinned stable toolchain.
RUSTFLAGS="$RUT_RUNTIME_RUSTFLAGS" \
    cargo "+${RUT_STABLE_TOOLCHAIN}" rustc -p rut-runtime --lib --no-default-features \
    --release --target "$RUT_WASM_TARGET_UNKNOWN" \
    --manifest-path "$ROOT/crates/rut-runtime/Cargo.toml"

CORE="$ROOT/target/wasm32-unknown-unknown/release/rut_runtime.wasm"
if [[ ! -f "$CORE" ]]; then
    # workspace target dir fallback
    CORE="$ROOT/crates/rut-runtime/target/wasm32-unknown-unknown/release/rut_runtime.wasm"
fi
if [[ ! -f "$CORE" ]]; then
    echo "build-runtime-wasm: core wasm not found" >&2
    exit 1
fi

# 2. Merge glue.wat, insert stack guards and emit/compare.
OUT="$BUILD_DIR/rut_runtime.build.wasm"
if [[ "$CHECK" -eq 1 ]]; then
    if [[ ! -f "$ARTIFACT" ]]; then
        echo "build-runtime-wasm: committed artifact missing: $ARTIFACT" >&2
        exit 1
    fi
    cargo "+${RUT_STABLE_TOOLCHAIN}" run --quiet --locked \
        -p rut-runtime --bin runtime-build -- \
        --core "$CORE" \
        --glue "$ROOT/crates/rut-runtime/glue.wat" \
        --layout "$ROOT/crates/rut-runtime/runtime.ld" \
        --out "$OUT" \
        --compare "$ARTIFACT"
else
    cargo "+${RUT_STABLE_TOOLCHAIN}" run --quiet --locked \
        -p rut-runtime --bin runtime-build -- \
        --core "$CORE" \
        --glue "$ROOT/crates/rut-runtime/glue.wat" \
        --layout "$ROOT/crates/rut-runtime/runtime.ld" \
        --out "$OUT" \
        --compare "$ARTIFACT" --write-if-different
    cp "$OUT" "$ARTIFACT"
fi

# 3. Validate the exact artifact through the one validator home.
cargo "+${RUT_STABLE_TOOLCHAIN}" run --quiet --locked \
    -p rut-wasmcheck --bin wasmcheck -- --runtime "$ARTIFACT"

# 4. Static import/export/global/thunk audit (also printed by --check).
cargo "+${RUT_STABLE_TOOLCHAIN}" run --quiet --locked \
    -p rut-wasmcheck --bin wasmcheck -- --runtime-audit "$ARTIFACT"
