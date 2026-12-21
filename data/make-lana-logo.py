#!/usr/bin/env python3
# Draws data/lana.svg, Lana's logo: Lana, a white Maltese, lying on a woolly
# moon, as in a photo of her (2023-02-28): front legs stretched out, head
# up, floppy wavy ears, dark eyes, black nose. The pair of Luna's logo
# (data/luna.svg): the same tile, sky and stars, the crescent tilted the
# other way. Run: python3 data/make-lana-logo.py [output.svg]
import math, random
random.seed(5)

def scallops(cx, cy, rx, ry, n, amp, a0=0.0, a1=2 * math.pi, closed=True, rot=0.0):
    """A soft fur outline: n round bumps of about `amp` around an ellipse."""
    cr, sr = math.cos(rot), math.sin(rot)
    def at(t, extra=0.0):
        x, y = (rx + extra) * math.cos(t), (ry + extra) * math.sin(t)
        return (cx + x * cr - y * sr, cy + x * sr + y * cr)
    ts = [a0 + (a1 - a0) * i / n for i in range(n + 1)]
    x, y = at(ts[0])
    d = [f"M{x:.1f} {y:.1f}"]
    for i in range(n):
        t0, t1 = ts[i], ts[i + 1]
        a = amp * (0.75 + 0.5 * random.random())
        c1, c2, e = at(t0 + (t1 - t0) * 0.15, a * 1.6), at(t0 + (t1 - t0) * 0.85, a * 1.6), at(t1)
        d.append(f"C{c1[0]:.1f} {c1[1]:.1f} {c2[0]:.1f} {c2[1]:.1f} {e[0]:.1f} {e[1]:.1f}")
    if closed:
        d.append("Z")
    return " ".join(d)

# The moon's hollow (after the -45 degree tilt) is a circle at (111, 111),
# r 80: its floor is y = 111 + sqrt(80^2 - (x - 111)^2), lowest at x 111.
def curls(points, r=2.6, color="#ddd3c4", w=1.1):
    """Little open curls, the texture of wool, at each (x, y, turn)."""
    out = []
    for x, y, t in points:
        a0, a1 = t, t + 4.4
        x0, y0 = x + r * math.cos(a0), y + r * math.sin(a0)
        x1, y1 = x + r * math.cos(a1), y + r * math.sin(a1)
        out.append(f'<path d="M{x0:.1f} {y0:.1f} A{r} {r} 0 1 1 {x1:.1f} {y1:.1f}"/>')
    return f'<g fill="none" stroke="{color}" stroke-width="{w}" stroke-linecap="round">' + "".join(out) + "</g>"

def moon_curls():
    """Curls of wool on the moon, along its thick part (before the tilt)."""
    pts = []
    for i, deg in enumerate(range(34, 160, 16)):
        t = math.radians(deg)
        for k, r in enumerate((73,)):
            x, y = 128 + r * math.cos(t + 0.1 * k), 140 + r * math.sin(t + 0.1 * k)
            # only inside the crescent: outside the hollow's circle, with room
            if math.hypot(x - 128, y - 104) > 86:
                pts.append((x, y, i * 1.7 + k * 2.3))
    return curls(pts, r=3.4, color="#d6b766", w=1.5)

def floor(x):
    return 111 + math.sqrt(80 * 80 - (x - 111) ** 2)

H = (138, 134)  # the head's centre

