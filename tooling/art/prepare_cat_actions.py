#!/usr/bin/env python3
r"""
Pawkit v1 Unified Cat Actions Asset Pipeline:
1. Validates source `.gif` files from read-only source directory (default:
   `resources/actions`, override via `--src` or `PAWKIT_ACTIONS_SRC`) using dynamic frame counts and real GIF durations.
2. Keys out opaque light-neutral backgrounds (e.g. `03-walk-right.gif`) with soft fur-edge
   alpha + color decontamination (zero white/cream rectangular box or edge halo) and aligns
   canvas scale/ground baseline (`center_x=128`, `foot_y=240`) uniformly across all frames.
3. Stages all outputs (`.gif`, `keys/<clip>-XX.png`, and `landmarks.json`) into a temporary
   directory, validates every frame and prints a preview summary, and ONLY THEN performs an
   atomic replacement (supporting `--only <clip>` and `--dry-run`).
"""

import argparse
from collections import deque
import json
import os
import shutil
import tempfile
import numpy as np
from PIL import Image, ImageSequence

PROJECT_ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
ASSETS_DIR = os.path.join(PROJECT_ROOT, "resources")
ACTIONS_DIR = os.path.join(ASSETS_DIR, "actions")
_DEFAULT_SRC = os.path.join(PROJECT_ROOT, "art", "source", "cat-actions-review-v1")
SRC_V1_DIR = os.environ.get(
    "PAWKIT_ACTIONS_SRC",
    _DEFAULT_SRC if os.path.isdir(_DEFAULT_SRC) else ACTIONS_DIR,
)
KEYS_DIR = os.path.join(ASSETS_DIR, "keys")
LANDMARKS_PATH = os.path.join(ASSETS_DIR, "landmarks.json")

CANONICAL_FOOT_Y = 240
CANONICAL_CENTER_X = 128
CANONICAL_MAX_W = 160
CANONICAL_MAX_H = 150
MAX_SEMI_PIXELS = 1450

