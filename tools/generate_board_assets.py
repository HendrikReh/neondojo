#!/usr/bin/env python3
"""
Reproducible 2.5D PBR top-down asset generator for NeonDojo's 11 built-in board themes.

Generates all embedded WebP textures under `crates/neondojo-board/assets/`:
  - `boards/<theme>.webp`                   (1360x940, 2x Retina of 680x470 NATIVE_WIDTH x NATIVE_HEIGHT)
  - `checkers/<theme>-{white,black}-{0..5}.webp` (192x192 RGBA with baked directional drop shadow; disc = 84%)
  - `cubes/<theme>-{2,4,8,16,32,64}.webp`   (160x160 RGBA with baked resting drop shadow; cube body = 74%)
  - `dice/<theme>-{white,black}-{1..6}.webp` (128x128 RGBA upright with baked resting shadow; die body = 74%)

All 11 themes share a single overhead top-left studio lighting rig so mixing and
matching board, checker, cube, and dice themes stays physically coherent.

Requires: numpy, ImageMagick (`magick`), and `cwebp`.
"""

from __future__ import annotations

import argparse
import concurrent.futures
import math
import os
import struct
import subprocess
import tempfile
import time
import zlib
from pathlib import Path

import numpy as np

REPO_ROOT = Path(__file__).resolve().parent.parent
ASSETS_DIR = REPO_ROOT / "crates" / "neondojo-board" / "assets"

# Exact NeonDojo built-in geometry (mirrors crates/neondojo-board/src/geometry.rs)
SCALE = 2.0
BW_LOG = 680.0
BH_LOG = 470.0
W = int(BW_LOG * SCALE)  # 1360
H = int(BH_LOG * SCALE)  # 940

NATIVE_SCALE = 680.0 / 1490.0
CHECKER_D = 84.0 * NATIVE_SCALE * SCALE
POINT_PITCH = 90.0 * NATIVE_SCALE * SCALE
FIELD_W = 13.0 * POINT_PITCH
FIELD_X = (W - FIELD_W) / 2.0
FIELD_Y = 28.0 * SCALE
FIELD_H = 414.0 * SCALE
BAR_X = W / 2.0 - POINT_PITCH / 2.0
BAR_W = POINT_PITCH
LEFT_TRAY_X = (FIELD_X - POINT_PITCH) / 2.0
RIGHT_TRAY_X = FIELD_X + FIELD_W + (FIELD_X - POINT_PITCH) / 2.0
TRAY_W = POINT_PITCH

# Sprite body fractions (shared with Rust rendering in crates/neondojo-board/src/view.rs)
CHECKER_BODY_FRAC = 0.84   # disc diameter / canvas width
CUBE_BODY_FRAC = 0.74      # cube side / canvas width
DIE_BODY_FRAC = 0.74       # die side / canvas width

CUBE_VALUES = (2, 4, 8, 16, 32, 64)
CUBE_ADJACENT = {2: "4", 4: "8", 8: "16", 16: "32", 32: "64", 64: "32"}

FONT_GEORGIA_BOLD = "/System/Library/Fonts/Supplemental/Georgia Bold.ttf"
FONT_BASKERVILLE = "/System/Library/Fonts/Supplemental/Baskerville.ttc"
FONT_HELVETICA = "/System/Library/Fonts/HelveticaNeue.ttc"


def write_png_rgb(path: str, rgb_u8: np.ndarray) -> None:
    h, w, c = rgb_u8.shape
    assert c == 3 and rgb_u8.dtype == np.uint8
    raw = np.concatenate([np.zeros((h, 1), dtype=np.uint8), rgb_u8.reshape(h, w * 3)], axis=1).tobytes()
    _write_png_bytes(path, w, h, 2, raw)


def write_png_rgba(path: str, rgba_u8: np.ndarray) -> None:
    h, w, c = rgba_u8.shape
    assert c == 4 and rgba_u8.dtype == np.uint8
    raw = np.concatenate([np.zeros((h, 1), dtype=np.uint8), rgba_u8.reshape(h, w * 4)], axis=1).tobytes()
    _write_png_bytes(path, w, h, 6, raw)


def _write_png_bytes(path: str, w: int, h: int, color_type: int, raw: bytes) -> None:
    compressed = zlib.compress(raw, level=4)

    def chunk(tag: bytes, data: bytes) -> bytes:
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)

    ihdr = struct.pack(">IIBBBBB", w, h, 8, color_type, 0, 0, 0)
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr) + chunk(b"IDAT", compressed) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(png)


def save_webp(out_path: Path, arr_u8: np.ndarray, quality: int = 86, alpha_quality: int = 96) -> None:
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.NamedTemporaryFile(suffix=".png", delete=False) as tf:
        tmp_png = tf.name
    try:
        if arr_u8.shape[2] == 3:
            write_png_rgb(tmp_png, arr_u8)
            cmd = ["cwebp", "-quiet", "-q", str(quality), "-m", "6", tmp_png, "-o", str(out_path)]
        else:
            write_png_rgba(tmp_png, arr_u8)
            cmd = [
                "cwebp", "-quiet", "-q", str(quality), "-alpha_q", str(alpha_quality),
                "-m", "6", tmp_png, "-o", str(out_path),
            ]
        subprocess.run(cmd, check=True)
    finally:
        if os.path.exists(tmp_png):
            os.remove(tmp_png)


def hex_rgb(h: int) -> np.ndarray:
    return np.array([(h >> 16) & 255, (h >> 8) & 255, h & 255], dtype=np.float32) / 255.0


def smoothstep(e0: float, e1: float, x: np.ndarray) -> np.ndarray:
    t = np.clip((x - e0) / (e1 - e0 + 1e-8), 0.0, 1.0)
    return t * t * (3.0 - 2.0 * t)


def value_noise_2d(h: int, w: int, grid_y: int, grid_x: int, seed: int) -> np.ndarray:
    rng = np.random.default_rng(seed)
    g = rng.random((grid_y + 2, grid_x + 2), dtype=np.float32)
    ys = np.linspace(0, grid_y - 1e-4, h, dtype=np.float32)
    xs = np.linspace(0, grid_x - 1e-4, w, dtype=np.float32)
    yi = ys.astype(np.int32)
    xi = xs.astype(np.int32)
    yf = ys - yi
    xf = xs - xi
    sy = yf * yf * yf * (yf * (yf * 6.0 - 15.0) + 10.0)
    sx = xf * xf * xf * (xf * (xf * 6.0 - 15.0) + 10.0)
    g00 = g[yi[:, None], xi[None, :]]
    g10 = g[yi[:, None], xi[None, :] + 1]
    g01 = g[yi[:, None] + 1, xi[None, :]]
    g11 = g[yi[:, None] + 1, xi[None, :] + 1]
    top = g00 * (1.0 - sx[None, :]) + g10 * sx[None, :]
    bot = g01 * (1.0 - sx[None, :]) + g11 * sx[None, :]
    return top * (1.0 - sy[:, None]) + bot * sy[:, None]


def fbm(h: int, w: int, base_gy: int, base_gx: int, octaves: int, seed: int, persistence: float = 0.5) -> np.ndarray:
    out = np.zeros((h, w), dtype=np.float32)
    amp = 1.0
    total = 0.0
    for o in range(octaves):
        gy = max(2, int(base_gy * (2 ** o)))
        gx = max(2, int(base_gx * (2 ** o)))
        out += amp * value_noise_2d(h, w, gy, gx, seed + o * 131)
        total += amp
        amp *= persistence
    return out / total


def gaussian_blur_separable(img: np.ndarray, sigma: float) -> np.ndarray:
    if sigma <= 0.2:
        return img.copy()
    r = max(1, int(math.ceil(sigma * 3.0)))
    x = np.arange(-r, r + 1, dtype=np.float32)
    k = np.exp(-0.5 * (x / sigma) ** 2)
    k /= k.sum()

    def conv1d_axis0(a: np.ndarray) -> np.ndarray:
        padded = np.pad(a, [(r, r)] + [(0, 0)] * (a.ndim - 1), mode="edge")
        res = np.zeros_like(a)
        for i, kv in enumerate(k):
            res += kv * padded[i:i + a.shape[0]]
        return res

    tmp = conv1d_axis0(img)
    return np.swapaxes(conv1d_axis0(np.swapaxes(tmp, 0, 1)), 0, 1)


def sdf_rounded_box(xx: np.ndarray, yy: np.ndarray, x0: float, y0: float, x1: float, y1: float, rad: float) -> np.ndarray:
    cx = 0.5 * (x0 + x1)
    cy = 0.5 * (y0 + y1)
    hx = 0.5 * (x1 - x0) - rad
    hy = 0.5 * (y1 - y0) - rad
    dx = np.abs(xx - cx) - hx
    dy = np.abs(yy - cy) - hy
    out_d = np.hypot(np.maximum(dx, 0.0), np.maximum(dy, 0.0))
    in_d = np.minimum(np.maximum(dx, dy), 0.0)
    return out_d + in_d - rad


def sdf_triangle(xx: np.ndarray, yy: np.ndarray, ax: float, ay: float, bx: float, by: float, cx: float, cy: float) -> np.ndarray:
    def edge_dist(p0x: float, p0y: float, p1x: float, p1y: float):
        ex, ey = p1x - p0x, p1y - p0y
        wx, wy = xx - p0x, yy - p0y
        t = np.clip((wx * ex + wy * ey) / (ex * ex + ey * ey + 1e-12), 0.0, 1.0)
        dx = wx - ex * t
        dy = wy - ey * t
        return dx * dx + dy * dy, ex * wy - ey * wx

    d0, s0 = edge_dist(ax, ay, bx, by)
    d1, s1 = edge_dist(bx, by, cx, cy)
    d2, s2 = edge_dist(cx, cy, ax, ay)
    d = np.sqrt(np.minimum(np.minimum(d0, d1), d2))
    inside = ((s0 >= 0) & (s1 >= 0) & (s2 >= 0)) | ((s0 <= 0) & (s1 <= 0) & (s2 <= 0))
    return np.where(inside, -d, d)


