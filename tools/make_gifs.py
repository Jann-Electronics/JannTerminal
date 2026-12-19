"""Build the documentation GIFs (and the phone collage) from tools/.frames."""
import json, os
from PIL import Image
HERE = os.path.dirname(os.path.abspath(__file__))
FR = os.path.join(HERE, ".frames"); OUT = os.path.join(HERE, "..", "docs", "images")
WIDTH = {"mobile-menu": 330}
for name in sorted(os.listdir(FR)):
    d = os.path.join(FR, name)
    if not os.path.isdir(d):
        continue
    times = json.load(open(os.path.join(d, "times.json")))
    files = sorted(f for f in os.listdir(d) if f.endswith(".png"))
    w = WIDTH.get(name, 900)
    frames = []
    for f in files:
        im = Image.open(os.path.join(d, f)).convert("RGB")
        im = im.resize((w, round(im.height * w / im.width)), Image.LANCZOS)
        frames.append(im)
    # one palette for all frames (stable colors, smaller file)
    pal = frames[len(frames) // 2].quantize(colors=128, method=Image.Quantize.MEDIANCUT)
    q = [f.quantize(palette=pal, dither=Image.Dither.NONE) for f in frames]
    dur = [max(60, times[i + 1] - times[i]) if i + 1 < len(times) else 1800 for i in range(len(q))]
    out = os.path.join(OUT, f"{name}.gif")
    q[0].save(out, save_all=True, append_images=q[1:], duration=dur, loop=0, optimize=True, disposal=1)
    print(name, len(q), "frames", round(os.path.getsize(out) / 1024), "KB", f"{sum(dur)/1000:.1f}s")

# phone collage: console, menu, chart, settings side by side
shots = [os.path.join(FR, n + ".png") for n in ("mobile-console", "mobile-menu", "mobile-chart", "mobile-settings")]
if all(os.path.exists(p) for p in shots):
    w, gap = 330, 16
    ims = [Image.open(p).convert("RGB") for p in shots]
    ims = [im.resize((w, round(im.height * w / im.width)), Image.LANCZOS) for im in ims]
    out = Image.new("RGBA", (len(ims) * w + (len(ims) - 1) * gap, max(i.height for i in ims)), (0, 0, 0, 0))
    for k, im in enumerate(ims):
        out.paste(im, (k * (w + gap), 0))
    out.save(os.path.join(OUT, "mobile.png"), optimize=True)
    print("mobile.png")