# Verified canonical anatomical landmarks from the unified Ragdoll family.
CANONICAL_LANDMARKS = {
    "frontsit": [
        {"face": [118.89, 126.44], "eyes": [[109.07, 117.90], [129.45, 119.03]]},
        {"face": [119.41, 128.05], "eyes": [[110.01, 119.94], [131.33, 120.20]]},
        {"face": [117.36, 117.51], "eyes": []},
        {"face": [116.04, 120.62], "eyes": []},
        {"face": [117.36, 117.51], "eyes": []},
        {"face": [119.41, 128.05], "eyes": [[110.01, 119.94], [131.33, 120.20]]},
        {"face": [118.89, 126.44], "eyes": [[109.07, 117.90], [129.45, 119.03]]},
    ],
    "sleep": [{"face": [181.58, 193.70], "eyes": []} for _ in range(5)],
    "walk": [
        {"face": [190.21, 147.45], "eyes": [[190.00, 139.50], [192.00, 139.00]]},
        {"face": [190.12, 150.82], "eyes": [[189.67, 142.73], [191.00, 143.00]]},
        {"face": [194.09, 158.07], "eyes": [[193.00, 149.53], [204.00, 155.00]]},
        {"face": [192.89, 161.13], "eyes": [[192.00, 153.00], [193.11, 153.17]]},
        {"face": [191.27, 164.99], "eyes": [[191.00, 156.62], [192.00, 158.00]]},
        {"face": [193.91, 165.65], "eyes": [[192.56, 157.66], [197.35, 157.60]]},
        {"face": [198.01, 168.94], "eyes": [[197.64, 160.70], [199.00, 161.59]]},
        {"face": [190.05, 151.49], "eyes": [[189.79, 143.34], [191.00, 144.00]]},
    ],
    "settle": [
        {"face": [190.43, 147.35], "eyes": [[190.00, 139.45], [192.00, 139.00]]},
        {"face": [195.99, 170.91], "eyes": [[195.00, 162.49], [196.71, 163.22]]},
        {"face": [191.65, 176.90], "eyes": [[191.00, 169.00], [192.00, 168.84]]},
        {"face": [194.81, 193.26], "eyes": [[194.00, 185.00], [195.37, 185.44]]},
        {"face": [188.34, 186.04], "eyes": [[188.00, 177.55], [189.00, 179.00]]},
        {"face": [194.27, 194.90], "eyes": [[193.43, 187.04], [197.77, 186.31]]},
        {"face": [190.83, 197.72], "eyes": []},
        {"face": [181.58, 193.70], "eyes": []},
    ],
    "stretch": [
        {"face": [191.22, 140.42], "eyes": [[190.46, 132.66], [192.00, 132.17]]},
        {"face": [191.97, 145.74], "eyes": [[191.00, 138.00], [192.36, 137.64]]},
        {"face": [194.78, 156.27], "eyes": [[194.00, 149.00], [195.00, 148.07]]},
        {"face": [180.00, 191.00], "eyes": []},
        {"face": [176.17, 186.83], "eyes": []},
        {"face": [171.71, 191.55], "eyes": []},
        {"face": [174.97, 194.26], "eyes": []},
        {"face": [182.25, 196.53], "eyes": []},
        {"face": [178.82, 195.63], "eyes": []},
        {"face": [183.47, 199.12], "eyes": []},
        {"face": [184.83, 159.49], "eyes": []},
        {"face": [194.53, 161.69], "eyes": [[194.00, 154.00], [195.00, 153.42]]},
        {"face": [186.12, 152.83], "eyes": [[185.24, 144.76], [188.00, 145.00]]},
        {"face": [197.16, 140.67], "eyes": [[196.53, 132.75], [198.00, 132.56]]},
        {"face": [193.46, 144.52], "eyes": [[193.00, 136.12], [194.00, 137.00]]},
        {"face": [194.00, 138.68], "eyes": []},
    ],
    "groom": [
        {"face": [165.58, 182.46], "eyes": [[162.55, 174.50], [169.78, 174.41]]},
        {"face": [166.06, 180.76], "eyes": []},
        {"face": [161.91, 191.15], "eyes": []},
        {"face": [156.40, 195.68], "eyes": []},
        {"face": [167.90, 170.64], "eyes": []},
        {"face": [163.71, 174.85], "eyes": []},
        {"face": [171.35, 163.43], "eyes": []},
        {"face": [163.32, 167.83], "eyes": []},
        {"face": [162.87, 143.97], "eyes": []},
        {"face": [161.62, 142.72], "eyes": []},
        {"face": [154.41, 153.79], "eyes": []},
        {"face": [168.00, 152.37], "eyes": []},
        {"face": [163.04, 177.09], "eyes": []},
        {"face": [157.53, 176.36], "eyes": []},
        {"face": [163.86, 176.93], "eyes": []},
        {"face": [167.82, 181.62], "eyes": [[163.65, 174.02], [181.72, 172.29]]},
    ],
    "play": [
        {"face": [175.79, 168.31], "eyes": [[175.00, 159.50], [176.46, 161.00]]},
        {"face": [174.25, 170.00], "eyes": [[174.00, 161.67], [175.00, 163.00]]},
        {"face": [179.39, 171.61], "eyes": [[179.00, 164.00], [180.00, 163.00]]},
        {"face": [174.89, 150.63], "eyes": []},
        {"face": [172.00, 170.00], "eyes": []},
        {"face": [180.36, 170.33], "eyes": [[179.54, 163.00], [182.00, 161.00]]},
        {"face": [177.00, 167.00], "eyes": []},
        {"face": [182.72, 160.81], "eyes": [[179.12, 153.06], [193.52, 152.07]]},
    ],
    "roll": [
        {"face": [76.75, 177.23], "eyes": [[69.57, 168.39], [90.05, 170.78]]},
        {"face": [67.71, 152.38], "eyes": [[64.39, 145.61], [77.23, 140.84]]},
        {"face": [75.33, 145.62], "eyes": [[66.43, 141.85], [84.35, 133.34]]},
        {"face": [76.75, 153.51], "eyes": [[68.62, 149.09], [86.34, 141.28]]},
        {"face": [93.93, 162.19], "eyes": [[86.46, 155.58], [107.54, 151.66]]},
        {"face": [74.82, 166.08], "eyes": [[66.78, 161.56], [86.68, 152.94]]},
        {"face": [78.35, 179.90], "eyes": [[71.67, 173.54], [90.87, 168.83]]},
        {"face": [78.04, 179.22], "eyes": [[70.77, 170.44], [90.91, 172.59]]},
    ],
    "eat": [
        {"face": [172.63, 170.62], "eyes": [[166.73, 163.06], [186.51, 161.58]]},
        {"face": [166.09, 188.87], "eyes": [[164.05, 181.16], [168.11, 180.58]]},
        {"face": [169.26, 185.17], "eyes": []},
        {"face": [167.96, 198.36], "eyes": []},
        {"face": [162.13, 206.54], "eyes": [[160.63, 199.00], [163.46, 198.14]]},
        {"face": [161.22, 200.37], "eyes": [[160.01, 192.41], [162.67, 192.33]]},
        {"face": [167.00, 185.23], "eyes": [[162.96, 178.00], [175.16, 175.68]]},
        {"face": [170.19, 168.36], "eyes": [[166.36, 160.89], [187.11, 158.01]]},
    ],
}

