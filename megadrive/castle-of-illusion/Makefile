# Common entry points. Everything runs from the user's own ROM; see README.md.
PY      ?= build/venv/bin/python
ifeq ($(wildcard $(PY)),)
PY      := python3
endif

.PHONY: extract help setup inspect disasm verify test native-test native-test-all reference reference-check routine-cases recomp frame-snapshots

help:
	@echo "make setup        - local toolchain + Python venv (no root needed)"
	@echo "make inspect      - hashes, header, checksum, vectors of the ROM"
	@echo "make disasm       - regenerate the disassembly, verify a matching rebuild"
	@echo "make extract      - decompress tiles/tilemaps/palettes into extracted/ (local only)"
	@echo "make verify       - compare build/coi.bin with the ROM, per region"
	@echo "make test         - run the Python test suite"
	@echo "make native-test  - run the Rust engine tests"
	@echo "make reference   - record the reference runs into build/reference (local only)"
	@echo "make reference-check - re-record them and compare with the committed digests"
	@echo "make routine-cases - ROM-routine test cases for the native port into build/m7 (local only)"
	@echo "make recomp       - translate the game code to Rust into build/recomp (local only; then native-test)"
	@echo "make frame-snapshots - whole-machine snapshots of the reference runs into build/m7/frames (local only)"
	@echo "Generated output lives in build/ and disassembly/*/generated/;"
	@echo "delete those folders by hand to start clean."

setup:
	tools/build/setup_toolchain.sh

inspect:
	$(PY) tools/rom_inspector/rom_inspector.py

disasm:
	$(PY) tools/build/build.py
	$(PY) tools/disassembler/z80_driver.py

extract: disasm
	$(PY) tools/assets/extract.py
	$(PY) tools/assets/export_levels.py
	$(PY) tools/assets/text.py --out extracted/text
	$(PY) tools/assets/export_audio.py
	$(PY) tools/assets/export_player.py

verify:
	$(PY) tools/binary_compare/compare.py "$$($(PY) tools/common/rom.py)" build/coi.bin --map build/coi.map.json

test:
	$(PY) -m pytest -q tests

native-test:
	cd native && cargo test --offline

native-test-all:
	cd native && cargo test --offline --workspace

reference:
	$(PY) tools/trace_analyser/reference_runs.py record

reference-check:
	$(PY) tools/trace_analyser/reference_runs.py check

routine-cases:
	$(PY) tools/trace_analyser/routine_cases.py
	$(PY) tools/trace_analyser/routine_cases.py --fuzz 40000

recomp:
	$(PY) tools/recomp/gen_rust.py

frame-snapshots:
	$(PY) tools/trace_analyser/frame_snapshots.py