def render_text_mask(text: str, width: int, height: int, font_path: str, pointsize: int) -> np.ndarray:
    with tempfile.NamedTemporaryFile(suffix=".pgm", delete=False) as tf:
        tmp_path = tf.name
    try:
        cmd = [
            "magick",
            "-size", f"{width}x{height}",
            "xc:black",
            "-fill", "white",
            "-font", font_path,
            "-pointsize", str(pointsize),
            "-gravity", "center",
            "-annotate", "+0+0", text,
            "-depth", "8",
            tmp_path,
        ]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        with open(tmp_path, "rb") as f:
            data = f.read()
        idx = 0
        tokens = []
        while len(tokens) < 4:
            while idx < len(data) and data[idx] in b" \t\r\n":
                idx += 1
            if data[idx:idx + 1] == b"#":
                while idx < len(data) and data[idx:idx + 1] != b"\n":
                    idx += 1
                continue
            start = idx
            while idx < len(data) and data[idx] not in b" \t\r\n":
                idx += 1
            tokens.append(data[start:idx])
        idx += 1
        pw, ph = int(tokens[1]), int(tokens[2])
        arr = np.frombuffer(data[idx:idx + pw * ph], dtype=np.uint8).reshape(ph, pw)
        return arr.astype(np.float32) / 255.0
    finally:
        if os.path.exists(tmp_path):
            os.remove(tmp_path)