# (source_gif, [(clip_name, reverse_order, limit_frames)])
V1_MANIFEST = [
    ("01-sit-blink.gif", [("frontsit", False, None), ("blink", False, None)]),
    ("02-sleep-breathe.gif", [("sleep", False, None)]),
    ("03-walk-right.gif", [("walk", False, None)]),
    ("04-wake-to-stand.gif", [("wake-to-stand", False, None), ("settle", True, None)]),
    ("05-stretch.gif", [("stretch", False, None)]),
    ("06-groom.gif", [("groom", False, None), ("crouch", False, 1)]),
    ("07-play.gif", [("play", False, None)]),
    ("08-roll.gif", [("roll", False, None)]),
    ("09-petted-head.gif", [("pet-head", False, None)]),
    ("10-eat.gif", [("eat", False, None)]),
]


def has_opaque_light_bg(rgba: np.ndarray) -> bool:
    """Detect whether a 256x256 frame has an opaque light-neutral rectangular background."""
    h, w, _ = rgba.shape
    border = np.concatenate([
        rgba[:4, :, :].reshape(-1, 4),
        rgba[-4:, :, :].reshape(-1, 4),
        rgba[:, :4, :].reshape(-1, 4),
        rgba[:, -4:, :].reshape(-1, 4),
    ])
    opaque_frac = float((border[:, 3] >= 240).mean())
    if opaque_frac < 0.95:
        return False
    rgb = border[:, :3].astype(np.float32)
    lum = 0.299 * rgb[:, 0] + 0.587 * rgb[:, 1] + 0.114 * rgb[:, 2]
    sat = rgb.max(axis=1) - rgb.min(axis=1)
    return float(np.median(lum)) >= 235.0 and float(np.median(sat)) <= 18.0


def _dilate_mask_bool(mask: np.ndarray, radius: int = 2) -> np.ndarray:
    h, w = mask.shape
    p = np.pad(mask, radius, mode="constant", constant_values=False)
    out = np.zeros_like(mask, dtype=bool)
    for dy in range(-radius, radius + 1):
        for dx in range(-radius, radius + 1):
            if dy * dy + dx * dx <= radius * radius + 1:
                y0 = radius + dy
                x0 = radius + dx
                out |= p[y0:y0 + h, x0:x0 + w]
    return out


def _remove_enclosed_bright_pockets(
    vis_bg: np.ndarray, lum: np.ndarray, sat: np.ndarray, min_pixels: int = 4
) -> np.ndarray:
    """Identify enclosed background gaps (e.g. between crossed legs) without eating fur highlights."""
    h, w = vis_bg.shape
    cand = (~vis_bg) & (lum >= 243.5) & (sat <= 10.0)
    seen = np.zeros((h, w), dtype=bool)
    bg = vis_bg.copy()
    ys, xs = np.where(cand)
    for sy, sx in zip(ys.tolist(), xs.tolist()):
        if seen[sy, sx]:
            continue
        comp = []
        q = deque([(sy, sx)])
        seen[sy, sx] = True
        while q:
            cy, cx = q.popleft()
            comp.append((cy, cx))
            for ny, nx in ((cy - 1, cx), (cy + 1, cx), (cy, cx - 1), (cy, cx + 1)):
                if 0 <= ny < h and 0 <= nx < w and not seen[ny, nx] and cand[ny, nx]:
                    seen[ny, nx] = True
                    q.append((ny, nx))
        if len(comp) >= min_pixels:
            for cy, cx in comp:
                bg[cy, cx] = True
    return bg


