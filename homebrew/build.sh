#!/bin/sh
# Build the test program into OUT/Demo (a game bundle) and OUT/Demo.ipg.
set -eu
out=${1:?usage: build.sh OUT}; here=$(cd "$(dirname "$0")" && pwd)
mkdir -p "$out/Demo/Executables"
f="--target=armv4t-none-eabi -march=armv4t -marm -O2 -ffreestanding -fno-builtin -fno-pic"
clang $f -Wall -Wextra -Werror -c "$here/demo.c" -o "$out/demo.o"
clang $f -c "$here/start.S" -o "$out/start.o"
ld.lld -T "$here/eapp.ld" -o "$out/demo.elf" "$out/start.o" "$out/demo.o"
llvm-objcopy -O binary "$out/demo.elf" "$out/Demo/Executables/demo.bin" 2>/dev/null ||
  "$(ls -d /usr/lib/llvm-*/bin | tail -1)/llvm-objcopy" -O binary "$out/demo.elf" "$out/Demo/Executables/demo.bin"
rm -f "$out/Demo.ipg" "$out/"*.o "$out/demo.elf"
(cd "$out/Demo" && zip -qr ../Demo.ipg .)
