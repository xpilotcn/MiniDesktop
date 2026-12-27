# 从 logo 原图生成图标资产：去白底 -> 裁边 -> 居中留白 -> 多尺寸 PNG + 多尺寸 ICO
import os
from PIL import Image

SRC = os.path.join(os.path.dirname(__file__), "..", "assets", "logo-src-c1.png")
OUT = os.path.join(os.path.dirname(__file__), "..", "assets")
SIZES = [16, 24, 32, 48, 64, 128, 256]

img = Image.open(SRC).convert("RGBA")
px = img.load()
w, h = img.size

# 白底转透明（含浅灰阴影一并去掉，只保留图形本体）
for y in range(h):
    for x in range(w):
        r, g, b, a = px[x, y]
        if r > 240 and g > 240 and b > 240:
            px[x, y] = (0, 0, 0, 0)

bbox = img.getbbox()
print("bbox", bbox, "size", img.size)
img = img.crop(bbox)

# 放进正方形画布，四周留 8% 空白
side = max(img.size)
pad = int(side * 0.08)
canvas = Image.new("RGBA", (side + pad * 2, side + pad * 2), (0, 0, 0, 0))
canvas.paste(img, ((canvas.width - img.width) // 2, (canvas.height - img.height) // 2), img)

made = []
for s in SIZES:
    im = canvas.resize((s, s), Image.LANCZOS)
    p = os.path.join(OUT, f"icon-{s}.png")
    im.save(p)
    made.append((p, s))

# 托盘/窗口用的 32px 另存一份语义化名字
canvas.resize((32, 32), Image.LANCZOS).save(os.path.join(OUT, "app-32.png"))
canvas.resize((32, 32), Image.LANCZOS).save(os.path.join(OUT, "app-32-tray.png"))

# 多尺寸 ICO
ico = os.path.join(OUT, "icon.ico")
canvas.save(ico, format="ICO", sizes=[(s, s) for s in SIZES])
print("ico", ico, os.path.getsize(ico))
for p, s in made:
    print("png", s, os.path.getsize(p))