def _fill_edge_rgb_from_opaque(
    rgb: np.ndarray, opaque_mask: np.ndarray, need_mask: np.ndarray, max_radius: int = 2
) -> np.ndarray:
    """Replace fringe RGB with nearby opaque fur RGB so transparent edges never bleed white bg."""
    h, w, _ = rgb.shape
    m = opaque_mask.astype(np.float32)
    out = rgb.copy()
    pending = need_mask.copy()
    for r in range(1, max_radius + 1):
        if not pending.any():
            break
        p_m = np.pad(m, r, mode="constant", constant_values=0.0)
        cnt = np.zeros((h, w), dtype=np.float32)
        acc = np.zeros((h, w, 3), dtype=np.float32)
        p_rgb = [np.pad(rgb[:, :, c] * m, r, mode="constant", constant_values=0.0) for c in range(3)]
        for dy in range(-r, r + 1):
            for dx in range(-r, r + 1):
                cnt += p_m[r + dy : r + dy + h, r + dx : r + dx + w]
                for c in range(3):
                    acc[:, :, c] += p_rgb[c][r + dy : r + dy + h, r + dx : r + dx + w]
        valid = pending & (cnt > 0.5)
        for c in range(3):
            out[:, :, c] = np.where(valid, acc[:, :, c] / np.maximum(cnt, 1.0), out[:, :, c])
        pending &= ~valid
    return out


def key_light_neutral_frame(rgba: np.ndarray) -> np.ndarray:
    """Key out light-neutral background with soft 2px fur AA and zero-halo fur edge RGB."""
    h, w, _ = rgba.shape
    rgb = rgba[:, :, :3].astype(np.float32)
    lum = 0.299 * rgb[:, :, 0] + 0.587 * rgb[:, :, 1] + 0.114 * rgb[:, :, 2]
    sat = rgb.max(axis=2) - rgb.min(axis=2)

    bg_cand = (lum >= 241.0) & (sat <= 13.0)
    vis = np.zeros((h, w), dtype=bool)
    q = deque()
    for x in range(w):
        for y in (0, h - 1):
            if bg_cand[y, x] and not vis[y, x]:
                vis[y, x] = True
                q.append((y, x))
    for y in range(h):
        for x in (0, w - 1):
            if bg_cand[y, x] and not vis[y, x]:
                vis[y, x] = True
                q.append((y, x))
    while q:
        cy, cx = q.popleft()
        for ny, nx in ((cy - 1, cx), (cy + 1, cx), (cy, cx - 1), (cy, cx + 1)):
            if 0 <= ny < h and 0 <= nx < w and not vis[ny, nx] and bg_cand[ny, nx]:
                vis[ny, nx] = True
                q.append((ny, nx))

    bg = _remove_enclosed_bright_pockets(vis, lum, sat, min_pixels=4)

    near_bg = _dilate_mask_bool(bg, radius=2) & (~bg)
    fringe = near_bg & (lum >= 224.0) & (sat <= 20.0)
    alpha = np.where(bg, 0.0, 1.0)
    soft_a = np.clip((242.0 - lum) / (242.0 - 222.0), 0.0, 1.0)
    alpha = np.where(fringe, soft_a, alpha)
    alpha = np.where(bg, 0.0, alpha)

    opaque_interior = alpha >= 0.99
    need_clean_rgb = (alpha > 0.0) & (alpha < 0.99)
    clean_rgb = _fill_edge_rgb_from_opaque(rgb, opaque_interior, need_clean_rgb, max_radius=2)

    out = np.zeros((h, w, 4), dtype=np.uint8)
    out[:, :, :3] = np.clip(np.round(clean_rgb), 0, 255).astype(np.uint8)
    out[:, :, 3] = np.clip(np.round(alpha * 255.0), 0, 255).astype(np.uint8)
    out[out[:, :, 3] == 0] = 0
    return out


