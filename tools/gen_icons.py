"""生成 Tauri 所需的 PNG 图标与 icon.ico（纯 Python，无第三方依赖）。

放大镜主题：蓝色圆角方块 + 白色放大镜（镜框 + 手柄）。
输出到 ../src-tauri/icons
"""
import io
import math
import os
import struct
import zlib

OUT = os.path.join(os.path.dirname(__file__), "..", "src-tauri", "icons")
os.makedirs(OUT, exist_ok=True)


def png_chunk(tag, data):
    chunk = tag + data
    return struct.pack(">I", len(data)) + chunk + struct.pack(">I", zlib.crc32(chunk) & 0xFFFFFFFF)


def png_bytes(size, rgba):
    raw = bytearray()
    for y in range(size):
        raw.append(0)  # filter type 0
        for x in range(size):
            r, g, b, a = rgba(x, y)
            raw += bytes((r, g, b, a))
    comp = zlib.compress(bytes(raw), 9)
    sig = b"\x89PNG\r\n\x1a\n"
    ihdr = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)  # 8-bit RGBA
    return sig + png_chunk(b"IHDR", ihdr) + png_chunk(b"IDAT", comp) + png_chunk(b"IEND", b"")


def write_ico(path, png):
    with open(path, "wb") as f:
        f.write(struct.pack("<HHH", 0, 1, 1))          # reserved, type=1, count=1
        f.write(struct.pack("<BBBB", 0, 0, 0, 0))       # w, h, colorcount, reserved
        f.write(struct.pack("<HH", 1, 32))              # planes, bitcount
        f.write(struct.pack("<II", len(png), 22))       # size, offset(=6+16)
        f.write(png)


def make_rgba(size):
    bg = (45, 108, 223)
    bg2 = (35, 86, 190)
    white = (255, 255, 255)

    def seg_dist(px, py, ax, ay, bx, by):
        dx = bx - ax
        dy = by - ay
        l2 = dx * dx + dy * dy
        if l2 == 0:
            return math.hypot(px - ax, py - ay)
        t = max(0.0, min(1.0, ((px - ax) * dx + (py - ay) * dy) / l2))
        return math.hypot(px - (ax + t * dx), py - (ay + t * dy))

    def rgba(x, y):
        u = x / (size - 1)
        v = y / (size - 1)
        # 圆角方块背景
        m = 0.06
        rx = max(m - u, u - (1 - m), 0.0)
        ry = max(m - v, v - (1 - m), 0.0)
        if math.hypot(rx, ry) > 0.10:
            return (0, 0, 0, 0)
        t = v
        r = int(bg[0] + (bg2[0] - bg[0]) * t)
        g = int(bg[1] + (bg2[1] - bg[1]) * t)
        b = int(bg[2] + (bg2[2] - bg[2]) * t)
        # 放大镜：镜框
        lc = (0.40, 0.40)
        lr = 0.21
        ring = 0.05
        dl = math.hypot(u - lc[0], v - lc[1])
        # 手柄：从镜框 45° 边缘到 (0.82,0.82)
        hx0 = lc[0] + lr * 0.7071
        hy0 = lc[1] + lr * 0.7071
        hx1, hy1 = 0.82, 0.82
        dh = seg_dist(u, v, hx0, hy0, hx1, hy1)
        handle_w = 0.055
        if abs(dl - lr) <= ring / 2 or dh <= handle_w / 2:
            return (white[0], white[1], white[2], 255)
        return (r, g, b, 255)

    return rgba


def main():
    sizes = [(32, "32x32.png"), (128, "128x128.png"), (256, "icon.png")]
    for s, name in sizes:
        with open(os.path.join(OUT, name), "wb") as f:
            f.write(png_bytes(s, make_rgba(s)))
    # 128x128@2x 即 256
    with open(os.path.join(OUT, "128x128@2x.png"), "wb") as f:
        f.write(png_bytes(256, make_rgba(256)))
    # icon.ico 内嵌 256 PNG
    write_ico(os.path.join(OUT, "icon.ico"), png_bytes(256, make_rgba(256)))
    print("icons generated:", os.listdir(OUT))


if __name__ == "__main__":
    main()
