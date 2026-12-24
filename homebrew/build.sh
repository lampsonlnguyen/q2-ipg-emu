#!/bin/sh
# Build the original programs into OUT, as game folders and .ipg files: Demo
# (move the dot with the wheel), Work and WorkThumb (self-tests), and Brick
# Rally (the game that comes with the app). Needs clang, lld, llvm-objcopy, zip.
set -eu
out=${1:?usage: build.sh OUT}; here=$(cd "$(dirname "$0")" && pwd)
f="--target=armv4t-none-eabi -march=armv4t -O2 -ffreestanding -fno-builtin -fno-pic -Wall -Wextra -Werror"
objcopy=$(command -v llvm-objcopy || ls -d /usr/lib/llvm-*/bin/llvm-objcopy | tail -1)
make_one() { # name, source, instruction set, program
  mkdir -p "$out/$1/Executables"
  clang $f $3 -c "$here/$2" -o "$out/one.o"
  clang $f -marm -c "$here/start.S" -o "$out/start.o"
  ld.lld -e 0 -T "$here/eapp.ld" -o "$out/one.elf" "$out/start.o" "$out/one.o"
  "$objcopy" -O binary "$out/one.elf" "$out/$1/Executables/$4.bin"
  [ ! -f "$here/$4.art" ] || cp "$here/$4.art" "$out/$1/iTunesArtwork"
  rm -f "${out:?}/${1:?}.ipg" "${out:?}/one.o" "${out:?}/start.o" "${out:?}/one.elf"
  (cd "$out/$1" && zip -qr "../$1.ipg" .)
}
make_one Demo demo.c -marm demo
make_one Work work.c -marm work
make_one WorkThumb work.c -mthumb workthumb
make_one "Brick Rally" bricks.c -marm bricks