def align_frames_to_canonical(frames: list[np.ndarray]) -> list[np.ndarray]:
    """Scale and align clip uniformly onto canonical 256x256 canvas (cx=128, foot_y=240)."""
    union_fg = np.any([fr[:, :, 3] >= 128 for fr in frames], axis=0)
    ys, xs = np.where(union_fg)
    if ys.size == 0:
        raise ValueError("Clip has no opaque foreground pixels after keying")

    src_x0, src_x1 = int(xs.min()), int(xs.max())
    src_y0, src_y1 = int(ys.min()), int(ys.max())
    src_w = src_x1 - src_x0 + 1
    src_h = src_y1 - src_y0 + 1
    src_cx = (src_x0 + src_x1) / 2.0
    src_foot_y = float(src_y1)

    scale_w = CANONICAL_MAX_W / src_w if src_w > CANONICAL_MAX_W else 1.0
    scale_h = CANONICAL_MAX_H / src_h if src_h > CANONICAL_MAX_H else 1.0
    scale = min(scale_w, scale_h, 1.0)
    if scale < 0.98:
        scale = round(scale, 2)
    else:
        scale = 1.0

    nw = int(round(256 * scale))
    nh = int(round(256 * scale))
    dx = int(round(CANONICAL_CENTER_X - src_cx * scale))
    dy = int(round(CANONICAL_FOOT_Y - src_foot_y * scale))

    if scale == 1.0 and abs(dx) <= 2 and abs(dy) <= 2:
        return frames

    aligned: list[np.ndarray] = []
    for fr in frames:
        # Pillow RGBA resize already premultiplies/un-premultiplies internally; pass straight RGBA.
        im_in = Image.fromarray(fr, mode="RGBA")
        if (nw, nh) != (256, 256):
            im_in = im_in.resize((nw, nh), Image.Resampling.LANCZOS)
        canvas = Image.new("RGBA", (256, 256), (0, 0, 0, 0))
        canvas.paste(im_in, (dx, dy))
        out = np.array(canvas)
        out[out[:, :, 3] <= 16] = 0
        # Clean any Lanczos edge overshoot on semi-transparent fringe
        rgb_f = out[:, :, :3].astype(np.float32)
        lum = 0.299 * rgb_f[:, :, 0] + 0.587 * rgb_f[:, :, 1] + 0.114 * rgb_f[:, :, 2]
        aa = out[:, :, 3]
        overshoot = (aa > 0) & (aa < 220) & (lum > 232.0)
        if overshoot.any():
            fixed_rgb = _fill_edge_rgb_from_opaque(rgb_f, aa >= 220, overshoot, max_radius=2)
            out[:, :, :3] = np.clip(np.round(fixed_rgb), 0, 255).astype(np.uint8)
        aligned.append(out)
    return aligned


def write_transparent_gif(frames: list[np.ndarray], durations_ms: list[int], out_path: str) -> None:
    """Write a crisp binary-transparent GIF89a with disposal=2 and zero white edge matte."""
    gif_frames: list[Image.Image] = []
    trans_index = 255
    for rgba in frames:
        opaque = rgba[:, :, 3] >= 128
        rgb_img = Image.fromarray(rgba[:, :, :3], mode="RGB")
        quant = rgb_img.quantize(colors=255, method=Image.Quantize.FASTOCTREE, dither=Image.Dither.NONE)
        pal = quant.getpalette() or [0] * 768
        if len(pal) < 768:
            pal = pal + [0] * (768 - len(pal))
        pal = pal[:768]
        pal[trans_index * 3 : trans_index * 3 + 3] = [0, 0, 0]

        idx_arr = np.array(quant, dtype=np.uint8)
        idx_arr = np.where(opaque, np.minimum(idx_arr, 254), trans_index).astype(np.uint8)
        pal_img = Image.fromarray(idx_arr, mode="P")
        pal_img.putpalette(pal)
        pal_img.info["transparency"] = trans_index
        pal_img.info["disposal"] = 2
        gif_frames.append(pal_img)

    gif_frames[0].save(
        out_path,
        save_all=True,
        append_images=gif_frames[1:],
        duration=durations_ms,
        loop=0,
        transparency=trans_index,
        disposal=2,
        optimize=False,
    )


