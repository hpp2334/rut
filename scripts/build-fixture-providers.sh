#!/usr/bin/env bash
# Build (or --check) the committed fixture provider artifacts under
# crates/rut-testkit/tests/data/provider-fixtures/<pkg>/provider/.
#
# Fixture provider crates are workspace members (root member glob added by
# the final Phase 2 integration): clippy runs through the workspace
# (`cargo clippy -p <crate> --all-targets --locked`) and the artifacts are
# built/checked by `rut provider build` (pinned stable 1.100.0 + provider
# flags; wasm rebuilds byte-check, native pins live in provider.lock.json).
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export RUT_ROOT="$ROOT"
# shellcheck source=scripts/wasm-flags.env
source "$ROOT/scripts/wasm-flags.env"

CHECK=0
if [[ "${1:-}" == "--check" ]]; then
    CHECK=1
elif [[ -n "${1:-}" ]]; then
    echo "usage: scripts/build-fixture-providers.sh [--check]" >&2
    exit 2
fi

FIXTURES_DIR="$ROOT/crates/rut-testkit/tests/data/provider-fixtures"
export RUSTUP_TOOLCHAIN="$RUT_STABLE_TOOLCHAIN"

# No-test-only-src token scan per fixture provider crate.
scan_fixture_src() {
    local crate_dir="$1"
    python3 - "$crate_dir" <<'PY'
import os, sys
crate = sys.argv[1]
forbidden = ["#[test]", "#[cfg(test)]", "test-internal", "public mod testing"]
hits = []
src = os.path.join(crate, "src")
if not os.path.isdir(src):
    hits.append(f"{crate}: missing src/")
else:
    for root, _dirs, files in os.walk(src):
        if os.path.basename(root) == "tests":
            hits.append(f"{root}: tests/ directory under src")
        for name in files:
            path = os.path.join(root, name)
            if name == "tests.rs":
                hits.append(f"{path}: tests.rs under src")
            if name == "testing.rs":
                hits.append(f"{path}: testing.rs under src")
            if name.endswith(".rs"):
                text = open(path, encoding="utf-8").read()
                for tok in forbidden:
                    if tok in text:
                        hits.append(f"{path}: forbidden token {tok}")
if hits:
    print("\n".join(hits), file=sys.stderr)
    sys.exit(1)
PY
}

package_name() {
    awk '
        /^\[package\]$/ { in_pkg=1; next }
        /^\[/ { in_pkg=0 }
        in_pkg && /^name *=/ {
            gsub(/name *= *"/, ""); gsub(/"/, ""); gsub(/[ \t]/, "");
            print; exit
        }
    ' "$1"
}

fixture_dirs=()
for dir in "$FIXTURES_DIR"/*; do
    [[ -d "$dir" ]] || continue
    manifest="$dir/provider/Cargo.toml"
    [[ -f "$manifest" ]] || continue
    name="$(package_name "$manifest")"
    [[ -n "$name" ]] || { echo "build-fixture-providers: no package name in $manifest" >&2; exit 1; }
    scan_fixture_src "$dir/provider"
    cargo "+${RUT_STABLE_TOOLCHAIN}" clippy -p "$name" --all-targets --locked -- -D warnings
    fixture_dirs+=("$dir")
done

if [[ "${#fixture_dirs[@]}" -eq 0 ]]; then
    echo "build-fixture-providers: no fixture provider packages found under $FIXTURES_DIR" >&2
    exit 1
fi

# Build/check the artifacts through the one provider build lane.
cargo "+${RUT_STABLE_TOOLCHAIN}" build -p rut-cli --bin rut --locked
RUT_BIN="$ROOT/target/debug/rut"
args=(provider build --root "$ROOT")
[[ "$CHECK" -eq 1 ]] && args+=(--check)
args+=("${fixture_dirs[@]}")
"$RUT_BIN" "${args[@]}"
echo "build-fixture-providers: ${#fixture_dirs[@]} fixture package(s) ok (check=$CHECK)"
