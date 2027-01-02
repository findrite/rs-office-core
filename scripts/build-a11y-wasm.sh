#!/usr/bin/env bash
# Builds the accessibility engine for the browser and writes, beside it, a
# lock file that names the source commit and the SHA-256 of every file, so
# whoever ships the module can prove which source it is. Also writes
# THIRD-PARTY-NOTICES.txt: the licences and notices of the crates the module
# is built from (scripts/a11y_wasm_notices.py), to be shipped beside it.
#
#   scripts/build-a11y-wasm.sh [out-dir]        default: dist/a11y-wasm
#
# Needs: the Rust toolchain of rust-version in Cargo.toml with the
# wasm32-unknown-unknown target, wasm-pack, and python3. Builds with the lock file as
# it is (--locked); nothing is fetched when the crates are already cached.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$root/dist/a11y-wasm}"
mkdir -p "$out"
out="$(cd "$out" && pwd)"

cd "$root"
# Named outright, so the module can never carry the commit of an earlier build.
export RS_OFFICE_SOURCE_COMMIT="$(git rev-parse HEAD)"
# The module is shipped and committed elsewhere, so it must not name the machine
# that built it: the crate cache, the toolchain and this checkout are written
# under fixed names in panic locations. Any flags already set are kept.
cargo_home="${CARGO_HOME:-$HOME/.cargo}"
rustup_home="${RUSTUP_HOME:-$HOME/.rustup}"
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$cargo_home=/cargo --remap-path-prefix=$rustup_home=/rustup --remap-path-prefix=$root=/rs-office-core"
wasm-pack build crates/rs_office_a11y_wasm --target web --profile release-small \
  --out-dir "$out" --out-name rs_office_a11y --no-pack -- --locked

rm -f "$out/.gitignore"
if LC_ALL=C grep -a -q -e "$HOME" -e "$root" "$out/rs_office_a11y_bg.wasm" "$out/rs_office_a11y.js"; then
  echo "The module names a path of this machine. It is not to ship like that." >&2
  exit 1
fi
# Stops the build when a crate states no licence; the module is not to ship without its notices.
python3 "$root/scripts/a11y_wasm_notices.py" "$out/THIRD-PARTY-NOTICES.txt"
commit="$(git rev-parse HEAD)"
dirty="false"; [ -n "$(git status --porcelain --untracked-files=no)" ] && dirty="true"
sha() { shasum -a 256 "$1" | cut -d' ' -f1; }
gz() { gzip -9 -c "$1" | wc -c | tr -d ' '; }
{
  echo "{"
  echo "  \"package\": \"rs_office_a11y_wasm\","
  echo "  \"repository\": \"https://github.com/findrite/rs-office-core\","
  echo "  \"sourceCommit\": \"$commit\","
  echo "  \"sourceDirty\": $dirty,"
  echo "  \"rustc\": \"$(rustc -V)\","
  echo "  \"wasmPack\": \"$(wasm-pack --version)\","
  echo "  \"profile\": \"release-small\","
  echo "  \"files\": {"
  first=1
  for f in rs_office_a11y_bg.wasm rs_office_a11y.js rs_office_a11y.d.ts THIRD-PARTY-NOTICES.txt; do
    [ $first -eq 1 ] || echo ","
    first=0
    printf '    "%s": { "sha256": "%s", "bytes": %s, "gzipBytes": %s }' \
      "$f" "$(sha "$out/$f")" "$(wc -c < "$out/$f" | tr -d ' ')" "$(gz "$out/$f")"
  done
  echo
  echo "  }"
  echo "}"
} > "$out/rs_office_a11y.lock.json"
cat "$out/rs_office_a11y.lock.json"
