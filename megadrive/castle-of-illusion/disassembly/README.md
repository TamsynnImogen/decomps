# Disassembly

* `m68k/generated/coi.s` — the full 68000 program as GNU as source, produced
  by `make disasm` from your ROM. **Generated and git-ignored**: it embeds
  ROM bytes. Do not edit it; change `analysis/symbols.toml` and regenerate.
* `z80/` — reserved for the Z80 sound driver (not yet disassembled).
* `includes/`, `data/` — reserved for hand-written, ROM-free sources (e.g.
  hardware equates) once the build is split into modules.

Assemble manually:

```sh
build/toolchain/usr/bin/m68k-linux-gnu-as -m68000 --register-prefix-optional \
    -o build/work/coi.o disassembly/m68k/generated/coi.s
build/toolchain/usr/bin/m68k-linux-gnu-ld -Ttext=0 -e 0 -o build/work/coi.elf build/work/coi.o
build/toolchain/usr/bin/m68k-linux-gnu-objcopy -O binary -j .text build/work/coi.elf build/coi.bin
```
