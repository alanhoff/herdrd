"""An alternate screen which records the bytes handed to the remote PTY."""
import os
import sys

if os.name == "nt":
    import ctypes
    import msvcrt
    kernel = ctypes.windll.kernel32
    kernel.SetConsoleCP(65001)
    kernel.SetConsoleOutputCP(65001)
    kernel.SetConsoleMode(msvcrt.get_osfhandle(0), 0x200)
    msvcrt.setmode(0, os.O_BINARY)
    msvcrt.setmode(1, os.O_BINARY)
else:
    import tty
    tty.setraw(0)

with open(sys.argv[1], "wb", buffering=0) as received:
    os.write(1, b"\x1b[?1049h\x1b[?1l\x1b[2J\x1b[H\x1b[32mREADY\x1b[0m")
    while data := os.read(0, 16384):
        received.write(data)
        if b"!" in data:
            os.write(1, "\033[?1h\033[2;1Hready 東京".encode())
        if b"q" in data:
            for _ in range(1024):
                os.write(1, b"x" * 1022 + b"\r\n")
            os.write(1, b"FLOOD_COMPLETE")
