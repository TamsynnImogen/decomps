"""Minimal headless libretro frontend for full-system traces.

Loads a Mega Drive libretro core (tested with Genesis Plus GX) directly with
ctypes; no RetroArch GUI involved. Gives deterministic frame stepping from
power-on, scripted controller input, per-frame access to 68000 work RAM,
frame capture and save states.

It does not give instruction-level traces (libretro has no such API); use it
for per-frame state: RAM variables, object tables, screens.

Core location: --core, $COI_LIBRETRO_CORE, or ~/RetroArch/cores/
genesis_plus_gx_libretro.so (RetroArch's default download folder).
"""

from __future__ import annotations

import ctypes as C
import os
import struct
import zlib
from pathlib import Path

DEFAULT_CORES = [
    Path.home() / "RetroArch/cores/genesis_plus_gx_libretro.so",
    Path.home() / ".config/retroarch/cores/genesis_plus_gx_libretro.so",
    Path("/usr/lib64/libretro/genesis_plus_gx_libretro.so"),
]

# libretro constants
ENV_GET_CAN_DUPE = 3
ENV_GET_SYSTEM_DIRECTORY = 9
ENV_SET_PIXEL_FORMAT = 10
ENV_GET_VARIABLE = 15
ENV_GET_VARIABLE_UPDATE = 17
ENV_GET_SAVE_DIRECTORY = 31
DEVICE_JOYPAD = 1
MEMORY_SYSTEM_RAM = 2
PIXEL_0RGB1555, PIXEL_XRGB8888, PIXEL_RGB565 = 0, 1, 2

# RetroPad ids
PAD = {"B": 0, "Y": 1, "SELECT": 2, "START": 3, "UP": 4, "DOWN": 5,
       "LEFT": 6, "RIGHT": 7, "A": 8, "X": 9, "L": 10, "R": 11}
# Genesis Plus GX default mapping (Mega Drive button -> RetroPad id).
MD_TO_PAD = {"A": PAD["Y"], "B": PAD["B"], "C": PAD["A"],
             "START": PAD["START"], "UP": PAD["UP"], "DOWN": PAD["DOWN"],
             "LEFT": PAD["LEFT"], "RIGHT": PAD["RIGHT"]}

ENV_CB = C.CFUNCTYPE(C.c_bool, C.c_uint, C.c_void_p)
VIDEO_CB = C.CFUNCTYPE(None, C.c_void_p, C.c_uint, C.c_uint, C.c_size_t)
AUDIO_CB = C.CFUNCTYPE(None, C.c_int16, C.c_int16)
AUDIO_BATCH_CB = C.CFUNCTYPE(C.c_size_t, C.POINTER(C.c_int16), C.c_size_t)
POLL_CB = C.CFUNCTYPE(None)
INPUT_CB = C.CFUNCTYPE(C.c_int16, C.c_uint, C.c_uint, C.c_uint, C.c_uint)


class GameInfo(C.Structure):
    _fields_ = [("path", C.c_char_p), ("data", C.c_void_p),
                ("size", C.c_size_t), ("meta", C.c_char_p)]


def find_core(explicit=None) -> Path:
    for c in ([Path(explicit)] if explicit else []) + \
            ([Path(os.environ["COI_LIBRETRO_CORE"])]
             if os.environ.get("COI_LIBRETRO_CORE") else []) + DEFAULT_CORES:
        if c.is_file():
            return c
    raise FileNotFoundError("no Mega Drive libretro core found "
                            "(set COI_LIBRETRO_CORE)")


