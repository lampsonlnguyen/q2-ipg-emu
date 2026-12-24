#!/bin/sh
# Build dist/q2-ipg-emu.zip for the Q2. Needs rustc with rust-src, clang, lld
# the Q2's sysroot (glibc 2.28) at $SYSROOT, and glibc's MIPS headers at
# $Q2_HEADERS (Debian and Ubuntu: libc6-dev-mipsel-cross).
set -eu
cd "$(dirname "$0")/.."
SYSROOT=${SYSROOT:-$HOME/.cache/q2/sysroot}
out=$PWD/target/q2; mkdir -p "$out/lib"
# -lc and friends, without the versions the sysroot's names carry
for l in "$SYSROOT"/lib/*.so.*; do
  n=$(basename "$l"); ln -sf "$l" "$out/lib/${n%%.so.*}.so"
done
# Rust's std names these on every glibc target; the Q2 doesn't ship them all.
# An empty archive will do: anything really needed still fails the link.
for n in util rt dl m pthread; do
  [ -e "$out/lib/lib$n.so" ] || printf '!<arch>\n' > "$out/lib/lib$n.a"
done
export RUSTC_BOOTSTRAP=1   # std for this target has to be built from source
rustc -Z unstable-options --print target-spec-json --target mipsel-unknown-linux-gnu > "$out/base.json"
python3 - "$out/base.json" "$out/mipsel-q2-linux-gnu.json" <<'P'
import json, sys
t = json.load(open(sys.argv[1]))
t.update({
    "features": "+mips32r2,+fp64,+nan2008,+abs2008",
    "linker-flavor": "gnu-lld", "linker": "ld.lld",
    "panic-strategy": "abort", "position-independent-executables": False,
    "relocation-model": "pic", "crt-static-respected": False, "default-uwtable": False,
})
t.pop("link-self-contained", None)
json.dump(t, open(sys.argv[2], "w"), indent=1)
P
clang --target=mipsel-linux-gnu -march=mips32r2 -mabi=32 -mfp64 -mnan=2008 -mabs=2008 -O2 -c q2/c/crt.c -o "$out/crt.o"
extra=
if rustc -Z help 2>/dev/null | grep -q json-target-spec || cargo -Z help 2>/dev/null | grep -q json-target-spec; then extra="-Z json-target-spec"; fi
RUSTFLAGS="-C link-arg=$out/crt.o -C link-arg=-L$out/lib -C link-arg=-e -C link-arg=__start -C link-arg=--dynamic-linker=/lib/ld-linux-mipsn8.so.1 -C link-arg=--hash-style=sysv -C link-arg=--allow-shlib-undefined -C link-arg=$SYSROOT/lib/ld-linux-mipsn8.so.1" \
  cargo build --release -p q2-ipg-emu --target "$out/mipsel-q2-linux-gnu.json" -Z build-std=std,panic_abort $extra
bin=target/mipsel-q2-linux-gnu/release/q2-ipg-emu
card=dist/.ipg-emu; rm -rf dist; mkdir -p "$card"
cp "$bin" "$card/q2-ipg-emu"; llvm-strip "$card/q2-ipg-emu" 2>/dev/null || "$(ls -d /usr/lib/llvm-*/bin | tail -1)/llvm-strip" "$card/q2-ipg-emu"
cp card/q2app LICENSE "$card/"; cp q2/FONT-LICENSE "$card/"; cp vendor/faad2/COPYING "$card/FAAD2-LICENSE"
python3 tools/icons.py "$card"
sh homebrew/build.sh "$PWD/target/homebrew"   # the game that comes with the app
mkdir -p "$card/Games"; cp -r "target/homebrew/Brick Rally" "$card/Games/"
(cd dist && zip -qr q2-ipg-emu.zip .ipg-emu)
