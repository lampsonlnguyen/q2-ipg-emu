#!/bin/sh
# Build the test programs into OUT: Demo (move the dot with the wheel), and
# Work and WorkThumb (self-tests), as game folders and .ipg files.
set -eu
out=${1:?usage: build.sh OUT}; here=$(cd "$(dirname "$0")" && pwd)
f="--target=armv4t-none-eabi -march=armv4t -O2 -ffreestanding -fno-builtin -fno-pic -Wall -Wextra -Werror"
objcopy=$(command -v llvm-objcopy || ls -d /usr/lib/llvm-*/bin/llvm-objcopy | tail -1)
make_one() { # name, source, instruction set
  mkdir -p "$out/$1/Executables"
  clang $f $3 -c "$here/$2" -o "$out/$1.o"
  clang $f -marm -c "$here/start.S" -o "$out/start.o"
  ld.lld -e 0 -T "$here/eapp.ld" -o "$out/$1.elf" "$out/start.o" "$out/$1.o"
  "$objcopy" -O binary "$out/$1.elf" "$out/$1/Executables/$(echo "$1" | tr A-Z a-z).bin"
  rm -f "$out/$1.ipg" "$out/$1.o" "$out/start.o" "$out/$1.elf"
  (cd "$out/$1" && zip -qr "../$1.ipg" .)
}
make_one Demo demo.c -marm
make_one Work work.c -marm
make_one WorkThumb work.c -mthumb