class LibretroHost:
    """One loaded core + game. Only one instance per process: libretro
    cores keep global state."""

    def __init__(self, rom_path, core=None, workdir=None):
        self.core_path = find_core(core)
        self.lib = C.CDLL(str(self.core_path))
        self.workdir = Path(workdir or ".").resolve()
        self.workdir.mkdir(parents=True, exist_ok=True)
        self._dir = C.c_char_p(str(self.workdir).encode())
        self.pixel_format = PIXEL_0RGB1555
        self.frame = None            # (bytes, width, height, pitch)
        self.buttons: set[str] = set()   # Mega Drive button names held
        self.frame_number = 0
        self.audio_capture = None   # list: collect raw stereo s16 samples
        self.audio_frames = 0

        # Keep callback objects referenced for the core's lifetime.
        self._cbs = [ENV_CB(self._env), VIDEO_CB(self._video),
                     AUDIO_CB(lambda l, r: None),
                     AUDIO_BATCH_CB(self._audio_batch), POLL_CB(lambda: None),
                     INPUT_CB(self._input)]
        L = self.lib
        L.retro_set_environment(self._cbs[0])
        L.retro_set_video_refresh(self._cbs[1])
        L.retro_set_audio_sample(self._cbs[2])
        L.retro_set_audio_sample_batch(self._cbs[3])
        L.retro_set_input_poll(self._cbs[4])
        L.retro_set_input_state(self._cbs[5])
        L.retro_init()

        self._rom = Path(rom_path).read_bytes()
        self._rom_buf = C.create_string_buffer(self._rom, len(self._rom))
        info = GameInfo(str(rom_path).encode(), C.cast(self._rom_buf, C.c_void_p),
                        len(self._rom), None)
        if not L.retro_load_game(C.byref(info)):
            raise RuntimeError("core refused the ROM")
        L.retro_get_memory_data.restype = C.c_void_p
        L.retro_get_memory_size.restype = C.c_size_t
        L.retro_serialize_size.restype = C.c_size_t
        self._ram_ptr = L.retro_get_memory_data(MEMORY_SYSTEM_RAM)
        self._ram_size = L.retro_get_memory_size(MEMORY_SYSTEM_RAM)
        if not self._ram_ptr or self._ram_size != 0x10000:
            raise RuntimeError(f"unexpected work RAM size {self._ram_size}")
        self.ram_swapped = None      # decided by calibrate_ram_order()

    # ------------------------------------------------------------ callbacks
    def _env(self, cmd, data):
        cmd &= 0xFFFF   # strip experimental/private flags
        if cmd == ENV_GET_CAN_DUPE:
            C.cast(data, C.POINTER(C.c_bool))[0] = True
            return True
        if cmd in (ENV_GET_SYSTEM_DIRECTORY, ENV_GET_SAVE_DIRECTORY):
            C.cast(data, C.POINTER(C.c_char_p))[0] = self._dir.value
            return True
        if cmd == ENV_SET_PIXEL_FORMAT:
            self.pixel_format = C.cast(data, C.POINTER(C.c_int))[0]
            return True
        if cmd == ENV_GET_VARIABLE_UPDATE:
            C.cast(data, C.POINTER(C.c_bool))[0] = False
            return True
        return False      # unsupported: core falls back to defaults

    def _video(self, data, w, h, pitch):
        if data:
            self.frame = (C.string_at(data, pitch * h), w, h, pitch)

    def _audio_batch(self, data, frames):
        self.audio_frames += frames
        if self.audio_capture is not None and data:
            self.audio_capture.append(C.string_at(data, frames * 4))
        return frames

    def _input(self, port, device, index, id_):
        if port != 0 or device != DEVICE_JOYPAD:
            return 0
        return int(any(MD_TO_PAD[b] == id_ for b in self.buttons))

    # ------------------------------------------------------------ control
    def run(self, frames=1, buttons=()):
        self.buttons = set(buttons)
        for _ in range(frames):
            self.lib.retro_run()
            self.frame_number += 1

    def ram(self) -> bytes:
        """Work RAM $FF0000-$FFFFFF in 68000 (big-endian) byte order."""
        raw = C.string_at(self._ram_ptr, self._ram_size)
        if self.ram_swapped:
            b = bytearray(raw)
            b[0::2], b[1::2] = raw[1::2], raw[0::2]
            return bytes(b)
        return raw

    # Return addresses inside MainLoop: after `jsr (a0)` ($0003CE) and
    # after `jsr WaitVBlank` ($0003D0). One of them is on top of the stack
    # whenever a frame ends while the game sits in a VBlank wait.
    MAINLOOP_RETURNS = (0x0003D0, 0x0003D6)

    def calibrate_ram_order(self, max_frames=600):
        """Genesis Plus GX on little-endian hosts stores 68000 RAM with the
        bytes of each word swapped. Run frames until the stack top
        ($FFFEFC) holds a MainLoop return address in one of the two orders.
        Boot takes ~40 frames (the ROM checksum loop)."""
        for _ in range(max_frames):
            top = C.string_at(self._ram_ptr + 0xFEFC, 4)
            for ret in self.MAINLOOP_RETURNS:
                be = ret.to_bytes(4, "big")
                if top == be:
                    self.ram_swapped = False
                    return
                if top == be[1::-1] + be[3:1:-1]:
                    self.ram_swapped = True
                    return
            self.run(1, self.buttons)
        raise RuntimeError("cannot determine RAM byte order")

    def write(self, addr, data: bytes):
        """Write 68000-order bytes to work RAM (for experiments: teleporting
        the player, setting variables). Not used by any verification that
        claims to observe unmodified behaviour."""
        a = addr & 0xFFFF
        for i, b in enumerate(data):
            o = a + i
            if self.ram_swapped:
                o ^= 1
            C.memset(self._ram_ptr + o, b, 1)

    def av_info(self):
        """(fps, audio sample rate) as the core reports them."""
        class Geometry(C.Structure):
            _fields_ = [("base_width", C.c_uint), ("base_height", C.c_uint), ("max_width", C.c_uint),
                        ("max_height", C.c_uint), ("aspect_ratio", C.c_float)]

        class Timing(C.Structure):
            _fields_ = [("fps", C.c_double), ("sample_rate", C.c_double)]

        class AvInfo(C.Structure):
            _fields_ = [("geometry", Geometry), ("timing", Timing)]
        info = AvInfo()
        self.lib.retro_get_system_av_info(C.byref(info))
        return info.timing.fps, info.timing.sample_rate

    def u8(self, addr):
        return self.ram()[addr & 0xFFFF]

    def u16(self, addr):
        r = self.ram()
        return int.from_bytes(r[addr & 0xFFFF:(addr & 0xFFFF) + 2], "big")

    def u32(self, addr):
        r = self.ram()
        return int.from_bytes(r[addr & 0xFFFF:(addr & 0xFFFF) + 4], "big")

    def save_state(self) -> bytes:
        n = self.lib.retro_serialize_size()
        buf = C.create_string_buffer(n)
        if not self.lib.retro_serialize(buf, C.c_size_t(n)):
            raise RuntimeError("serialize failed")
        return buf.raw

    # The core exposes no VRAM memory id, but VRAM sits at a fixed offset
    # inside its save state (word-swapped like work RAM). The offset is found
    # once by searching the state for bytes known to be at a VRAM address.
    vram_state_offset = None

    def calibrate_vram(self, known: bytes, vram_addr: int):
        """`known` must currently be in VRAM at `vram_addr` (e.g. tiles our
        Nemesis decoder produced for a set the game just loaded)."""
        sw = bytes(known[i ^ 1] for i in range(len(known) & ~1))
        st = self.save_state()
        pos = st.find(sw)
        if pos < 0:
            raise RuntimeError("known bytes not found in the save state")
        if st.find(sw, pos + 1) >= 0:
            raise RuntimeError("known bytes are not unique in the save state")
        self.vram_state_offset = pos - vram_addr

    def vram(self) -> bytes:
        """64 KiB VRAM, 68000 byte order. Needs calibrate_vram() first."""
        if self.vram_state_offset is None:
            raise RuntimeError("call calibrate_vram() first")
        raw = self.save_state()[self.vram_state_offset:self.vram_state_offset + 0x10000]
        b = bytearray(raw)
        b[0::2], b[1::2] = raw[1::2], raw[0::2]
        return bytes(b)

    # Z80 RAM (8 KiB, Z80 byte order) also sits inside the save state.
    z80_state_offset = None

    def z80_ram(self) -> bytes:
        """8 KiB Z80 RAM. The offset is found on first use by locating the
        sound driver's first bytes, which LoadZ80Driver copies to Z80 $0000
        (call after the game has booted)."""
        st = self.save_state()
        if self.z80_state_offset is None:
            from common.rom import load_rom
            sig = load_rom().data[0x0784B0:0x0784B0 + 32]
            pos = st.find(sig)
            if pos < 0 or st.find(sig, pos + 1) >= 0:
                raise RuntimeError("Z80 driver image not found once in the save state")
            self.z80_state_offset = pos
        return st[self.z80_state_offset:self.z80_state_offset + 0x2000]

    def load_state(self, state: bytes):
        buf = C.create_string_buffer(state, len(state))
        if not self.lib.retro_unserialize(buf, C.c_size_t(len(state))):
            raise RuntimeError("unserialize failed")

    def screenshot_png(self, path):
        """Write the last frame as PNG (stdlib only). Frames are game
        content: keep them under build/, never commit them."""
        data, w, h, pitch = self.frame
        rows = []
        for y in range(h):
            line = data[y * pitch:y * pitch + pitch]
            out = bytearray(b"\0")
            for x in range(w):
                if self.pixel_format == PIXEL_XRGB8888:
                    b_, g, r, _ = line[x * 4:x * 4 + 4]
                else:
                    v = line[x * 2] | (line[x * 2 + 1] << 8)
                    if self.pixel_format == PIXEL_RGB565:
                        r, g, b_ = (v >> 11) << 3, ((v >> 5) & 63) << 2, (v & 31) << 3
                    else:
                        r, g, b_ = ((v >> 10) & 31) << 3, ((v >> 5) & 31) << 3, (v & 31) << 3
                out += bytes((r, g, b_))
            rows.append(bytes(out))

        def chunk(t, d):
            return struct.pack(">I", len(d)) + t + d + \
                struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)
        png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(
            ">IIBBBBB", w, h, 8, 2, 0, 0, 0)) + \
            chunk(b"IDAT", zlib.compress(b"".join(rows), 6)) + chunk(b"IEND", b"")
        Path(path).write_bytes(png)