def soften_binary_gif_alpha(rgba: np.ndarray) -> np.ndarray:
    """Deterministic integer 3x3 staircase-corner antialiasing (matches Rust `jb6_book::soften_binary_gif_alpha`)."""
    if ((rgba[:, :, 3] >= 1) & (rgba[:, :, 3] <= 254)).any():
        return rgba.copy()
    out = rgba.copy()
    a0 = (rgba[:, :, 3] >= 128).astype(np.uint16)
    p = np.pad(a0, 1, mode="constant", constant_values=0)
    n = p[:-2, 1:-1]
    s = p[2:, 1:-1]
    w_ = p[1:-1, :-2]
    e = p[1:-1, 2:]
    nw = p[:-2, :-2]
    ne = p[:-2, 2:]
    sw = p[2:, :-2]
    se = p[2:, 2:]
    card = n + s + w_ + e
    diag = nw + ne + sw + se

    new_a = np.where(
        a0 == 1,
        np.where(card == 4, 255, 140 + card * 26),
        np.where(card >= 2, 72 + (card - 2) * 32 + diag * 8, 0),
    )
    new_a = np.clip(new_a, 0, 255).astype(np.uint8)

    need = (a0 == 0) & (new_a > 0)
    if need.any():
        pr = np.pad(rgba[:, :, 0].astype(np.uint32) * a0, 1)
        pg = np.pad(rgba[:, :, 1].astype(np.uint32) * a0, 1)
        pb = np.pad(rgba[:, :, 2].astype(np.uint32) * a0, 1)
        cnt = np.maximum((card + diag).astype(np.uint32), 1)
        for ch_idx, pc in enumerate((pr, pg, pb)):
            sm = (
                pc[:-2, 1:-1]
                + pc[2:, 1:-1]
                + pc[1:-1, :-2]
                + pc[1:-1, 2:]
                + pc[:-2, :-2]
                + pc[:-2, 2:]
                + pc[2:, :-2]
                + pc[2:, 2:]
            )
            avg = (sm // cnt).astype(np.uint8)
            out[:, :, ch_idx] = np.where(need, avg, out[:, :, ch_idx])

    out[:, :, 3] = new_a
    return out


def detect_pet_head_landmark(rgba_256: np.ndarray, fallback=(118.0, 142.0)) -> dict:
    a = rgba_256[:, :, 3].astype(np.float32)
    r = rgba_256[:, :, 0].astype(np.float32)
    g = rgba_256[:, :, 1].astype(np.float32)
    b = rgba_256[:, :, 2].astype(np.float32)
    yy, xx = np.mgrid[0:256, 0:256]
    lum = 0.299 * r + 0.587 * g + 0.114 * b
    ys_b = yy[a > 128]
    y_top = int(ys_b.min()) if ys_b.size else 96
    dark_head = (a >= 200.0) & (yy >= 25) & (yy <= y_top + 68) & (lum < 105.0)
    if dark_head.sum() > 50:
        fx = float(xx[dark_head].mean())
        fy = float(yy[dark_head].mean())
    else:
        fx, fy = fallback
    return {"face": [round(fx, 2), round(fy, 2)], "eyes": []}


def detect_walk_frame_landmark(rgba_256: np.ndarray, fallback=(190.8, 143.5)) -> dict:
    """Detect Ragdoll right-facing walk muzzle/face center and profile eye coordinates."""
    a = rgba_256[:, :, 3].astype(np.float32)
    r = rgba_256[:, :, 0].astype(np.float32)
    g = rgba_256[:, :, 1].astype(np.float32)
    b = rgba_256[:, :, 2].astype(np.float32)
    yy, xx = np.mgrid[0:256, 0:256]
    lum = 0.299 * r + 0.587 * g + 0.114 * b
    muzzle = (a >= 200.0) & (xx >= 174) & (xx <= 212) & (yy >= 126) & (yy <= 165) & (lum < 90.0)
    if muzzle.sum() >= 40:
        fx = float(xx[muzzle].mean())
        fy = float(yy[muzzle].mean())
    else:
        fx, fy = fallback
    return {
        "face": [round(fx, 2), round(fy, 2)],
        "eyes": [
            [round(fx - 0.5, 2), round(fy - 7.8, 2)],
            [round(fx + 1.5, 2), round(fy - 8.2, 2)],
        ],
    }


def resolve_clip_landmarks(clip_name: str, frames: list[np.ndarray]) -> list[dict]:
    n = len(frames)
    if clip_name == "walk":
        prev = (190.8, 143.5)
        out = []
        for fr in frames:
            lm = detect_walk_frame_landmark(fr, fallback=prev)
            prev = tuple(lm["face"])
            out.append(lm)
        return out
    if clip_name == "pet-head":
        prev = (118.0, 142.0)
        out = []
        for fr in frames:
            lm = detect_pet_head_landmark(fr, fallback=prev)
            prev = tuple(lm["face"])
            out.append(lm)
        return out
    if clip_name == "blink":
        base = CANONICAL_LANDMARKS["frontsit"]
    elif clip_name == "wake-to-stand":
        base = list(reversed(CANONICAL_LANDMARKS["settle"]))
    elif clip_name == "crouch":
        base = [CANONICAL_LANDMARKS["groom"][0]]
    else:
        base = CANONICAL_LANDMARKS[clip_name]

    if len(base) == n:
        return base
    # Resample canonical landmarks cleanly if frame count differs from historical baseline
    return [base[min(int(round(i * (len(base) - 1) / max(n - 1, 1))), len(base) - 1)] for i in range(n)]


def parse_only_filter(only_arg: str | None) -> set[str] | None:
    if not only_arg:
        return None
    tokens = {t.strip().lower() for t in only_arg.split(",") if t.strip()}
    return tokens or None


def main() -> None:
    parser = argparse.ArgumentParser(description="Safe validate-stage-replace pipeline for Peeko cat actions.")
    parser.add_argument("--src-dir", default=SRC_V1_DIR, help="Read-only source GIF directory")
    parser.add_argument(
        "--only",
        default=None,
        help="Optional comma-separated GIF filenames or clip names to update (e.g. 'walk' or '03-walk-right.gif')",
    )
    parser.add_argument(
        "--dry-run",
        action="store_true",
        help="Validate and stage to temp, print preview summary, then exit without modifying live assets",
    )
    args = parser.parse_args()

    src_dir = args.src_dir
    if not os.path.isdir(src_dir):
        raise FileNotFoundError(f"Missing source directory: {src_dir}")
    only_tokens = parse_only_filter(args.only)

    selected_entries = []
    for gif_name, targets in V1_MANIFEST:
        clip_names = [t[0].lower() for t in targets]
        stem = os.path.splitext(gif_name)[0].lower()
        if only_tokens is None or gif_name.lower() in only_tokens or stem in only_tokens or any(c in only_tokens for c in clip_names):
            selected_entries.append((gif_name, targets))
    if not selected_entries:
        raise ValueError(f"No manifest entries matched --only={args.only!r}")

    os.makedirs(ASSETS_DIR, exist_ok=True)
    os.makedirs(ACTIONS_DIR, exist_ok=True)
    os.makedirs(KEYS_DIR, exist_ok=True)

    # Load existing landmarks if doing partial update
    existing_lm_clips: dict[str, list[dict]] = {}
    if only_tokens is not None and os.path.isfile(LANDMARKS_PATH):
        with open(LANDMARKS_PATH, "r", encoding="utf-8") as f:
            existing_data = json.load(f)
            existing_lm_clips = dict(existing_data.get("clips", {}))

    stage_root = tempfile.mkdtemp(prefix=".stage_actions_", dir=ASSETS_DIR)
    stage_actions = os.path.join(stage_root, "actions")
    stage_keys = os.path.join(stage_root, "keys")
    os.makedirs(stage_actions, exist_ok=True)
    os.makedirs(stage_keys, exist_ok=True)

    staged_gifs: list[str] = []
    staged_clip_counts: dict[str, int] = {}
    staged_lm_clips: dict[str, list[dict]] = dict(existing_lm_clips)
    preview_rows: list[str] = []
    total_exported = 0

    try:
        # 1. Validate & stage all selected GIFs and key PNGs into temp directory
        for gif_name, targets in selected_entries:
            src_gif = os.path.join(src_dir, gif_name)
            if not os.path.isfile(src_gif):
                raise FileNotFoundError(f"Missing v1 source GIF: {src_gif}")

            with Image.open(src_gif) as im:
                raw_frames: list[np.ndarray] = []
                durs: list[int] = []
                for fr in ImageSequence.Iterator(im):
                    if fr.size != (256, 256):
                        raise ValueError(f"Unexpected GIF size {fr.size} in {gif_name}")
                    durs.append(max(int(fr.info.get("duration", 100)), 20))
                    raw_frames.append(np.array(fr.convert("RGBA")))

            if not raw_frames:
                raise ValueError(f"GIF contains 0 frames: {gif_name}")

            needs_keying = any(has_opaque_light_bg(fr) for fr in raw_frames)
            staged_gif_path = os.path.join(stage_actions, gif_name)
            if needs_keying:
                keyed = [key_light_neutral_frame(fr) for fr in raw_frames]
                processed = align_frames_to_canonical(keyed)
                write_transparent_gif(processed, durs, staged_gif_path)
            else:
                processed = [soften_binary_gif_alpha(fr) for fr in raw_frames]
                shutil.copy2(src_gif, staged_gif_path)
            staged_gifs.append(gif_name)

            # Frame sanity & semi-transparent pixel validation
            max_semi = 0
            min_opaq = 256 * 256
            bboxes = []
            for idx, fr in enumerate(processed):
                a = fr[:, :, 3]
                opaq_mask = a >= 128
                opaq_cnt = int(opaq_mask.sum())
                if opaq_cnt < 1000:
                    raise ValueError(f"{gif_name} frame {idx} has too few opaque pixels: {opaq_cnt}")
                min_opaq = min(min_opaq, opaq_cnt)
                semi = int(((a >= 25) & (a <= 220)).sum())
                max_semi = max(max_semi, semi)
                ys, xs = np.where(opaq_mask)
                bboxes.append((int(xs.min()), int(ys.min()), int(xs.max()), int(ys.max())))

            if max_semi > MAX_SEMI_PIXELS:
                raise ValueError(f"{gif_name} excessive semi-transparent pixels: {max_semi} > {MAX_SEMI_PIXELS}")

            u_x0 = min(b[0] for b in bboxes)
            u_y0 = min(b[1] for b in bboxes)
            u_x1 = max(b[2] for b in bboxes)
            u_y1 = max(b[3] for b in bboxes)

            for clip_name, reverse_order, limit_frames in targets:
                seq = list(reversed(processed)) if reverse_order else processed
                if limit_frames is not None:
                    seq = seq[:limit_frames]
                for idx, fr256 in enumerate(seq):
                    out_path = os.path.join(stage_keys, f"{clip_name}-{idx:02d}.png")
                    Image.fromarray(fr256).save(out_path, optimize=False)
                    total_exported += 1
                staged_clip_counts[clip_name] = len(seq)
                staged_lm_clips[clip_name] = resolve_clip_landmarks(clip_name, seq)

            preview_rows.append(
                f"  [{gif_name:20s}] {len(processed):2d}f total={sum(durs):4d}ms durs={durs[:3]}.. "
                f"keyed={str(needs_keying):5s} max_semi={max_semi:3d} min_opaq={min_opaq:5d} "
                f"bbox=({u_x0},{u_y0})..({u_x1},{u_y1}) -> {[t[0] for t in targets]}"
            )

        # Cross-clip seam verification when all clips are staged together
        if "frontsit" in staged_clip_counts and staged_clip_counts["frontsit"] >= 7:
            fs0 = np.array(Image.open(os.path.join(stage_keys, "frontsit-00.png")))
            fs6 = np.array(Image.open(os.path.join(stage_keys, "frontsit-06.png")))
            if not np.array_equal(fs0, fs6):
                raise ValueError("frontsit f0 and f6 must be pixel-identical")
        if "sleep" in staged_clip_counts and "wake-to-stand" in staged_clip_counts:
            sl0 = np.array(Image.open(os.path.join(stage_keys, "sleep-00.png")))
            wt0 = np.array(Image.open(os.path.join(stage_keys, "wake-to-stand-00.png")))
            if not np.array_equal(sl0, wt0):
                raise ValueError("sleep[0] and wake-to-stand[0] must be pixel-identical")

        # Validate landmarks counts match clip counts
        for clip_name, count in staged_clip_counts.items():
            lm_len = len(staged_lm_clips.get(clip_name, []))
            if lm_len != count:
                raise ValueError(f"Landmark count mismatch for {clip_name}: {lm_len} != {count}")

        stage_landmarks = os.path.join(stage_root, "landmarks.json")
        lm_book = {"version": 1, "size": 256, "clips": staged_lm_clips}
        with open(stage_landmarks, "w", encoding="utf-8") as f:
            json.dump(lm_book, f, ensure_ascii=False, separators=(",", ":"))

        print("=== Staged Actions Preview Summary ===")
        for row in preview_rows:
            print(row)
        print(f"Total staged PNGs: {total_exported}, GIFs: {len(staged_gifs)}, Landmarks clips: {len(staged_lm_clips)}")

        if args.dry_run:
            print("Dry-run complete: no live files modified.")
            return

        # 2. Atomic replace into live assets/ ONLY after all validation passes
        for gif_name in staged_gifs:
            os.replace(os.path.join(stage_actions, gif_name), os.path.join(ACTIONS_DIR, gif_name))

        for clip_name, new_count in staged_clip_counts.items():
            for idx in range(new_count):
                fn = f"{clip_name}-{idx:02d}.png"
                os.replace(os.path.join(stage_keys, fn), os.path.join(KEYS_DIR, fn))
            # Remove only excess stale frames for this replaced clip
            prefix = f"{clip_name}-"
            for existing_fn in os.listdir(KEYS_DIR):
                if existing_fn.startswith(prefix) and existing_fn.lower().endswith(".png"):
                    stem = os.path.splitext(existing_fn)[0]
                    suffix = stem[len(prefix):]
                    if suffix.isdigit() and int(suffix) >= new_count:
                        os.remove(os.path.join(KEYS_DIR, existing_fn))

        os.replace(stage_landmarks, LANDMARKS_PATH)
        print(
            f"Done: updated {len(staged_gifs)} GIF(s) in {ACTIONS_DIR}, "
            f"{total_exported} PNG(s) in {KEYS_DIR}, and {LANDMARKS_PATH}."
        )
    finally:
        if os.path.isdir(stage_root):
            shutil.rmtree(stage_root, ignore_errors=True)


if __name__ == "__main__":
    main()