svg = f'''<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
  <!-- Lana, a white Maltese, lying on the moon: the pair of Luna's logo
       (same tile, sky and moon; the crescent tilted the other way).
       Made by data/make-lana-logo.py. -->
  <defs>
    <linearGradient id="sky" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#1c2c56"/>
      <stop offset="1" stop-color="#0c1631"/>
    </linearGradient>
    <linearGradient id="moon" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#fbf0c4"/>
      <stop offset="1" stop-color="#e3c672"/>
    </linearGradient>
    <mask id="crescent">
      <path d="{scallops(128, 140, 85, 85, 30, 2.6)}" fill="#fff"/>
      <path d="{scallops(128, 104, 78, 78, 26, 2.4)}" fill="#000"/>
    </mask>
    <linearGradient id="coat" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#ffffff"/>
      <stop offset="1" stop-color="#ddd4c6"/>
    </linearGradient>
    <radialGradient id="head" cx="0.42" cy="0.35" r="0.75">
      <stop offset="0" stop-color="#ffffff"/>
      <stop offset="0.75" stop-color="#f3eee6"/>
      <stop offset="1" stop-color="#ddd4c6"/>
    </radialGradient>
    <linearGradient id="ear" x1="0" y1="0" x2="0" y2="1">
      <stop offset="0" stop-color="#efe8dc"/>
      <stop offset="1" stop-color="#d8ccb9"/>
    </linearGradient>
    <radialGradient id="nose" cx="0.4" cy="0.3" r="0.8">
      <stop offset="0" stop-color="#5a3f37"/>
      <stop offset="0.55" stop-color="#2c1d19"/>
      <stop offset="1" stop-color="#140d0b"/>
    </radialGradient>
  </defs>

  <rect x="8" y="8" width="240" height="240" rx="56" fill="url(#sky)"/>

  <g fill="#fbf0c4">
    <circle cx="50" cy="58" r="2.2"/>
    <circle cx="206" cy="50" r="2.6"/>
    <circle cx="222" cy="104" r="1.8"/>
    <circle cx="36" cy="150" r="1.6"/>
    <circle cx="84" cy="34" r="1.4"/>
    <circle cx="180" cy="28" r="1.4"/>
    <path d="M58 92 l2.2 5.4 5.4 2.2 -5.4 2.2 -2.2 5.4 -2.2 -5.4 -5.4 -2.2 5.4 -2.2z"/>
  </g>

  <!-- crescent tilted the other way from Luna's: its hollow faces the top-left -->
  <g transform="rotate(-45 128 128)">
    <rect x="0" y="0" width="256" height="256" fill="url(#moon)" mask="url(#crescent)"/>
    {moon_curls()}
  </g>

  <g transform="translate(117 186) scale(1.32) translate(-111 -186)">
  <!-- her body, lying along the floor of the hollow -->
  <path d="{scallops(104, 171, 40, 16, 16, 1.7, rot=0.06)}" fill="url(#coat)"/>
  <!-- a hind paw tucked in -->
  <path d="{scallops(76, floor(76) - 6, 10, 5.5, 7, 1.6)}" fill="#f3eee6"/>
  <!-- the front legs, stretched out over the moon, as in the photo -->
  <g stroke-linecap="round" fill="none">
    <path d="M126 178 L158 {floor(158) - 6:.1f}" stroke="#e7e0d5" stroke-width="11"/>
    <path d="M126 178 L158 {floor(158) - 6:.1f}" stroke="#f6f2ec" stroke-width="8"/>
    <path d="M132 172 L170 {floor(170) - 6:.1f}" stroke="#e7e0d5" stroke-width="11"/>
    <path d="M132 172 L170 {floor(170) - 6:.1f}" stroke="#ffffff" stroke-width="8"/>
  </g>
  <path d="{scallops(160, floor(160) - 6, 7.5, 5, 7, 1.3, rot=-0.55)}" fill="#f7f3ed"/>
  <path d="{scallops(172, floor(172) - 6, 7.5, 5, 7, 1.3, rot=-0.75)}" fill="#ffffff"/>
  <!-- chest, under the head -->
  <path d="{scallops(H[0] - 4, 160, 18, 16, 12, 2.4)}" fill="url(#coat)"/>

  <!-- head -->
  <path d="{scallops(H[0], H[1], 22, 20, 18, 2.2)}" fill="url(#head)"/>
  <!-- ears: floppy and wavy, framing the face -->
  <path d="{scallops(H[0] - 20, H[1] + 4, 8, 15, 10, 2.2, rot=0.25)}" fill="url(#ear)"/>
  <path d="{scallops(H[0] + 20, H[1] + 4, 8, 15, 10, 2.2, rot=-0.25)}" fill="url(#ear)"/>
  <!-- fringe -->
  <path d="{scallops(H[0], H[1] - 14, 11, 5, 5, 2.0, math.pi, 2 * math.pi, closed=False)} Q{H[0]} {H[1] - 10} {H[0] - 11} {H[1] - 14} Z" fill="#ffffff"/>
  <!-- cheeks and muzzle -->
  <path d="{scallops(H[0], H[1] + 9, 14, 9, 8, 1.8, 0.2, math.pi - 0.2, closed=False)} Q{H[0]} {H[1] + 1} {H[0] + 14 * math.cos(0.2):.1f} {H[1] + 9 + 9 * math.sin(0.2):.1f} Z" fill="#fbf8f3"/>
  <ellipse cx="{H[0]}" cy="{H[1] + 9}" rx="9.5" ry="7" fill="#ffffff"/>

  <!-- eyes, dark and round -->
  <ellipse cx="{H[0] - 8.5}" cy="{H[1] - 1}" rx="4.2" ry="4.4" fill="#140d0b"/>
  <ellipse cx="{H[0] + 8.5}" cy="{H[1] - 1}" rx="4.2" ry="4.4" fill="#140d0b"/>
  <circle cx="{H[0] - 7.2}" cy="{H[1] - 2.4}" r="1.3" fill="#ffffff"/>
  <circle cx="{H[0] + 9.8}" cy="{H[1] - 2.4}" r="1.3" fill="#ffffff"/>
  <!-- the little black nose -->
  <ellipse cx="{H[0]}" cy="{H[1] + 7}" rx="5.2" ry="4.2" fill="url(#nose)"/>
  <ellipse cx="{H[0] - 1.6}" cy="{H[1] + 5.6}" rx="1.8" ry="1" fill="#9c8078" opacity="0.7"/>
  <path d="M{H[0]} {H[1] + 11} C{H[0]} {H[1] + 13.5} {H[0] - 2.5} {H[1] + 15} {H[0] - 4.5} {H[1] + 14} M{H[0]} {H[1] + 11} C{H[0]} {H[1] + 13.5} {H[0] + 2.5} {H[1] + 15} {H[0] + 4.5} {H[1] + 14}" fill="none" stroke="#6e5a52" stroke-width="1.2" stroke-linecap="round"/>
  </g>
</svg>
'''
if __name__ == "__main__":
    import os, sys
    out = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(os.path.abspath(__file__)), "lana.svg")
    with open(out, "w") as f:
        f.write(svg)
