#!/usr/bin/env python3
"""Generate and verify a small PCM WAVE interoperability corpus using Python's wave module."""
import pathlib
import struct
import sys
import wave

ROOT = pathlib.Path(sys.argv[2])

def samples(width):
    values = {
        1: bytes([0, 128, 255, 64, 192, 1, 127, 200]),
        2: struct.pack("<8h", -32768, -1, 0, 32767, 1234, -1234, 42, -42),
        3: b"".join((value & 0xFFFFFF).to_bytes(3, "little") for value in
                    (-8388608, -1, 0, 8388607, 123456, -123456, 42, -42)),
        4: struct.pack("<8i", -2147483648, -1, 0, 2147483647,
                       123456789, -123456789, 42, -42),
    }
    return values[width]

def generate():
    ROOT.mkdir(parents=True, exist_ok=True)
    for width in (1, 2, 3, 4):
        raw = samples(width)
        (ROOT / f"pcm{width}.pcm").write_bytes(raw)
        with wave.open(str(ROOT / f"pcm{width}-python.wav"), "wb") as output:
            output.setnchannels(2)
            output.setsampwidth(width)
            output.setframerate(48000)
            output.writeframes(raw)

def verify():
    for width in (1, 2, 3, 4):
        path = ROOT / f"pcm{width}-rust.wav"
        with wave.open(str(path), "rb") as source:
            assert source.getnchannels() == 2, (path, source.getparams())
            assert source.getsampwidth() == width, (path, source.getparams())
            assert source.getframerate() == 48000, (path, source.getparams())
            assert source.getcomptype() == "NONE", (path, source.getparams())
            actual = source.readframes(source.getnframes())
        expected = (ROOT / f"pcm{width}.pcm").read_bytes()
        assert actual == expected, f"PCM payload mismatch for {path}"
        assert len(actual) == len(expected), f"frame length mismatch for {path}"

if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] not in {"generate", "verify"}:
        raise SystemExit("usage: wav_interop.py {generate|verify} DIRECTORY")
    {"generate": generate, "verify": verify}[sys.argv[1]]()
