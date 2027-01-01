#!/usr/bin/env bash
# Builds the .zip of a release: target/ayna-VERSION-windows-x64.zip
set -euo pipefail
cd "$(dirname "$0")/.."

version=$(cargo pkgid --locked | sed 's/.*[#@]//')
name="ayna-$version"
cargo_home=$(cygpath -u "${CARGO_HOME:-$HOME/.cargo}")

# Without this, the program holds the paths, and so the user name, of who built it.
CARGO_ENCODED_RUSTFLAGS=$(printf -- '--remap-path-prefix=%s=cargo\x1f--remap-path-prefix=%s=ayna' \
  "$(cygpath -w "$cargo_home")" "$(cygpath -w "$PWD")")
export CARGO_ENCODED_RUSTFLAGS
cargo build --release --locked --target-dir target/package
program=target/package/release/ayna.exe
if grep -qaiE '[a-z]:[\\/]users[\\/]' "$program"; then
  echo "The program holds a path of this computer." >&2
  exit 1
fi

# Not in target/package, where `cargo package` unpacks the sources.
out="target/zip/$name"
rm -rf target/zip
mkdir -p "$out"
cp "$program" README.md CHANGELOG.md LICENSE-MIT LICENSE-APACHE "$out/"

# The licences of the crates ask to go with the program.
licences="$out/THIRD-PARTY-LICENSES.txt"
echo "ayna contains the Rust standard library (MIT or Apache-2.0) and these crates:" >"$licences"
cargo tree --locked -e normal --target x86_64-pc-windows-gnu --prefix none -f '{p}' |
  awk '$1 != "ayna" { print $1 "-" substr($2, 2) }' | sort -u |
  while read -r crate; do
    files=("$cargo_home"/registry/src/*/"$crate"/LICENSE-MIT*)
    [ -e "${files[0]}" ] || files=("$cargo_home"/registry/src/*/"$crate"/[Ll][Ii][Cc][Ee][Nn][SsCc][Ee]*)
    [ -e "${files[0]}" ] || { echo "No licence file in $crate." >&2; exit 1; }
    printf '\n\n==== %s ====\n\n' "$crate"
    cat "${files[0]}"
  done >>"$licences"

zip="target/$name-windows-x64.zip"
# The tar of Windows writes .zip files, the one of Git does not.
"$(cygpath -u "$SYSTEMROOT")/System32/tar.exe" -a -c -f "$zip" -C target/zip "$name"
sha256sum "$zip"
