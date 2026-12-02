# Вшивает icon.ico в exe как значок файла (через WinAPI UpdateResource).
# Нужно потому, что у Rust-тулчейна GNU здесь нет windres.
# Запуск: python set_icon.py DonathonTimer.exe assets/icon.ico
import ctypes
import struct
import sys
from ctypes import wintypes

exe, ico = sys.argv[1], sys.argv[2]
data = open(ico, "rb").read()
_, _, count = struct.unpack_from("<HHH", data, 0)
entries = []
for i in range(count):
    w, h, colors, res, planes, bits, size, offset = struct.unpack_from("<BBBBHHII", data, 6 + i * 16)
    entries.append((w, h, colors, res, planes, bits, size, data[offset:offset + size]))

k32 = ctypes.WinDLL("kernel32", use_last_error=True)
k32.BeginUpdateResourceW.restype = wintypes.HANDLE
k32.BeginUpdateResourceW.argtypes = [wintypes.LPCWSTR, wintypes.BOOL]
k32.UpdateResourceW.argtypes = [wintypes.HANDLE, ctypes.c_void_p, ctypes.c_void_p, wintypes.WORD, ctypes.c_void_p, wintypes.DWORD]
k32.EndUpdateResourceW.argtypes = [wintypes.HANDLE, wintypes.BOOL]
RT_ICON, RT_GROUP_ICON, LANG = 3, 14, 0

h = k32.BeginUpdateResourceW(exe, False)
if not h:
    raise SystemExit(f"BeginUpdateResource failed: {ctypes.get_last_error()}")
group = struct.pack("<HHH", 0, 1, count)
for i, (w, hh, colors, res, planes, bits, size, img) in enumerate(entries, start=1):
    buf = ctypes.create_string_buffer(img, len(img))
    if not k32.UpdateResourceW(h, RT_ICON, i, LANG, buf, len(img)):
        raise SystemExit(f"UpdateResource icon {i} failed: {ctypes.get_last_error()}")
    group += struct.pack("<BBBBHHIH", w, hh, colors, res, planes, bits, size, i)
gbuf = ctypes.create_string_buffer(group, len(group))
if not k32.UpdateResourceW(h, RT_GROUP_ICON, 1, LANG, gbuf, len(group)):
    raise SystemExit(f"UpdateResource group failed: {ctypes.get_last_error()}")
if not k32.EndUpdateResourceW(h, False):
    raise SystemExit(f"EndUpdateResource failed: {ctypes.get_last_error()}")
print(f"icon set: {count} sizes -> {exe}")
