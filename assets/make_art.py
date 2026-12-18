"""Generate Bookify's icon and installer artwork (run: python assets/make_art.py).

Outputs (committed, so the build doesn't need Python):
  assets/bookify.ico            multi-size app icon (16..256)
  assets/icon-64.rgba           64x64 raw RGBA for the window icon
  installer/wizard-large.bmp    installer welcome/finish side image
  installer/wizard-small.bmp    installer header image
"""
import math
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

ROOT = Path(__file__).resolve().parent.parent
S = 1024  # supersampled canvas


def lerp(a, b, t):
    return tuple(int(a[i] + (b[i] - a[i]) * t) for i in range(len(a)))


def book_icon(size=S, background=True):
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    u = size / 1024
    if background:
        # Rounded square, warm wood-red vertical gradient.
        grad = Image.new("RGBA", (size, size))
        gd = ImageDraw.Draw(grad)
        for y in range(size):
            gd.line([(0, y), (size, y)], fill=lerp((150, 46, 38, 255), (78, 20, 22, 255), y / size))
        mask = Image.new("L", (size, size), 0)
        ImageDraw.Draw(mask).rounded_rectangle([40 * u, 40 * u, size - 40 * u, size - 40 * u], radius=200 * u, fill=255)
        img.paste(grad, (0, 0), mask)
        # Soft lamp glow.
        glow = Image.new("RGBA", (size, size), (0, 0, 0, 0))
        ImageDraw.Draw(glow).ellipse([200 * u, 120 * u, 820 * u, 700 * u], fill=(255, 200, 120, 70))
        glow = glow.filter(ImageFilter.GaussianBlur(90 * u))
        img = Image.alpha_composite(img, Image.composite(glow, Image.new("RGBA", glow.size), mask))
        d = ImageDraw.Draw(img)

    cx, base = 512 * u, 760 * u
    paper, shade, edge = (252, 246, 232, 255), (222, 210, 186, 255), (190, 170, 140, 255)

    def page(sign, lift):
        # Page as a polygon bowing up from the spine.
        pts = []
        for i in range(0, 41):
            t = i / 40
            x = cx + sign * t * 330 * u
            y = base - 470 * u - math.sin(t * math.pi) * 40 * u - lift * t * t * 60 * u
            pts.append((x, y))
        for i in range(40, -1, -1):
            t = i / 40
            x = cx + sign * t * 330 * u
            y = base - math.sin(t * math.pi) * 30 * u + (1 - t) * 18 * u
            pts.append((x, y))
        return pts

    # Cover under the pages.
    d.rounded_rectangle([150 * u, 300 * u, 874 * u, 790 * u], radius=26 * u, fill=(60, 24, 20, 255))
    d.polygon(page(-1, 0), fill=paper, outline=edge)
    d.polygon(page(1, 0), fill=paper, outline=edge)
    # Text lines.
    for side in (-1, 1):
        for k in range(7):
            y = base - 400 * u + k * 48 * u
            x0, x1 = cx + side * 60 * u, cx + side * (270 - (k % 3) * 30) * u
            d.line([(min(x0, x1), y), (max(x0, x1), y)], fill=(120, 108, 96, 255), width=int(14 * u))
    # Bottom-right corner peeling up: cut the corner, then draw the folded flap.
    corner = (cx + 330 * u, base)
    a = (cx + 330 * u, base - 210 * u)   # fold line, on the fore-edge
    b = (cx + 130 * u, base - 22 * u)    # fold line, on the bottom edge
    d.polygon([a, corner, b], fill=(60, 24, 20, 255))  # reveal the cover under the corner
    # The flap: the corner reflected across the fold line, softened into a curve.
    fx, fy = a[0] - b[0], a[1] - b[1]
    L = math.hypot(fx, fy)
    nx, ny = fx / L, fy / L
    px, py = corner[0] - b[0], corner[1] - b[1]
    dot = px * nx + py * ny
    rx, ry = b[0] + 2 * dot * nx - px, b[1] + 2 * dot * ny - py
    tip = (b[0] + (rx - b[0]) * 0.9, b[1] + (ry - b[1]) * 0.9)
    flap = [a]
    for i in range(1, 12):
        t = i / 12
        # Bow the flap outward a little so it reads as curled paper, not a flat fold.
        mx, my = a[0] + (tip[0] - a[0]) * t, a[1] + (tip[1] - a[1]) * t
        bow = math.sin(t * math.pi) * 22 * u
        flap.append((mx + bow * 0.7, my + bow * 0.7))
    flap.append(tip)
    for i in range(1, 12):
        t = i / 12
        mx, my = tip[0] + (b[0] - tip[0]) * t, tip[1] + (b[1] - tip[1]) * t
        bow = math.sin(t * math.pi) * 14 * u
        flap.append((mx + bow * 0.7, my + bow * 0.7))
    flap.append(b)
    # Shadow under the flap, then the flap itself.
    sh = Image.new("RGBA", img.size, (0, 0, 0, 0))
    ImageDraw.Draw(sh).polygon([(x + 18 * u, y + 18 * u) for x, y in flap], fill=(0, 0, 0, 90))
    img.alpha_composite(sh.filter(ImageFilter.GaussianBlur(14 * u)))
    d = ImageDraw.Draw(img)
    d.polygon(flap, fill=shade, outline=edge)
    d.line([a, b], fill=(170, 150, 125, 255), width=int(6 * u))
    # Spine crease.
    d.line([(cx, base - 470 * u), (cx, base)], fill=(150, 130, 110, 255), width=int(10 * u))
    return img


def main():
    icon = book_icon()
    sizes = [16, 24, 32, 48, 64, 128, 256]
    icon.resize((256, 256), Image.LANCZOS).save(ROOT / "assets/bookify.ico", sizes=[(s, s) for s in sizes])
    icon.resize((64, 64), Image.LANCZOS).tobytes()
    (ROOT / "assets/icon-64.rgba").write_bytes(icon.resize((64, 64), Image.LANCZOS).tobytes())
    icon.resize((512, 512), Image.LANCZOS).save(ROOT / "assets/bookify-512.png")

    # Installer side image (shown on Welcome/Finish), Inno "modern" size at 100% DPI: 164x314,
    # generated at 2x for high-DPI (Inno 6 picks the best fit).
    for scale, suffix in ((1, ""), (2, "@2x")):
        w, h = 164 * scale, 314 * scale
        side = Image.new("RGB", (w, h))
        sd = ImageDraw.Draw(side)
        for y in range(h):
            sd.line([(0, y), (w, y)], fill=lerp((96, 28, 24), (28, 12, 12), y / h))
        b = book_icon(background=False).resize((w - 20 * scale, w - 20 * scale), Image.LANCZOS)
        side.paste(b, (10 * scale, int(h * 0.30)), b)
        side.save(ROOT / f"installer/wizard-large{suffix}.bmp")
        small = book_icon().resize((55 * scale, 55 * scale), Image.LANCZOS)
        bg = Image.new("RGB", small.size, (255, 255, 255))
        bg.paste(small, (0, 0), small)
        bg.save(ROOT / f"installer/wizard-small{suffix}.bmp")


if __name__ == "__main__":
    main()
