#!/usr/bin/env bash
# Build (or --check) the committed fixture provider artifacts under
# crates/rut-testkit/tests/data/provider-fixtures/<pkg>/provider/.
#
# Fixture provider crates are workspace members (root member glob added by
# the final Phase 2 integration): clippy runs through the workspace
# (`cargo clippy -p <crate> --all-targets --locked`), and each declared
# artifact is built with plain cargo (pinned stable 1.100.0 + the recipes in
# scripts/wasm-flags.env) and copied to its manifest channel path; --check
# byte-compares the rebuild against the committed artifact.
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

lib_name() {
    awk '
        /^\[lib\]$/ { in_lib=1; next }
        /^\[/ { in_lib=0 }
        in_lib && /^name *=/ {
            gsub(/name *= *"/, ""); gsub(/"/, ""); gsub(/[ \t]/, "");
            print; exit
        }
    ' "$1"
}

# Emit one tab-separated `kind<TAB>target<TAB>artifact` row per external
# provider declaration (rust rows have no artifact).
manifest_rows() {
    python3 - "$1" <<'PY'
import json, re, sys

def strip_jsonc(text):
    out = []
    i = 0
    in_str = False
    esc = False
    while i < len(text):
        c = text[i]
        if in_str:
            out.append(c)
            if esc:
                esc = False
            elif c == '\\':
                esc = True
            elif c == '"':
                in_str = False
            i += 1
        elif c == '"':
            in_str = True
            out.append(c)
            i += 1
        elif c == '/' and i + 1 < len(text) and text[i + 1] == '/':
            while i < len(text) and text[i] != '\n':
                i += 1
        elif c == '/' and i + 1 < len(text) and text[i + 1] == '*':
            i += 2
            while i + 1 < len(text) and not (text[i] == '*' and text[i + 1] == '/'):
                i += 1
            i += 2
        else:
            out.append(c)
            i += 1
    return re.sub(r',(\s*[}\]])', r'\1', ''.join(out))

with open(sys.argv[1], encoding="utf-8") as fh:
    doc = json.loads(strip_jsonc(fh.read()))
for row in doc.get("host", {}).get("providers", []):
    if row.get("kind") == "rust":
        continue
    print(f'{row["kind"]}\t{row["target"]}\t{row["artifact"]}')
PY
}

fixture_dirs=()
for dir in "$FIXTURES_DIR"/*; do
    [[ -d "$dir" ]] || continue
    provider_manifest="$dir/provider/Cargo.toml"
    [[ -f "$provider_manifest" ]] || continue
    name="$(package_name "$provider_manifest")"
    [[ -n "$name" ]] || { echo "build-fixture-providers: no package name in $provider_manifest" >&2; exit 1; }
    scan_fixture_src "$dir/provider"
    cargo "+${RUT_STABLE_TOOLCHAIN}" clippy -p "$name" --all-targets --locked -- -D warnings
    fixture_dirs+=("$dir")
done

if [[ "${#fixture_dirs[@]}" -eq 0 ]]; then
    echo "build-fixture-providers: no fixture provider packages found under $FIXTURES_DIR" >&2
    exit 1
fi

for dir in "${fixture_dirs[@]}"; do
    provider_manifest="$dir/provider/Cargo.toml"
    lib="$(lib_name "$provider_manifest")"
    [[ -n "$lib" ]] || { echo "build-fixture-providers: no lib name in $provider_manifest" >&2; exit 1; }
    rows="$(manifest_rows "$dir/rut.jsonc")"
    while IFS=$'\t' read -r kind target artifact; do
        [[ -n "$kind" ]] || continue
        case "$kind" in
            wasi)
                RUSTFLAGS="$RUT_PROVIDER_WASIP3_RUSTFLAGS" \
                    cargo "+${RUT_STABLE_TOOLCHAIN}" build --release --locked \
                        --target "$RUT_WASM_TARGET_WASIP3" \
                        --target-dir "$ROOT/target" \
                        --manifest-path "$provider_manifest"
                built="$ROOT/target/$RUT_WASM_TARGET_WASIP3/release/${lib}.wasm"
                ;;
            web-wasm)
                RUSTFLAGS="$RUT_PROVIDER_RUSTFLAGS" \
                    cargo "+${RUT_STABLE_TOOLCHAIN}" build --release --locked \
                        --target "$RUT_WASM_TARGET_UNKNOWN" \
                        --target-dir "$ROOT/target" \
                        --manifest-path "$provider_manifest"
                built="$ROOT/target/$RUT_WASM_TARGET_UNKNOWN/release/${lib}.wasm"
                ;;
            native)
                RUSTFLAGS="" \
                    cargo "+${RUT_STABLE_TOOLCHAIN}" build --release --locked \
                        --target "$target" \
                        --target-dir "$ROOT/target" \
                        --manifest-path "$provider_manifest"
                built=""
                for name in "lib${lib}.so" "lib${lib}.dylib" "${lib}.dll"; do
                    if [[ -f "$ROOT/target/$target/release/$name" ]]; then
                        built="$ROOT/target/$target/release/$name"
                        break
                    fi
                done
                [[ -n "$built" ]] || { echo "build-fixture-providers: native artifact for $dir ($target) not found" >&2; exit 1; }
                ;;
            *)
                echo "build-fixture-providers: unsupported provider kind '$kind' in $dir/rut.jsonc" >&2
                exit 1
                ;;
        esac
        [[ -f "$built" ]] || { echo "build-fixture-providers: expected built artifact missing: $built" >&2; exit 1; }
        dst="$dir/$artifact"
        if [[ "$CHECK" -eq 1 ]]; then
            [[ -f "$dst" ]] || { echo "build-fixture-providers: committed artifact missing: $dst" >&2; exit 1; }
            if ! cmp -s "$built" "$dst"; then
                echo "build-fixture-providers: $dst drifted from the pinned rebuild ($built)" >&2
                exit 1
            fi
        else
            mkdir -p "$(dirname "$dst")"
            cp "$built" "$dst"
        fi
        echo "build-fixture-providers: $kind $target -> $artifact"
    done <<< "$rows"
done

echo "build-fixture-providers: ${#fixture_dirs[@]} fixture package(s) ok (check=$CHECK)"