def render_svg_mask(svg_markup: str, width: int, height: int) -> np.ndarray:
    """Rasterize a monochrome white-on-black SVG mask via ImageMagick into float32 [0..1]."""
    with tempfile.NamedTemporaryFile(suffix=".svg", mode="w", delete=False) as tf_svg:
        tf_svg.write(svg_markup)
        svg_path = tf_svg.name
    with tempfile.NamedTemporaryFile(suffix=".pgm", delete=False) as tf_pgm:
        pgm_path = tf_pgm.name
    try:
        cmd = [
            "magick",
            "-background", "black",
            "-size", f"{width}x{height}",
            svg_path,
            "-resize", f"{width}x{height}!",
            "-colorspace", "Gray",
            "-depth", "8",
            pgm_path,
        ]
        subprocess.run(cmd, check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        with open(pgm_path, "rb") as f:
            data = f.read()
        idx = 0
        tokens = []
        while len(tokens) < 4:
            while idx < len(data) and data[idx] in b" \t\r\n":
                idx += 1
            if data[idx:idx + 1] == b"#":
                while idx < len(data) and data[idx:idx + 1] != b"\n":
                    idx += 1
                continue
            start = idx
            while idx < len(data) and data[idx] not in b" \t\r\n":
                idx += 1
            tokens.append(data[start:idx])
        idx += 1
        pw, ph = int(tokens[1]), int(tokens[2])
        arr = np.frombuffer(data[idx:idx + pw * ph], dtype=np.uint8).reshape(ph, pw)
        return arr.astype(np.float32) / 255.0
    finally:
        for p in (svg_path, pgm_path):
            if os.path.exists(p):
                os.remove(p)


def make_wood_texture(h: int, w: int, base_col: np.ndarray, grain_col: np.ndarray, seed: int, horizontal: bool = False) -> tuple[np.ndarray, np.ndarray]:
    if horizontal:
        n_warp = fbm(h, w, 6, 3, 3, seed)
        y_coord = np.linspace(0, 18.0, h, dtype=np.float32)[:, None]
        x_coord = np.linspace(0, 2.5, w, dtype=np.float32)[None, :]
        rings = np.sin((y_coord + 3.2 * n_warp + 0.4 * np.sin(x_coord * 2.0)) * math.pi)
        fine = fbm(h, w, 90, 12, 2, seed + 55)
    else:
        n_warp = fbm(h, w, 3, 6, 3, seed)
        x_coord = np.linspace(0, 18.0, w, dtype=np.float32)[None, :]
        y_coord = np.linspace(0, 2.5, h, dtype=np.float32)[:, None]
        rings = np.sin((x_coord + 3.2 * n_warp + 0.4 * np.sin(y_coord * 2.0)) * math.pi)
        fine = fbm(h, w, 12, 90, 2, seed + 55)
    t = np.clip(0.5 + 0.35 * rings + 0.25 * (fine - 0.5), 0.0, 1.0)
    col = base_col[None, None, :] * (1.0 - t[:, :, None]) + grain_col[None, None, :] * t[:, :, None]
    bump = 0.6 * fine + 0.4 * (0.5 + 0.5 * rings)
    return col, bump


def make_anodized_metal_texture(h: int, w: int, base_col: np.ndarray, seed: int) -> tuple[np.ndarray, np.ndarray]:
    rng = np.random.default_rng(seed)
    grain = rng.normal(0.0, 0.018, (h, w)).astype(np.float32)
    brush = fbm(h, w, 8, 96, 2, seed + 7) - 0.5
    mod = np.clip(1.0 + grain + 0.07 * brush, 0.85, 1.15)
    col = np.clip(base_col[None, None, :] * mod[:, :, None], 0.0, 1.0)
    bump = 0.5 + 0.3 * brush + grain * 2.0
    return col, bump


def pack_rgba_with_shadow(rgb: np.ndarray, obj_alpha: np.ndarray, shadow_alpha: np.ndarray) -> np.ndarray:
    """
    Combine solid object (rgb, obj_alpha) over a pure black directional drop shadow
    (0, 0, 0, shadow_alpha) into a straight-alpha RGBA uint8 sprite ready for GPUI paint_image.
    """
    # Porter-Duff source-over: object over black shadow
    sh_a = np.clip(shadow_alpha, 0.0, 0.85)
    oa = np.clip(obj_alpha, 0.0, 1.0)
    out_a = oa + sh_a * (1.0 - oa)
    # Premultiplied color is rgb * oa + 0 * sh_a * (1 - oa) = rgb * oa
    safe_a = np.maximum(out_a, 1e-5)
    out_rgb = np.where(out_a[:, :, None] > 1e-4, np.clip((rgb * oa[:, :, None]) / safe_a[:, :, None], 0.0, 1.0), 0.0)
    rgba = np.concatenate([out_rgb, out_a[:, :, None]], axis=2)
    return np.clip(rgba * 255.0 + 0.5, 0.0, 255.0).astype(np.uint8)


def render_board_rgba(cfg: dict) -> np.ndarray:
    """Render the full 1360x940 3D board cabinet, trays, hinges, felt, and 24 inlaid points."""
    yy, xx = np.mgrid[0:H, 0:W].astype(np.float32)
    outer_rad = 18.0 if cfg["frame_type"] != "monolith" else 14.0
    sdf_board = sdf_rounded_box(xx, yy, 0.0, 0.0, float(W), float(H), outer_rad)
    board_alpha = 1.0 - smoothstep(-1.0, 1.0, sdf_board)

    if cfg["frame_type"] == "monolith":
        frame_albedo, frame_bump = make_anodized_metal_texture(H, W, hex_rgb(cfg["frame_base"]), cfg["seed"])
        frame_spec_pow, frame_spec_str = 52.0, 0.34
    else:
        # Mitered cabinet grain: top & bottom rails run horizontally, side rails & center bar vertically
        frame_v, bump_v = make_wood_texture(
            H, W, hex_rgb(cfg["frame_base"]), hex_rgb(cfg["frame_grain"]), cfg["seed"], horizontal=False
        )
        frame_h, bump_h = make_wood_texture(
            H, W, hex_rgb(cfg["frame_base"]), hex_rgb(cfg["frame_grain"]), cfg["seed"] + 919, horizontal=True
        )
        dist_tb = np.minimum(yy, float(H) - yy)
        dist_lr = np.minimum(xx, float(W) - xx)
        horiz_rail = smoothstep(-2.0, 2.0, dist_lr - dist_tb) * (1.0 - smoothstep(FIELD_Y - 2.0, FIELD_Y + 4.0, dist_tb))
        frame_albedo = frame_v * (1.0 - horiz_rail[:, :, None]) + frame_h * horiz_rail[:, :, None]
        frame_bump = bump_v * (1.0 - horiz_rail) + bump_h * horiz_rail
        frame_spec_pow, frame_spec_str = 28.0, 0.18

    height = np.ones((H, W), dtype=np.float32)
    height *= smoothstep(0.0, -14.0, sdf_board)

    # Playing field wells (left and right halves around center bar)
    sdf_well_l = sdf_rounded_box(xx, yy, FIELD_X, FIELD_Y, BAR_X, FIELD_Y + FIELD_H, 4.0)
    sdf_well_r = sdf_rounded_box(xx, yy, BAR_X + BAR_W, FIELD_Y, FIELD_X + FIELD_W, FIELD_Y + FIELD_H, 4.0)
    sdf_wells = np.minimum(sdf_well_l, sdf_well_r)
    well_mask = 1.0 - smoothstep(-1.0, 1.0, sdf_wells)

    # Left cube tray and right bear-off tray
    sdf_tray_l = sdf_rounded_box(xx, yy, LEFT_TRAY_X, FIELD_Y, LEFT_TRAY_X + TRAY_W, FIELD_Y + FIELD_H, 4.0)
    sdf_tray_r = sdf_rounded_box(xx, yy, RIGHT_TRAY_X, FIELD_Y, RIGHT_TRAY_X + TRAY_W, FIELD_Y + FIELD_H, 4.0)
    sdf_trays = np.minimum(sdf_tray_l, sdf_tray_r)
    tray_mask = 1.0 - smoothstep(-1.0, 1.0, sdf_trays)
    tray_l_mask = 1.0 - smoothstep(-1.0, 1.0, sdf_tray_l)
    tray_r_mask = 1.0 - smoothstep(-1.0, 1.0, sdf_tray_r)

    wall_bevel = 7.0 if cfg["frame_type"] != "monolith" else 5.5
    height = np.minimum(height, smoothstep(-wall_bevel, 1.0, sdf_wells))
    height = np.minimum(height, smoothstep(-wall_bevel, 1.0, sdf_trays))

    # Tray dividers:
    # - Right bear-off tray ALWAYS has 1 clean center divider (y = FIELD_Y + FIELD_H/2)
    #   so up to 5 stacked checkers at top & bottom never collide with horizontal ribs.
    # - Left cube tray has 7 neat bays on Briefcase themes (so Bay 3 is dead-center at y=235,
    #   Bay 1 = opponent owned, Bay 5 = player owned) and a clean dual/open bay on Woodcraft/Studio.
    slot_mask = np.zeros((H, W), dtype=np.float32)
    mid_y = FIELD_Y + FIELD_H * 0.5
    rib_r = 1.0 - smoothstep(-1.0, 1.0, sdf_rounded_box(xx, yy, RIGHT_TRAY_X - 1.0, mid_y - 5.0, RIGHT_TRAY_X + TRAY_W + 1.0, mid_y + 5.0, 2.0))
    slot_mask = np.maximum(slot_mask, rib_r * tray_r_mask)
    height = np.maximum(height, 0.72 * rib_r * tray_r_mask)

    if cfg["slotted_trays"]:
        n_bays = 7
        bay_h = FIELD_H / n_bays
        for b in range(1, n_bays):
            ry = FIELD_Y + b * bay_h
            rib_l = 1.0 - smoothstep(-1.0, 1.0, sdf_rounded_box(xx, yy, LEFT_TRAY_X - 1.0, ry - 4.0, LEFT_TRAY_X + TRAY_W + 1.0, ry + 4.0, 1.5))
            slot_mask = np.maximum(slot_mask, rib_l * tray_l_mask)
            height = np.maximum(height, 0.58 * rib_l * tray_l_mask)
    else:
        # Subtle recessed 3-bay cushion dividers on left tray (framing top, center, bottom cube slots cleanly)
        for frac in (2.0 / 7.0, 5.0 / 7.0):
            ry = FIELD_Y + FIELD_H * frac
            rib_l = 1.0 - smoothstep(-1.0, 1.0, sdf_rounded_box(xx, yy, LEFT_TRAY_X - 1.0, ry - 4.0, LEFT_TRAY_X + TRAY_W + 1.0, ry + 4.0, 1.5))
            slot_mask = np.maximum(slot_mask, rib_l * tray_l_mask)
            height = np.maximum(height, 0.52 * rib_l * tray_l_mask)

    # Center folding briefcase seam & rail grooves
    seam_x = W * 0.5
    seam_mask = np.zeros((H, W), dtype=np.float32)
    if cfg["briefcase_seam"]:
        seam_d = np.abs(xx - seam_x)
        seam_mask = (1.0 - smoothstep(0.8, 3.2, seam_d)) * board_alpha
        height = np.maximum(0.0, height - 0.55 * seam_mask)
        for sep_x in (LEFT_TRAY_X + TRAY_W + 8.0, RIGHT_TRAY_X - 8.0):
            g_d = np.abs(xx - sep_x)
            g_m = (1.0 - smoothstep(0.6, 2.4, g_d)) * board_alpha
            height = np.maximum(0.0, height - 0.28 * g_m)
            seam_mask = np.maximum(seam_mask, 0.65 * g_m)

    inlay_mask = np.zeros((H, W), dtype=np.float32)
    if cfg.get("inlay_hex") is not None:
        sdf_inlay = sdf_rounded_box(xx, yy, 10.0, 10.0, float(W) - 10.0, float(H) - 10.0, outer_rad - 6.0)
        inlay_mask = np.exp(-(sdf_inlay / 1.4) ** 2) * board_alpha

    # Playing surface fabric & 24 inlaid points
    n_mottle = fbm(H, W, 6, 8, 4, cfg["seed"] + 101, 0.55)
    n_micro = fbm(H, W, 80, 110, 2, cfg["seed"] + 202, 0.5)
    rng_f = np.random.default_rng(cfg["seed"] + 303)
    fine_grain = rng_f.normal(0.0, 0.015, (H, W)).astype(np.float32)

    felt_base = hex_rgb(cfg["felt"])
    if cfg["surface_style"] == "alcantara":
        surf_mod = 0.89 + 0.25 * n_mottle + 0.06 * (n_micro - 0.5) + fine_grain
    elif cfg["surface_style"] == "wool_baize":
        weave = 0.018 * (np.sin(xx * 1.4) * np.sin(yy * 1.4))
        surf_mod = 0.93 + 0.14 * n_mottle + 0.06 * (n_micro - 0.5) + weave + fine_grain
    else:
        surf_mod = 0.94 + 0.11 * n_mottle + 0.05 * (n_micro - 0.5) + fine_grain * 1.1

    pt_light = hex_rgb(cfg["point_light"])
    pt_dark = hex_rgb(cfg["point_dark"])
    # Matches view.rs point tips: top tip y = 214.0 (length = 214 - 28 = 186 logical), bottom tip y = 256.0
    pt_len = 186.0 * SCALE
    half_pw = POINT_PITCH * 0.495

    # Optional subtle vertical felt gradient (e.g., Leonie rose-petal blush fade, Pelagic coastal depth)
    if cfg.get("felt_top") is not None and cfg.get("felt_bottom") is not None:
        ft = hex_rgb(cfg["felt_top"])
        fb = hex_rgb(cfg["felt_bottom"])
        fy_t = np.clip((yy - FIELD_Y) / FIELD_H, 0.0, 1.0)
        field_albedo = ft[None, None, :] * (1.0 - fy_t[:, :, None]) + fb[None, None, :] * fy_t[:, :, None]
    else:
        field_albedo = np.broadcast_to(felt_base[None, None, :], (H, W, 3)).copy()
    # Optional tonal suede emblem inlaid into the playing field underneath the points
    # (e.g., Leonie's signature unicorn silhouette on the left half).
    if cfg.get("field_emblem") is not None:
        emblem = cfg["field_emblem"]
        fw = int(round(FIELD_W))
        fh = int(round(FIELD_H))
        fx0 = int(round(FIELD_X))
        fy0 = int(round(FIELD_Y))
        em_mask = render_svg_mask(emblem["svg"], fw, fh) * emblem["opacity"]
        em_col = hex_rgb(emblem["color"])
        sub_f = field_albedo[fy0:fy0 + fh, fx0:fx0 + fw]
        field_albedo[fy0:fy0 + fh, fx0:fx0 + fw] = (
            sub_f * (1.0 - em_mask[:, :, None]) + em_col[None, None, :] * em_mask[:, :, None]
        )

    stitch_mask = np.zeros((H, W), dtype=np.float32)
    pt_edge_ao = np.zeros((H, W), dtype=np.float32)
    tip_fade_str = float(cfg.get("tip_fade", 0.10))
    by = FIELD_Y + FIELD_H

    # Longitudinal point grading factors (t = 0 at rail base, t = 1 at triangle tip):
    # anchors point bases slightly richer and softly blends tips toward the felt to quiet the dice corridor.
    t_top = np.clip((yy - FIELD_Y) / pt_len, 0.0, 1.0)
    t_bot = np.clip((by - yy) / pt_len, 0.0, 1.0)
    grade_top = (0.94 + 0.09 * smoothstep(0.0, 0.65, t_top))[:, :, None]
    grade_bot = (0.94 + 0.09 * smoothstep(0.0, 0.65, t_bot))[:, :, None]
    fade_top = (tip_fade_str * smoothstep(0.32, 1.0, t_top))[:, :, None]
    fade_bot = (tip_fade_str * smoothstep(0.32, 1.0, t_bot))[:, :, None]
    stitch_dash_y = (np.sin(yy * 1.15) > 0.12).astype(np.float32)
    stitch_top_body = smoothstep(FIELD_Y + 4.0, FIELD_Y + 9.0, yy)
    stitch_bot_body = 1.0 - smoothstep(by - 9.0, by - 4.0, yy)

    for i in range(12):
        col_x = FIELD_X + (i + (1.0 if i >= 6 else 0.0) + 0.5) * POINT_PITCH
        top_col = pt_light if (i % 2 == 1) else pt_dark
        bot_col = pt_dark if (i % 2 == 1) else pt_light

        sdf_t = sdf_triangle(xx, yy, col_x - half_pw, FIELD_Y, col_x + half_pw, FIELD_Y, col_x, FIELD_Y + pt_len)
        mt = 1.0 - smoothstep(-0.9, 0.9, sdf_t)
        top_graded = np.clip(top_col[None, None, :] * grade_top, 0.0, 1.0)
        top_graded = top_graded * (1.0 - fade_top) + field_albedo * fade_top
        field_albedo = field_albedo * (1.0 - mt[:, :, None]) + top_graded * mt[:, :, None]
        pt_edge_ao = np.maximum(pt_edge_ao, np.exp(-(sdf_t / 1.5) ** 2) * (0.10 * (1.0 - 0.35 * t_top)))
        if cfg["stitched_points"]:
            st = np.exp(-((sdf_t + 4.0) / 0.9) ** 2) * stitch_dash_y * stitch_top_body
            stitch_mask = np.maximum(stitch_mask, st)

        sdf_b = sdf_triangle(xx, yy, col_x - half_pw, by, col_x + half_pw, by, col_x, by - pt_len)
        mb = 1.0 - smoothstep(-0.9, 0.9, sdf_b)
        bot_graded = np.clip(bot_col[None, None, :] * grade_bot, 0.0, 1.0)
        bot_graded = bot_graded * (1.0 - fade_bot) + field_albedo * fade_bot
        field_albedo = field_albedo * (1.0 - mb[:, :, None]) + bot_graded * mb[:, :, None]
        pt_edge_ao = np.maximum(pt_edge_ao, np.exp(-(sdf_b / 1.5) ** 2) * (0.10 * (1.0 - 0.35 * t_bot)))
        if cfg["stitched_points"]:
            sb = np.exp(-((sdf_b + 4.0) / 0.9) ** 2) * stitch_dash_y * stitch_bot_body
            stitch_mask = np.maximum(stitch_mask, sb)

    field_albedo = np.clip(field_albedo * surf_mod[:, :, None], 0.0, 1.0)
    field_albedo *= (1.0 - pt_edge_ao[:, :, None])
    if cfg["stitched_points"]:
        field_albedo = np.clip(field_albedo + 0.15 * stitch_mask[:, :, None], 0.0, 1.0)

    # Recessed tray bed (wood-lined when requested, otherwise felt-tinted so trays stay legible)
    if cfg.get("wood_trays", False):
        tray_floor = frame_albedo * 0.84
    else:
        tray_felt_tint = np.clip(felt_base[None, None, :] * 0.44, 0.04, 0.42)
        tray_wood_bed = frame_albedo * (0.64 if cfg["frame_type"] != "monolith" else 0.72)
        tray_floor = 0.56 * tray_wood_bed + 0.44 * tray_felt_tint
    tray_albedo = tray_floor * (1.0 - slot_mask[:, :, None]) + (frame_albedo * 0.88) * slot_mask[:, :, None]

    base_albedo = frame_albedo.copy()
    if cfg.get("inlay_hex") is not None:
        inlay_col = hex_rgb(cfg["inlay_hex"])
        base_albedo = base_albedo * (1.0 - 0.65 * inlay_mask[:, :, None]) + inlay_col[None, None, :] * (0.65 * inlay_mask[:, :, None])
    base_albedo = base_albedo * (1.0 - well_mask[:, :, None]) + field_albedo * well_mask[:, :, None]
    base_albedo = base_albedo * (1.0 - tray_mask[:, :, None]) + tray_albedo * tray_mask[:, :, None]
    base_albedo *= (1.0 - 0.74 * seam_mask[:, :, None])

    # Recessed wall shadows & AO (softer offset keeps flip_x/flip_y coherent and tray bays readable)
    wall_occ = np.clip(height, 0.0, 1.0)
    sh_y, sh_x = 9, 8
    shifted = np.pad(wall_occ, ((sh_y, 0), (sh_x, 0)), mode="edge")[:H, :W]
    wall_cast = gaussian_blur_separable(shifted, 9.5) * (1.0 - wall_occ)
    ao_blur = gaussian_blur_separable(wall_occ, 14.0) * (1.0 - wall_occ)
    tight_ao = gaussian_blur_separable(wall_occ, 3.5) * (1.0 - wall_occ)
    recess_raw = 0.30 * wall_cast + 0.24 * ao_blur + 0.22 * tight_ao
    recess_shadow = np.where(tray_mask > 0.5, np.clip(recess_raw * 0.72, 0.0, 0.44), np.clip(recess_raw, 0.0, 0.58))

    h_bump = height + 0.014 * frame_bump * (1.0 - well_mask)
    gy, gx = np.gradient(h_bump)
    nx, ny, nz = -gx * 4.5, -gy * 4.5, np.ones_like(h_bump)
    inv_l = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    nx *= inv_l
    ny *= inv_l
    nz *= inv_l

    klx, kly, klz = -0.38, -0.46, 0.80
    kll = math.sqrt(klx * klx + kly * kly + klz * klz)
    klx, kly, klz = klx / kll, kly / kll, klz / kll
    ndotl = np.clip(nx * klx + ny * kly + nz * klz, 0.0, 1.0)

    hx, hy, hz = klx, kly, klz + 1.0
    hl = math.sqrt(hx * hx + hy * hy + hz * hz)
    hx, hy, hz = hx / hl, hy / hl, hz / hl
    ndoth = np.clip(nx * hx + ny * hy + nz * hz, 0.0, 1.0)

    spec_frame = (ndoth ** frame_spec_pow) * frame_spec_str * (1.0 - well_mask) * (1.0 - tray_mask * 0.7)

    # Two-tier studio softbox: gentle per-well vignette inside playing fields + balanced rail falloff
    half_w_well = (BAR_X - FIELD_X) * 0.5
    well_l_cx = FIELD_X + half_w_well
    well_r_cx = BAR_X + BAR_W + half_w_well
    well_cy = FIELD_Y + FIELD_H * 0.48
    well_dx = np.minimum(np.abs(xx - well_l_cx), np.abs(xx - well_r_cx)) / (half_w_well * 1.15)
    well_dy = (yy - well_cy) / (FIELD_H * 0.58)
    well_r2 = np.clip(well_dx * well_dx + well_dy * well_dy, 0.0, 1.6)
    softbox_well = 1.05 - 0.11 * well_r2
    frame_r2 = np.clip(((xx - W * 0.48) / (W * 0.58)) ** 2 + ((yy - H * 0.46) / (H * 0.58)) ** 2, 0.0, 1.6)
    softbox_frame = 1.04 - 0.09 * frame_r2
    softbox = softbox_frame * (1.0 - well_mask) + softbox_well * well_mask

    # Subtle studio color-temperature grading (warm key / cool-rich shadows)
    temp = cfg.get("grade_temp", "neutral")
    if temp == "warm":
        key_tint = np.array([1.022, 1.006, 0.978], dtype=np.float32)
        sh_tint = np.array([0.84, 0.87, 0.94], dtype=np.float32)
    elif temp == "cool":
        key_tint = np.array([0.985, 1.004, 1.024], dtype=np.float32)
        sh_tint = np.array([0.86, 0.90, 0.98], dtype=np.float32)
    else:
        key_tint = np.array([1.008, 1.004, 0.996], dtype=np.float32)
        sh_tint = np.array([0.88, 0.90, 0.95], dtype=np.float32)

    lit = base_albedo * (0.45 + 0.63 * ndotl[:, :, None]) * softbox[:, :, None] * key_tint[None, None, :]
    # Chroma-preserving recessed shadows (deepens toward saturated hue instead of muddy grey)
    shadow_floor = np.clip(np.power(np.maximum(base_albedo, 1e-4), 1.22) * 0.34, 0.0, 1.0) * sh_tint[None, None, :]
    lit = lit * (1.0 - recess_shadow[:, :, None]) + shadow_floor * recess_shadow[:, :, None]

    # Subtle outer cabinet rim catch-light so dark cabinets separate cleanly against Dark UI themes
    outer_rim = np.exp(-((sdf_board + 3.2) / 1.9) ** 2) * board_alpha
    rim_dir = np.clip(0.55 - 0.35 * ((xx - W * 0.5) / (W * 0.5)) - 0.45 * ((yy - H * 0.5) / (H * 0.5)), 0.25, 1.0)
    rim_col = np.clip(hex_rgb(cfg["frame_base"]) * 1.45 + 0.14, 0.0, 1.0)
    lit = lit * (1.0 - 0.28 * outer_rim[:, :, None] * rim_dir[:, :, None]) + rim_col[None, None, :] * (0.28 * outer_rim[:, :, None] * rim_dir[:, :, None])

    lit = np.clip(lit + spec_frame[:, :, None], 0.0, 1.0)

    # Metallic hinges on center bar
    if cfg["hinges"] is not None:
        hinge_col = hex_rgb(cfg["hinges"])
        for hy_pos in (FIELD_Y + 86.0, FIELD_Y + FIELD_H - 86.0):
            hw, hh = 7.5, 28.0
            sdf_h = sdf_rounded_box(xx, yy, seam_x - hw, hy_pos - hh, seam_x + hw, hy_pos + hh, 2.0)
            hm = 1.0 - smoothstep(-0.8, 0.8, sdf_h)
            cyl = np.cos(np.clip((xx - seam_x) / hw, -1.0, 1.0) * math.pi * 0.5)
            hi = np.exp(-(((xx - (seam_x - 2.0)) / 3.0) ** 2))
            knuckle = 1.0 - 0.30 * np.exp(-((np.abs(yy - hy_pos) - 9.0) / 1.2) ** 2)
            h_rgb = np.clip(hinge_col[None, None, :] * (0.45 + 0.75 * cyl[:, :, None]) * knuckle[:, :, None] + 0.35 * hi[:, :, None], 0.0, 1.0)
            sdf_hsh = sdf_rounded_box(xx, yy, seam_x - hw + 2.5, hy_pos - hh + 3.0, seam_x + hw + 2.5, hy_pos + hh + 3.0, 2.0)
            hsh = (1.0 - smoothstep(-1.0, 4.0, sdf_hsh)) * (1.0 - hm)
            lit *= (1.0 - 0.45 * hsh[:, :, None])
            lit = lit * (1.0 - hm[:, :, None]) + h_rgb * hm[:, :, None]

    # Output RGB (board corners clipped cleanly by GPUI Corners)
    return np.clip(lit * 255.0 + 0.5, 0.0, 255.0).astype(np.uint8)


def render_checker_rgba(
    size: int,
    style: str,
    base_col: np.ndarray,
    vein_col: np.ndarray,
    rim_col: np.ndarray,
    seed: int,
    is_light: bool,
) -> np.ndarray:
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    cx = cy = (size - 1) * 0.5
    rad = size * (CHECKER_BODY_FRAC * 0.5)
    dx = (xx - cx) / rad
    dy = (yy - cy) / rad
    r = np.hypot(dx, dy)

    aa = 1.6 / rad
    alpha = 1.0 - smoothstep(1.0 - aa, 1.0 + aa, r)

    # Baked soft directional drop shadow + contact AO inside the padded 16% margin
    sh_dx = (xx - (cx + rad * 0.11)) / (rad * 1.03)
    sh_dy = (yy - (cy + rad * 0.14)) / (rad * 1.03)
    sh_r = np.hypot(sh_dx, sh_dy)
    cast_sh = 1.0 - smoothstep(0.76, 1.13, sh_r)
    contact_ao = 1.0 - smoothstep(0.88, 1.08, r)
    # Taper shadow cleanly to 0 before canvas edge so there is never a box edge artifact
    edge_fade = 1.0 - smoothstep(0.86, 0.99, np.maximum(np.abs(xx - cx), np.abs(yy - cy)) / (size * 0.5))
    shadow = np.clip((0.48 * cast_sh + 0.34 * contact_ao) * edge_fade, 0.0, 0.70)

    rng = np.random.default_rng(seed)
    ang = rng.uniform(0.0, 2.0 * math.pi)
    ca, sa = math.cos(ang), math.sin(ang)
    rx = dx * ca - dy * sa
    ry = dx * sa + dy * ca

    bevel = 1.0 - smoothstep(0.84, 1.0, r)
    if style == "veined_marble":
        h_field = 0.85 * bevel + 0.15 * np.maximum(0.0, 1.0 - r * r) * bevel
        n1 = fbm(size, size, 3, 3, 4, seed + 11, 0.52)
        n2 = fbm(size, size, 4, 4, 4, seed + 29, 0.52)
        wx = rx * 1.8 + 2.2 * (n1 - 0.5)
        wy = ry * 1.8 + 2.2 * (n2 - 0.5)
        ridge1 = np.abs(np.sin(wx * 2.6 + wy * 1.7 + 2.5 * n1))
        ridge2 = np.abs(np.sin(wx * 4.8 - wy * 3.1 + 2.2 * n2))
        vein1 = np.exp(-ridge1 * 18.0)
        vein2 = np.exp(-ridge2 * 26.0) * 0.65
        cloud = smoothstep(0.32, 0.72, n1) * 0.20
        vein_mix = np.clip(vein1 * 0.75 + vein2 * 0.52 + cloud, 0.0, 0.90)
        albedo = base_col[None, None, :] * (1.0 - vein_mix[:, :, None]) + vein_col[None, None, :] * vein_mix[:, :, None]
        rim_band = smoothstep(0.85, 0.92, r) * (1.0 - smoothstep(0.97, 1.0, r))
        albedo = albedo * (1.0 - 0.34 * rim_band[:, :, None]) + rim_col[None, None, :] * (0.34 * rim_band[:, :, None])
        spec_pow, spec_str = 36.0, (0.26 if is_light else 0.34)
    elif style == "turned_wood":
        # Crisp lathe-turned concave wood with two subtle concentric grooves (replaces wobbly wide ripples)
        groove1 = -0.055 * np.exp(-((r - 0.64) / 0.028) ** 2)
        groove2 = -0.045 * np.exp(-((r - 0.76) / 0.024) ** 2)
        dish = -0.14 * np.maximum(0.0, 1.0 - (r / 0.76) ** 2)
        h_field = 0.94 * bevel + dish + groove1 + groove2
        n_wood = fbm(size, size, 2, 12, 3, seed + 17)
        grain = 0.5 + 0.5 * np.sin((rx * 7.5 + 1.4 * n_wood) * math.pi)
        fine_ring = 0.5 + 0.5 * np.sin(r * 18.0)
        mix = np.clip(0.58 * grain + 0.08 * fine_ring, 0.0, 1.0)
        albedo = base_col[None, None, :] * (1.0 - 0.38 * mix[:, :, None]) + vein_col[None, None, :] * (0.38 * mix[:, :, None])
        rim_band = smoothstep(0.84, 0.91, r) * (1.0 - smoothstep(0.97, 1.0, r))
        albedo = albedo * (1.0 - 0.38 * rim_band[:, :, None]) + rim_col[None, None, :] * (0.38 * rim_band[:, :, None])
        spec_pow, spec_str = 30.0, (0.24 if is_light else 0.28)
    elif style == "concave_ceramic":
        dish_t = np.clip(r / 0.74, 0.0, 1.0)
        dish = -0.34 * (1.0 - dish_t * dish_t)
        h_field = 0.95 * bevel + dish
        micro = fbm(size, size, 12, 12, 2, seed + 33) - 0.5
        albedo = np.clip(base_col[None, None, :] * (1.0 + 0.05 * micro[:, :, None]), 0.0, 1.0)
        rim_band = smoothstep(0.82, 0.88, r) * (1.0 - smoothstep(0.96, 1.0, r))
        albedo = albedo * (1.0 - 0.62 * rim_band[:, :, None]) + rim_col[None, None, :] * (0.62 * rim_band[:, :, None])
        spec_pow, spec_str = 26.0, (0.24 if is_light else 0.34)
    else:  # veined_dish_hybrid
        dish_t = np.clip(r / 0.76, 0.0, 1.0)
        dish = -0.22 * (1.0 - dish_t * dish_t)
        h_field = 0.92 * bevel + dish
        n1 = fbm(size, size, 3, 3, 4, seed + 41, 0.5)
        n2 = fbm(size, size, 4, 4, 4, seed + 73, 0.5)
        wx = rx * 1.9 + 2.0 * (n1 - 0.5)
        wy = ry * 1.9 + 2.0 * (n2 - 0.5)
        ridge = np.abs(np.sin(wx * 2.8 + wy * 1.8 + 2.2 * n1))
        vein = np.exp(-ridge * 20.0)
        vein_mix = np.clip(vein * 0.70 + smoothstep(0.35, 0.75, n2) * 0.16, 0.0, 0.86)
        albedo = base_col[None, None, :] * (1.0 - vein_mix[:, :, None]) + vein_col[None, None, :] * vein_mix[:, :, None]
        rim_band = smoothstep(0.83, 0.90, r) * (1.0 - smoothstep(0.97, 1.0, r))
        albedo = albedo * (1.0 - 0.42 * rim_band[:, :, None]) + rim_col[None, None, :] * (0.42 * rim_band[:, :, None])
        spec_pow, spec_str = 38.0, (0.28 if is_light else 0.36)

    gy, gx = np.gradient(h_field)
    scale_n = 7.5 * (192.0 / size)
    nx, ny, nz = -gx * scale_n, -gy * scale_n, np.ones_like(h_field)
    inv_l = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    nx *= inv_l
    ny *= inv_l
    nz *= inv_l

    lx, ly, lz = -0.45, -0.52, 0.72
    ll = math.sqrt(lx * lx + ly * ly + lz * lz)
    lx, ly, lz = lx / ll, ly / ll, lz / ll
    ndotl = np.clip(nx * lx + ny * ly + nz * lz, 0.0, 1.0)
    hx, hy, hz = lx, ly, lz + 1.0
    hl = math.sqrt(hx * hx + hy * hy + hz * hz)
    hx, hy, hz = hx / hl, hy / hl, hz / hl
    spec = (np.clip(nx * hx + ny * hy + nz * hz, 0.0, 1.0) ** spec_pow) * spec_str

    edge_dark = smoothstep(0.75, 1.0, r) * np.clip(dx * 0.6 + dy * 0.8, 0.0, 1.0)
    rim_hi = smoothstep(0.78, 0.96, r) * np.clip(-dx * 0.6 - dy * 0.8, 0.0, 1.0)

    lit = albedo * (0.48 + 0.62 * ndotl[:, :, None])
    lit = lit * (1.0 - 0.34 * edge_dark[:, :, None])
    lit = np.clip(lit + spec[:, :, None] + (0.14 * rim_hi[:, :, None]), 0.0, 1.0)
    return pack_rgba_with_shadow(lit, alpha, shadow)


def render_cube_rgba(
    size: int,
    value: int,
    style: str,
    body_col: np.ndarray,
    body_grain_col: np.ndarray,
    medallion_col: np.ndarray | None,
    numeral_col: np.ndarray,
    font_path: str,
    seed: int,
) -> np.ndarray:
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    cx = cy = (size - 1) * 0.5
    half = size * (CUBE_BODY_FRAC * 0.5)
    crad = half * (0.16 if style == "machined_metal" else 0.22)

    sdf_outer = sdf_rounded_box(xx, yy, cx - half, cy - half, cx + half, cy + half, crad)
    alpha = 1.0 - smoothstep(-1.0, 1.0, sdf_outer)

    sdf_sh = sdf_rounded_box(
        xx, yy,
        cx - half + size * 0.030, cy - half + size * 0.042,
        cx + half + size * 0.030, cy + half + size * 0.042,
        crad,
    )
    cast_sh = 1.0 - smoothstep(-1.5, size * 0.078, sdf_sh)
    contact_ao = 1.0 - smoothstep(-1.0, size * 0.035, sdf_outer)
    shadow = np.clip(0.54 * cast_sh + 0.32 * contact_ao, 0.0, 0.76)

    if style in ("wood_25d", "turned_walnut"):
        albedo, bump = make_wood_texture(size, size, body_col, body_grain_col, seed, horizontal=True)
        spec_pow, spec_str = 30.0, 0.24
    else:
        albedo, bump = make_anodized_metal_texture(size, size, body_col, seed)
        spec_pow, spec_str = 48.0, 0.42

    label = str(value)
    is_two_digit = len(label) >= 2

    if style == "wood_25d":
        # Centered wood-framed medallion cube (matches orthographic top-down camera cleanly)
        h_field = smoothstep(0.0, -half * 0.22, sdf_outer)
        med_r = half * 0.72
        mr = np.hypot(xx - cx, yy - cy) / med_r
        med_m = 1.0 - smoothstep(0.95, 1.02, mr)
        ring_bevel = np.exp(-((mr - 1.0) / 0.045) ** 2)
        h_field = h_field - 0.18 * med_m + 0.05 * ring_bevel
        if medallion_col is not None:
            albedo = albedo * (1.0 - med_m[:, :, None]) + medallion_col[None, None, :] * med_m[:, :, None]
        num_r = med_r
        txt_w = int(round(num_r * 1.9))
        pt_sz = int(round(num_r * (1.00 if is_two_digit else 1.28)))
        txt_mask_small = render_text_mask(label, txt_w, txt_w, font_path, pt_sz)
        txt_full = np.zeros((size, size), dtype=np.float32)
        tx0 = int(round(cx - txt_w * 0.5))
        ty0 = int(round(cy - txt_w * 0.5))
        txt_full[ty0:ty0 + txt_w, tx0:tx0 + txt_w] = txt_mask_small
        h_field -= 0.10 * txt_full
        albedo = albedo * (1.0 - txt_full[:, :, None]) + numeral_col[None, None, :] * txt_full[:, :, None]
    else:
        h_field = smoothstep(0.0, -half * 0.20, sdf_outer)
        if medallion_col is not None:
            med_r = half * 0.72
            mr = np.hypot(xx - cx, yy - cy) / med_r
            med_m = 1.0 - smoothstep(0.96, 1.02, mr)
            h_field -= 0.18 * med_m
            albedo = albedo * (1.0 - med_m[:, :, None]) + medallion_col[None, None, :] * med_m[:, :, None]
            num_r = med_r
        else:
            sdf_in = sdf_rounded_box(xx, yy, cx - half * 0.80, cy - half * 0.80, cx + half * 0.80, cy + half * 0.80, crad * 0.6)
            in_m = 1.0 - smoothstep(-1.0, 1.0, sdf_in)
            h_field -= 0.10 * in_m
            num_r = half * 0.78

        txt_w = int(round(num_r * 1.9))
        size_mul = (1.10 if is_two_digit else 1.40) if style == "turned_walnut" else (0.98 if is_two_digit else 1.26)
        pt_sz = int(round(num_r * size_mul))
        txt_mask_small = render_text_mask(label, txt_w, txt_w, font_path, pt_sz)
        txt_full = np.zeros((size, size), dtype=np.float32)
        tx0 = int(round(cx - txt_w * 0.5))
        ty0 = int(round(cy - txt_w * 0.5))
        txt_full[ty0:ty0 + txt_w, tx0:tx0 + txt_w] = txt_mask_small
        h_field -= 0.12 * txt_full
        albedo = albedo * (1.0 - txt_full[:, :, None]) + numeral_col[None, None, :] * txt_full[:, :, None]

    h_field += 0.025 * bump
    gy, gx = np.gradient(h_field)
    scale_n = 5.0 * (160.0 / size)
    nx, ny, nz = -gx * scale_n, -gy * scale_n, np.ones_like(h_field)
    inv_l = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    nx *= inv_l
    ny *= inv_l
    nz *= inv_l

    klx, kly, klz = -0.45, -0.52, 0.72
    kll = math.sqrt(klx * klx + kly * kly + klz * klz)
    klx, kly, klz = klx / kll, kly / kll, klz / kll
    ndotl = np.clip(nx * klx + ny * kly + nz * klz, 0.0, 1.0)
    hx, hy, hz = klx, kly, klz + 1.0
    hl = math.sqrt(hx * hx + hy * hy + hz * hz)
    hx, hy, hz = hx / hl, hy / hl, hz / hl
    spec = (np.clip(nx * hx + ny * hy + nz * hz, 0.0, 1.0) ** spec_pow) * spec_str

    lit = np.clip(albedo * (0.48 + 0.62 * ndotl[:, :, None]) + spec[:, :, None], 0.0, 1.0)
    return pack_rgba_with_shadow(lit, alpha, shadow)


def render_die_rgba(
    size: int,
    value: int,
    style: str,
    body_col: np.ndarray,
    pip_col: np.ndarray,
    seed: int,
) -> np.ndarray:
    """Render upright 3D die sprite (0 deg so half-used doubles clip cleanly down centerline)."""
    yy, xx = np.mgrid[0:size, 0:size].astype(np.float32)
    cx = cy = (size - 1) * 0.5
    half = size * (DIE_BODY_FRAC * 0.5)
    lx = xx - cx
    ly = yy - cy

    if style == "casino_translucent":
        crad = half * 0.14
        bevel_w = half * 0.14
    elif style == "pearlized_rounded":
        crad = half * 0.34
        bevel_w = half * 0.24
    else:
        crad = half * 0.28
        bevel_w = half * 0.20

    sdf = sdf_rounded_box(xx, yy, cx - half, cy - half, cx + half, cy + half, crad)
    alpha = 1.0 - smoothstep(-1.0, 1.0, sdf)

    sdf_sh = sdf_rounded_box(
        xx, yy,
        cx - half + size * 0.032, cy - half + size * 0.044,
        cx + half + size * 0.032, cy + half + size * 0.044,
        crad,
    )
    cast_sh = 1.0 - smoothstep(-1.5, size * 0.076, sdf_sh)
    contact_ao = 1.0 - smoothstep(-1.0, size * 0.036, sdf)
    shadow = np.clip(0.50 * cast_sh + 0.30 * contact_ao, 0.0, 0.72)

    h_field = smoothstep(0.0, -bevel_w, sdf)

    if style == "casino_translucent":
        radial = np.clip(np.hypot(lx / half, ly / half), 0.0, 1.4)
        glow = np.exp(-radial * radial * 1.3)
        albedo = np.clip(body_col[None, None, :] * (0.78 + 0.42 * glow[:, :, None]), 0.0, 1.0)
        inner_rim = smoothstep(-bevel_w * 1.5, -bevel_w * 0.5, sdf) * (1.0 - smoothstep(-2.0, 0.0, sdf))
        albedo = np.clip(albedo + 0.10 * inner_rim[:, :, None], 0.0, 1.0)
        spec_pow, spec_str = 55.0, 0.42
    elif style == "pearlized_rounded":
        n1 = fbm(size, size, 3, 3, 3, seed)
        swirl = 0.5 + 0.5 * np.sin((lx / half * 3.0 + ly / half * 2.0 + 3.0 * n1) * math.pi)
        albedo = np.clip(body_col[None, None, :] * (0.93 + 0.11 * swirl[:, :, None]), 0.0, 1.0)
        spec_pow, spec_str = 42.0, 0.34
    else:
        n1 = fbm(size, size, 5, 5, 3, seed)
        albedo = np.clip(body_col[None, None, :] * (0.93 + 0.12 * (n1[:, :, None] - 0.5)), 0.0, 1.0)
        spec_pow, spec_str = 22.0, 0.18

    pip_map = {
        1: [(0, 0)],
        2: [(1, -1), (-1, 1)],
        3: [(1, -1), (0, 0), (-1, 1)],
        4: [(-1, -1), (1, -1), (-1, 1), (1, 1)],
        5: [(-1, -1), (1, -1), (0, 0), (-1, 1), (1, 1)],
        6: [(-1, -1), (1, -1), (-1, 0), (1, 0), (-1, 1), (1, 1)],
    }
    pip_offset = half * 0.50
    pip_rad = half * (0.195 if style != "casino_translucent" else 0.185)
    pip_mask_total = np.zeros((size, size), dtype=np.float32)
    for px_i, py_i in pip_map[value]:
        pr = np.hypot(lx - px_i * pip_offset, ly - py_i * pip_offset) / pip_rad
        pm = 1.0 - smoothstep(0.88, 1.08, pr)
        pip_mask_total = np.maximum(pip_mask_total, pm)
        if style != "casino_translucent":
            bowl = np.sqrt(np.maximum(0.0, 1.0 - np.minimum(pr, 1.0) ** 2))
            h_field -= 0.38 * bowl * pm
        else:
            h_field -= 0.06 * pm

    albedo = albedo * (1.0 - pip_mask_total[:, :, None]) + pip_col[None, None, :] * pip_mask_total[:, :, None]

    gy, gx = np.gradient(h_field)
    scale_n = 5.2 * (128.0 / size)
    nx, ny, nz = -gx * scale_n, -gy * scale_n, np.ones_like(h_field)
    inv_l = 1.0 / np.sqrt(nx * nx + ny * ny + nz * nz)
    nx *= inv_l
    ny *= inv_l
    nz *= inv_l

    klx, kly, klz = -0.45, -0.52, 0.72
    kll = math.sqrt(klx * klx + kly * kly + klz * klz)
    klx, kly, klz = klx / kll, kly / kll, klz / kll
    ndotl = np.clip(nx * klx + ny * kly + nz * klz, 0.0, 1.0)
    hx, hy, hz = klx, kly, klz + 1.0
    hl = math.sqrt(hx * hx + hy * hy + hz * hz)
    hx, hy, hz = hx / hl, hy / hl, hz / hl
    spec = (np.clip(nx * hx + ny * hy + nz * hz, 0.0, 1.0) ** spec_pow) * spec_str
    spec *= (1.0 - 0.65 * pip_mask_total)

    lit = np.clip(albedo * (0.48 + 0.62 * ndotl[:, :, None]) + spec[:, :, None], 0.0, 1.0)
    return pack_rgba_with_shadow(lit, alpha, shadow)


THEMES: list[dict] = [
    # --- Family 1: Atelier Woodcraft (Forest, Walnut, Slate) ---
    {
        "id": "forest",
        "seed": 23,
        "grade_temp": "warm",
        "tip_fade": 0.09,
        "frame_type": "wood",
        "frame_base": 0x523422,
        "frame_grain": 0x331d12,
        "slotted_trays": False,
        "briefcase_seam": False,
        "hinges": None,
        "inlay_hex": 0xc8a468,
        "surface_style": "wool_baize",
        "felt": 0x255644,
        "point_light": 0xdfd0ad,
        "point_dark": 0x8a482d,
        "stitched_points": True,
        "checker_style": "turned_wood",
        "white_base": 0xf6ecda,
        "white_vein": 0xc7af87,
        "white_rim": 0xcbb692,
        "black_base": 0x3f2416,
        "black_vein": 0x1c0e07,
        "black_rim": 0x6b422a,
        "cube_style": "turned_walnut",
        "cube_body": 0x5c3823,
        "cube_grain": 0x382012,
        "cube_medallion": None,
        "cube_numeral": 0xf0d592,
        "cube_font": FONT_BASKERVILLE,
        "dice_style": "matte_bone",
        "die_light": 0xf4ead3,
        "die_light_pip": 0x23382d,
        "die_dark": 0x5a2b19,
        "die_dark_pip": 0xf7edd6,
    },
    {
        "id": "walnut",
        "seed": 31,
        "grade_temp": "warm",
        "tip_fade": 0.09,
        "frame_type": "wood",
        "frame_base": 0x462b1c,
        "frame_grain": 0x28160d,
        "slotted_trays": False,
        "briefcase_seam": False,
        "hinges": None,
        "inlay_hex": 0xd4b074,
        "surface_style": "wool_baize",
        "felt": 0xd5be96,
        "point_light": 0xba8956,
        "point_dark": 0x6f3923,
        "stitched_points": True,
        "checker_style": "turned_wood",
        "white_base": 0xfaf0dc,
        "white_vein": 0xd2b890,
        "white_rim": 0xcfb68e,
        "black_base": 0x3c2216,
        "black_vein": 0x1b0d07,
        "black_rim": 0x6c432e,
        "cube_style": "turned_walnut",
        "cube_body": 0x4e2f1d,
        "cube_grain": 0x2c170c,
        "cube_medallion": None,
        "cube_numeral": 0xf5dfa8,
        "cube_font": FONT_BASKERVILLE,
        "dice_style": "matte_bone",
        "die_light": 0xfaf0d7,
        "die_light_pip": 0x311c11,
        "die_dark": 0x572d1c,
        "die_dark_pip": 0xfaf0d7,
    },
    {
        "id": "slate",
        "seed": 43,
        "grade_temp": "cool",
        "tip_fade": 0.10,
        "frame_type": "wood",
        "frame_base": 0x2c3944,
        "frame_grain": 0x1c262e,
        "slotted_trays": False,
        "briefcase_seam": False,
        "hinges": None,
        "inlay_hex": 0xaab8c2,
        "surface_style": "wool_baize",
        "felt": 0x9aaeb9,
        "point_light": 0xd6e1e7,
        "point_dark": 0x476474,
        "stitched_points": True,
        "checker_style": "turned_wood",
        "white_base": 0xf5f8fa,
        "white_vein": 0xc0ccd4,
        "white_rim": 0x9eb0bc,
        "black_base": 0x243644,
        "black_vein": 0x121d26,
        "black_rim": 0x567184,
        "cube_style": "turned_walnut",
        "cube_body": 0x324350,
        "cube_grain": 0x1f2b35,
        "cube_medallion": None,
        "cube_numeral": 0xf2f6f9,
        "cube_font": FONT_BASKERVILLE,
        "dice_style": "matte_bone",
        "die_light": 0xedf6f9,
        "die_light_pip": 0x1f2e3a,
        "die_dark": 0x283c4c,
        "die_dark_pip": 0xf1f7fa,
    },
    # --- Family 2: Tournament Briefcase (Pelagic, Viridian, Terra Rossa, Moonstone) ---
    {
        "id": "pelagic",
        "seed": 11,
        "grade_temp": "cool",
        "tip_fade": 0.11,
        "frame_type": "wood",
        "frame_base": 0x19253b,
        "frame_grain": 0x243554,
        "slotted_trays": True,
        "briefcase_seam": True,
        "hinges": 0xc2d0e0,
        "inlay_hex": 0x5e7da6,
        "surface_style": "alcantara",
        "felt": 0x3475ad,
        "felt_top": 0x3b7eb8,
        "felt_bottom": 0x2d699e,
        "point_light": 0x9bc4e4,
        "point_dark": 0x26548a,
        "stitched_points": False,
        "checker_style": "veined_marble",
        "white_base": 0xf2f5f9,
        "white_vein": 0x7c90a8,
        "white_rim": 0xa8bcd2,
        "black_base": 0x132f7a,
        "black_vein": 0xa8cbff,
        "black_rim": 0x5a82c4,
        "cube_style": "wood_25d",
        "cube_body": 0x2a456b,
        "cube_grain": 0x1b304d,
        "cube_medallion": 0xf0f5fb,
        "cube_numeral": 0x162842,
        "cube_font": FONT_GEORGIA_BOLD,
        "dice_style": "pearlized_rounded",
        "die_light": 0xf0f4f8,
        "die_light_pip": 0x16263d,
        "die_dark": 0x163980,
        "die_dark_pip": 0xf4f7fc,
    },
    {
        "id": "viridian",
        "seed": 53,
        "grade_temp": "neutral",
        "tip_fade": 0.11,
        "frame_type": "wood",
        "frame_base": 0x1b2421,
        "frame_grain": 0x293732,
        "slotted_trays": True,
        "briefcase_seam": True,
        "hinges": 0xd8ba75,
        "inlay_hex": 0x8f7a49,
        "surface_style": "alcantara",
        "felt": 0x2b6e5d,
        "point_light": 0xbfd4b2,
        "point_dark": 0x12332c,
        "stitched_points": False,
        "checker_style": "veined_dish_hybrid",
        "white_base": 0xf5ecd8,
        "white_vein": 0xb8ab90,
        "white_rim": 0xc8b282,
        "black_base": 0x154035,
        "black_vein": 0x6ec2a8,
        "black_rim": 0xb89d5e,
        "cube_style": "machined_metal",
        "cube_body": 0xc2a25c,
        "cube_grain": 0x9c7f40,
        "cube_medallion": 0xf4ebd6,
        "cube_numeral": 0x1c2822,
        "cube_font": FONT_GEORGIA_BOLD,
        "dice_style": "casino_translucent",
        "die_light": 0xf2eedf,
        "die_light_pip": 0x15352c,
        "die_dark": 0x182c24,
        "die_dark_pip": 0xf4e3b8,
    },
    {
        "id": "terra-rossa",
        "seed": 67,
        "grade_temp": "warm",
        "tip_fade": 0.10,
        "frame_type": "wood",
        "frame_base": 0x3e251e,
        "frame_grain": 0x261510,
        "slotted_trays": True,
        "briefcase_seam": True,
        "hinges": 0xd9a86c,
        "inlay_hex": None,
        "surface_style": "alcantara",
        "felt": 0xd4aa7b,
        "point_light": 0xe3cba2,
        "point_dark": 0x9c4832,
        "stitched_points": False,
        "checker_style": "veined_marble",
        "white_base": 0xfaf2e4,
        "white_vein": 0xb38a72,
        "white_rim": 0xc6a580,
        "black_base": 0x5c2418,
        "black_vein": 0xe5ad8a,
        "black_rim": 0x8f4d3a,
        "cube_style": "wood_25d",
        "cube_body": 0x7c462e,
        "cube_grain": 0x4f2a19,
        "cube_medallion": 0xf7ecd8,
        "cube_numeral": 0x2b1710,
        "cube_font": FONT_GEORGIA_BOLD,
        "dice_style": "pearlized_rounded",
        "die_light": 0xfbf0d8,
        "die_light_pip": 0x3b1812,
        "die_dark": 0xa82124,
        "die_dark_pip": 0xfcf2dc,
    },
    {
        "id": "moonstone",
        "seed": 79,
        "grade_temp": "cool",
        "tip_fade": 0.11,
        "frame_type": "wood",
        "frame_base": 0x28323e,
        "frame_grain": 0x1b222b,
        "slotted_trays": True,
        "briefcase_seam": True,
        "hinges": 0xcfd7e0,
        "inlay_hex": None,
        "surface_style": "alcantara",
        "felt": 0x8ea1b0,
        "point_light": 0xcfdbe4,
        "point_dark": 0x4d6278,
        "stitched_points": False,
        "checker_style": "veined_dish_hybrid",
        "white_base": 0xf3f7fb,
        "white_vein": 0x8a9eb5,
        "white_rim": 0xa4b8cc,
        "black_base": 0x213147,
        "black_vein": 0x95b6da,
        "black_rim": 0x6b84a2,
        "cube_style": "wood_25d",
        "cube_body": 0x4b5c6e,
        "cube_grain": 0x323f4d,
        "cube_medallion": 0xf0f5f9,
        "cube_numeral": 0x1d2836,
        "cube_font": FONT_GEORGIA_BOLD,
        "dice_style": "pearlized_rounded",
        "die_light": 0xf4f7fc,
        "die_light_pip": 0x1c283d,
        "die_dark": 0x304a8a,
        "die_dark_pip": 0xf4f7fc,
    },
    # --- Family 3: Modern Studio Monolith (Carbon, Ion) ---
    {
        "id": "carbon",
        "seed": 37,
        "grade_temp": "neutral",
        "tip_fade": 0.13,
        "frame_type": "monolith",
        "frame_base": 0x26292f,
        "frame_grain": 0x1f2227,
        "slotted_trays": False,
        "briefcase_seam": False,
        "hinges": None,
        "inlay_hex": 0x59606c,
        "surface_style": "technical_felt",
        "felt": 0x32373d,
        "point_light": 0xaeb5ba,
        "point_dark": 0xc06d50,
        "stitched_points": False,
        "checker_style": "concave_ceramic",
        "white_base": 0xede2d4,
        "white_vein": 0xd8c8b6,
        "white_rim": 0xb8aa9a,
        "black_base": 0x1e2228,
        "black_vein": 0x14171c,
        "black_rim": 0x7e8894,
        "cube_style": "machined_metal",
        "cube_body": 0x434952,
        "cube_grain": 0x30353d,
        "cube_medallion": None,
        "cube_numeral": 0xf4f6f8,
        "cube_font": FONT_HELVETICA,
        "dice_style": "casino_translucent",
        "die_light": 0xece8e1,
        "die_light_pip": 0x1d2025,
        "die_dark": 0xb54b32,
        "die_dark_pip": 0xfaf6f0,
    },
    {
        "id": "ion",
        "seed": 97,
        "grade_temp": "cool",
        "tip_fade": 0.16,
        "frame_type": "monolith",
        "frame_base": 0x192038,
        "frame_grain": 0x121629,
        "slotted_trays": False,
        "briefcase_seam": False,
        "hinges": None,
        "inlay_hex": 0x5d8fa8,
        "surface_style": "technical_felt",
        "felt": 0x222748,
        "point_light": 0x5ca7bc,
        "point_dark": 0x4b3f7d,
        "stitched_points": False,
        "checker_style": "concave_ceramic",
        "white_base": 0xf3dfeb,
        "white_vein": 0xd4b6ca,
        "white_rim": 0xb6a8c4,
        "black_base": 0x264472,
        "black_vein": 0x162b4d,
        "black_rim": 0x76b4cf,
        "cube_style": "machined_metal",
        "cube_body": 0x31385e,
        "cube_grain": 0x222745,
        "cube_medallion": None,
        "cube_numeral": 0xf3f5ff,
        "cube_font": FONT_HELVETICA,
        "dice_style": "casino_translucent",
        "die_light": 0xf3e8fa,
        "die_light_pip": 0x201d3b,
        "die_dark": 0x4e3f96,
        "die_dark_pip": 0xf6f0ff,
    },
    # --- Boutique Tournament Briefcase: Leonie (Rose Alcantara, Plum Rosewood & Rose Gold) ---
    {
        "id": "leonie",
        "seed": 113,
        "grade_temp": "warm",
        "tip_fade": 0.10,
        "frame_type": "wood",
        "frame_base": 0x54253d,
        "frame_grain": 0x371628,
        "slotted_trays": True,
        "briefcase_seam": True,
        "hinges": 0xebb7ac,
        "inlay_hex": 0xe0a2b8,
        "surface_style": "alcantara",
        "felt": 0xf0b8d2,
        "felt_top": 0xf6c7dd,
        "felt_bottom": 0xeaa9c7,
        "point_light": 0xebc3d5,
        "point_dark": 0xa84b7d,
        "stitched_points": False,
        "field_emblem": {
            "color": 0x763753,
            "opacity": 0.16,
            "svg": (
                '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 534 414">'
                '<rect width="534" height="414" fill="black"/>'
                '<path fill="white" transform="translate(78 156) scale(.91)" '
                'd="M15 107C26 96 30 81 33 69C29 76 23 79 16 80'
                'C21 74 23 66 23 59C18 65 11 67 4 67C12 62 16 56 18 48'
                'C21 34 28 27 39 23L34 8Q43 13 47 22C54 21 59 23 64 25'
                'L88 1L75 31C78 35 81 41 85 46L96 56Q101 60 97 65'
                'L90 72Q85 76 79 73L68 67Q61 67 55 61'
                'Q51 73 57 82C64 94 75 101 84 108Q51 114 15 107Z"/>'
                '</svg>'
            ),
        },
        "checker_style": "veined_dish_hybrid",
        "white_base": 0xfff3f9,
        "white_vein": 0xc988a8,
        "white_rim": 0xd496b5,
        "black_base": 0x5c274c,
        "black_vein": 0xe6aed0,
        "black_rim": 0x9b5f86,
        "cube_style": "machined_metal",
        "cube_body": 0xd69b97,
        "cube_grain": 0xb37672,
        "cube_medallion": 0xfff2f8,
        "cube_numeral": 0x4e213e,
        "cube_font": FONT_GEORGIA_BOLD,
        "dice_style": "pearlized_rounded",
        "die_light": 0xffedf5,
        "die_light_pip": 0x4e213e,
        "die_dark": 0x632e54,
        "die_dark_pip": 0xffeff7,
    },
    # --- Boutique Tournament Briefcase: Miami (Turquoise Wood, Coral Alcantara & Cobalt Marble) ---
    {
        "id": "miami",
        "seed": 137,
        "grade_temp": "neutral",
        "tip_fade": 0.04,
        "frame_type": "wood",
        "frame_base": 0x82dfec,
        "frame_grain": 0x22a8c8,
        "wood_trays": True,
        "slotted_trays": True,
        "briefcase_seam": True,
        "hinges": 0xdcb968,
        "inlay_hex": None,
        "surface_style": "alcantara",
        "felt": 0xf29ca0,
        "felt_top": 0xf6a6aa,
        "felt_bottom": 0xee9297,
        "point_light": 0xf2db86,
        "point_dark": 0xbde0db,
        "stitched_points": False,
        "checker_style": "veined_marble",
        "white_base": 0xf0eee7,
        "white_vein": 0xa8acaf,
        "white_rim": 0xc2bfb5,
        "black_base": 0x1e4ad8,
        "black_vein": 0x86b0ff,
        "black_rim": 0x3562dc,
        "cube_style": "wood_25d",
        "cube_body": 0x624330,
        "cube_grain": 0x3b2518,
        "cube_medallion": 0xf0eee8,
        "cube_numeral": 0x1d130d,
        "cube_font": FONT_GEORGIA_BOLD,
        "dice_style": "pearlized_rounded",
        "die_light": 0xf4f6fa,
        "die_light_pip": 0x1b46ce,
        "die_dark": 0x1d4ad6,
        "die_dark_pip": 0xf5f8ff,
    },
]


def generate_one_theme(cfg: dict) -> str:
    t0 = time.time()
    tid = cfg["id"]

    # 1. Board base (1360x940 WebP)
    board_rgb = render_board_rgba(cfg)
    save_webp(ASSETS_DIR / "boards" / f"{tid}.webp", board_rgb, quality=86)

    # 2. Checkers (6 variants x white/black, 192x192 RGBA WebP)
    for v in range(6):
        w_rgba = render_checker_rgba(
            192, cfg["checker_style"],
            hex_rgb(cfg["white_base"]), hex_rgb(cfg["white_vein"]), hex_rgb(cfg["white_rim"]),
            cfg["seed"] + 1000 + v * 37, True,
        )
        save_webp(ASSETS_DIR / "checkers" / f"{tid}-white-{v}.webp", w_rgba, quality=86, alpha_quality=96)

        b_rgba = render_checker_rgba(
            192, cfg["checker_style"],
            hex_rgb(cfg["black_base"]), hex_rgb(cfg["black_vein"]), hex_rgb(cfg["black_rim"]),
            cfg["seed"] + 2000 + v * 37, False,
        )
        save_webp(ASSETS_DIR / "checkers" / f"{tid}-black-{v}.webp", b_rgba, quality=86, alpha_quality=96)

    # 3. Doubling cube faces (2, 4, 8, 16, 32, 64; 160x160 RGBA WebP)
    med = hex_rgb(cfg["cube_medallion"]) if cfg["cube_medallion"] is not None else None
    for val in CUBE_VALUES:
        c_rgba = render_cube_rgba(
            160, val, cfg["cube_style"],
            hex_rgb(cfg["cube_body"]), hex_rgb(cfg["cube_grain"]),
            med, hex_rgb(cfg["cube_numeral"]), cfg["cube_font"],
            cfg["seed"] + 5000,
        )
        save_webp(ASSETS_DIR / "cubes" / f"{tid}-{val}.webp", c_rgba, quality=88, alpha_quality=96)

    # 4. Dice faces (1..6 x white/black; 128x128 RGBA WebP)
    for face in range(1, 7):
        wd_rgba = render_die_rgba(
            128, face, cfg["dice_style"],
            hex_rgb(cfg["die_light"]), hex_rgb(cfg["die_light_pip"]),
            cfg["seed"] + 6000 + face,
        )
        save_webp(ASSETS_DIR / "dice" / f"{tid}-white-{face}.webp", wd_rgba, quality=88, alpha_quality=96)

        bd_rgba = render_die_rgba(
            128, face, cfg["dice_style"],
            hex_rgb(cfg["die_dark"]), hex_rgb(cfg["die_dark_pip"]),
            cfg["seed"] + 7000 + face,
        )
        save_webp(ASSETS_DIR / "dice" / f"{tid}-black-{face}.webp", bd_rgba, quality=88, alpha_quality=96)

    return f"{tid}: done in {time.time() - t0:.2f}s"


def main() -> None:
    parser = argparse.ArgumentParser(description="Generate NeonDojo built-in 3D WebP board assets.")
    parser.add_argument("--themes", nargs="*", help="Optional subset of theme IDs to regenerate.")
    parser.add_argument("--workers", type=int, default=min(9, os.cpu_count() or 4))
    args = parser.parse_args()

    selected = THEMES
    if args.themes:
        wanted = set(args.themes)
        selected = [t for t in THEMES if t["id"] in wanted]
        if not selected:
            raise SystemExit(f"No matching themes in {wanted}")

    t_all = time.time()
    with concurrent.futures.ProcessPoolExecutor(max_workers=args.workers) as pool:
        for msg in pool.map(generate_one_theme, selected):
            print(msg, flush=True)
    print(f"Generated {len(selected)} theme(s) in {time.time() - t_all:.2f}s")


if __name__ == "__main__":
    main()
