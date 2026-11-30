#!/usr/bin/env python3
"""
Bake self-contained neural optical-flow `assets/motion.jb6` for Pawkit (小兜)
using Dyadic Recursive RIFE v4.9 Ensemble + Dual-Background Exact RGBA Matting.

Guarantees:
- 100% preservation of all 109 canonical sequence names plus auto-discovered 8-frame sitting clips + entry/exit bridges.
- Exact byte-identical keyframe endpoints (`sub == 0` and final frame) matching `assets/keys/*.png`.
- Dual-mode Smith-Blinn matting:
  - Canonical 109 base clips/bridges: White/Charcoal Smith-Blinn (`_rife_step_wb`, `target_semi = 1140`).
  - White-fur extended GIF clips/bridges: Orthogonal Chroma Green/Magenta + Despill (`_rife_step_chroma`).
- Incremental RIFE caching: automatically detects and reuses already RIFE-baked sequences whose endpoints match `assets/keys/*.png`.
"""

import concurrent.futures
import hashlib
import os
import shutil
import struct
import sys
import time
import zlib
import numpy as np
from PIL import Image

_WORKER_SESS = None

# Mode 1: Canonical 109 base sequences (White / Charcoal Smith-Blinn)
_BG1_WB = np.array([1.0, 1.0, 1.0], dtype=np.float32).reshape(1, 3, 1, 1)
_BG2_WB = np.array([0.05, 0.05, 0.05], dtype=np.float32).reshape(1, 3, 1, 1)

# Mode 2: Extended white-fur GIF clips (Orthogonal Green / Magenta Chroma + Despill)
_BG1_CH = np.array([0.05, 0.95, 0.08], dtype=np.float32).reshape(1, 3, 1, 1)
_BG2_CH = np.array([0.95, 0.05, 0.92], dtype=np.float32).reshape(1, 3, 1, 1)
_DIFF_CH = _BG1_CH - _BG2_CH
_DENOM_CH = float(np.sum(_DIFF_CH * _DIFF_CH))


def _init_worker(model_path: str, intra_threads: int) -> None:
    global _WORKER_SESS
    import onnxruntime as ort

    so = ort.SessionOptions()
    so.intra_op_num_threads = intra_threads
    so.inter_op_num_threads = 1
    so.graph_optimization_level = ort.GraphOptimizationLevel.ORT_ENABLE_ALL
    _WORKER_SESS = ort.InferenceSession(
        model_path, sess_options=so, providers=["CPUExecutionProvider"]
    )


def _rife_step_wb(a_u8: np.ndarray, b_u8: np.ndarray, t: float, target_semi: int = 1140) -> np.ndarray:
    af = a_u8.astype(np.float32) / 255.0
    bf = b_u8.astype(np.float32) / 255.0
    pa = np.transpose(af[:, :, :3], (2, 0, 1))[None]
    aa = np.transpose(af[:, :, 3:4], (2, 0, 1))[None]
    pb = np.transpose(bf[:, :, :3], (2, 0, 1))[None]
    ab = np.transpose(bf[:, :, 3:4], (2, 0, 1))[None]

    w0 = np.clip(pa + (1.0 - aa) * _BG1_WB, 0.0, 1.0)
    w1 = np.clip(pb + (1.0 - ab) * _BG1_WB, 0.0, 1.0)
    k0 = np.clip(pa + (1.0 - aa) * _BG2_WB, 0.0, 1.0)
    k1 = np.clip(pb + (1.0 - ab) * _BG2_WB, 0.0, 1.0)

    ts = np.array([t], dtype=np.float32)
    cw = _WORKER_SESS.run(None, {"img0": w0, "img1": w1, "timestep": ts})[0]
    ck = _WORKER_SESS.run(None, {"img0": k0, "img1": k1, "timestep": ts})[0]

    alpha = np.clip(1.0 - np.mean(cw - ck, axis=1, keepdims=True) / 0.95, 0.0, 1.0)
    premul = np.clip(
        0.5 * ((cw - (1.0 - alpha) * _BG1_WB) + (ck - (1.0 - alpha) * _BG2_WB)),
        0.0,
        np.maximum(alpha, 1e-6),
    )

    lo_f, hi_f = 0.14, 0.88
    raw_semi = int(((alpha >= (25.0 / 255.0)) & (alpha <= (220.0 / 255.0))).sum())
    if raw_semi > target_semi:
        extra = min(1.0, (raw_semi - target_semi) / 1050.0)
        lo_f = 0.14 + 0.19 * extra
        hi_f = 0.88 - 0.15 * extra

    alpha_new = np.clip((alpha - lo_f) / (hi_f - lo_f), 0.0, 1.0)
    blend_k = (
        0.35
        if raw_semi <= target_semi
        else min(1.0, 0.55 + 0.45 * ((raw_semi - target_semi) / 780.0))
    )
    alpha_out = alpha * (1.0 - blend_k) + alpha_new * blend_k
    alpha_out = np.where(alpha_out < (3.0 / 255.0), 0.0, alpha_out)
    scale = np.where(alpha > 1e-4, alpha_out / np.maximum(alpha, 1e-4), 0.0)
    premul_out = np.clip(premul * scale, 0.0, alpha_out)

    rgba = np.concatenate([premul_out, alpha_out], axis=1)[0]
    rgba = np.transpose(rgba, (1, 2, 0))
    return np.clip(np.round(rgba * 255.0), 0, 255).astype(np.uint8)


def _rife_step_chroma(a_u8: np.ndarray, b_u8: np.ndarray, t: float) -> np.ndarray:
    af = a_u8.astype(np.float32) / 255.0
    bf = b_u8.astype(np.float32) / 255.0
    pa = np.transpose(af[:, :, :3], (2, 0, 1))[None]
    aa = np.transpose(af[:, :, 3:4], (2, 0, 1))[None]
    pb = np.transpose(bf[:, :, :3], (2, 0, 1))[None]
    ab = np.transpose(bf[:, :, 3:4], (2, 0, 1))[None]

    w0 = np.clip(pa + (1.0 - aa) * _BG1_CH, 0.0, 1.0)
    w1 = np.clip(pb + (1.0 - ab) * _BG1_CH, 0.0, 1.0)
    k0 = np.clip(pa + (1.0 - aa) * _BG2_CH, 0.0, 1.0)
    k1 = np.clip(pb + (1.0 - ab) * _BG2_CH, 0.0, 1.0)

    ts = np.array([t], dtype=np.float32)
    cw = _WORKER_SESS.run(None, {"img0": w0, "img1": w1, "timestep": ts})[0]
    ck = _WORKER_SESS.run(None, {"img0": k0, "img1": k1, "timestep": ts})[0]

    bg1_prob = np.clip((cw[:, 1:2] - np.maximum(cw[:, 0:1], cw[:, 2:3])) / 0.87, 0.0, 1.0)
    bg2_prob = np.clip((np.minimum(ck[:, 0:1], ck[:, 2:3]) - ck[:, 1:2] - 0.03) / 0.84, 0.0, 1.0)
    a1 = 1.0 - bg1_prob
    a2 = 1.0 - bg2_prob
    sb_alpha = np.clip(1.0 - np.sum((cw - ck) * _DIFF_CH, axis=1, keepdims=True) / _DENOM_CH, 0.0, 1.0)
    alpha = np.minimum(sb_alpha, np.sqrt(a1 * a2 + 1e-8))

    rgb1 = np.clip((cw - (1.0 - a1) * _BG1_CH) / np.maximum(a1, 1e-3), 0.0, 1.0)
    rgb2 = np.clip((ck - (1.0 - a2) * _BG2_CH) / np.maximum(a2, 1e-3), 0.0, 1.0)
    rgb = (rgb1 * a1 + rgb2 * a2) / np.maximum(a1 + a2, 1e-4)
    r, g, b = rgb[:, 0:1], rgb[:, 1:2], rgb[:, 2:3]
    is_sapphire = b > (r + 0.035)
    g = np.minimum(g, np.where(is_sapphire, np.maximum(r, b), r + 0.008))
    mag_excess = np.maximum(0.0, np.minimum(r, b) - (g + 0.025))
    rgb_clean = np.clip(np.concatenate([r - mag_excess, g, b - mag_excess], axis=1), 0.0, 1.0)

    lo_f, hi_f = 0.14, 0.88
    raw_semi = int(((alpha >= (25.0 / 255.0)) & (alpha <= (220.0 / 255.0))).sum())
    if raw_semi > 1050:
        extra = min(1.0, (raw_semi - 1050) / 900.0)
        lo_f = 0.14 + 0.22 * extra
        hi_f = 0.88 - 0.16 * extra

    alpha_new = np.clip((alpha - lo_f) / (hi_f - lo_f), 0.0, 1.0)
    blend_k = (
        0.38
        if raw_semi <= 1050
        else min(1.0, 0.58 + 0.42 * ((raw_semi - 1050) / 700.0))
    )
    alpha_out = alpha * (1.0 - blend_k) + alpha_new * blend_k
    alpha_out = np.where(alpha_out < (3.0 / 255.0), 0.0, alpha_out)
    premul_out = np.clip(rgb_clean * alpha_out, 0.0, alpha_out)

    rgba = np.concatenate([premul_out, alpha_out], axis=1)[0]
    rgba = np.transpose(rgba, (1, 2, 0))
    return np.clip(np.round(rgba * 255.0), 0, 255).astype(np.uint8)


def _compress_bgra_raw_deflate(rgba_u8: np.ndarray) -> bytes:
    bgra = np.empty_like(rgba_u8)
    bgra[:, :, 0] = rgba_u8[:, :, 2]
    bgra[:, :, 1] = rgba_u8[:, :, 1]
    bgra[:, :, 2] = rgba_u8[:, :, 0]
    bgra[:, :, 3] = rgba_u8[:, :, 3]
    co = zlib.compressobj(level=6, method=zlib.DEFLATED, wbits=-15)
    return co.compress(bgra.tobytes()) + co.flush()


def _count_blob_semi(blob: bytes) -> int:
    raw = zlib.decompress(blob, -15)
    arr = np.frombuffer(raw, dtype=np.uint8).reshape(256, 256, 4)
    a = arr[:, :, 3]
    return int(((a >= 25) & (a <= 220)).sum())


def _bake_pair_task(args):
    pair_key, mode, a_u8, b_u8 = args
    step_fn = _rife_step_wb if mode == "wb" else _rife_step_chroma
    out = [None] * 25
    out[0] = a_u8
    out[24] = b_u8

    # Level 1: midpoint 12
    out[12] = step_fn(out[0], out[24], 0.5)
    # Level 2: quarters 6, 18
    out[6] = step_fn(out[0], out[12], 0.5)
    out[18] = step_fn(out[12], out[24], 0.5)
    # Level 3: eighths 3, 9, 15, 21
    for s in (3, 9, 15, 21):
        out[s] = step_fn(out[s - 3], out[s + 3], 0.5)
    # Level 4: trisect each 3-step span with RIFE at 1/3 and 2/3
    for base in range(0, 24, 3):
        out[base + 1] = step_fn(out[base], out[base + 3], 1.0 / 3.0)
        out[base + 2] = step_fn(out[base], out[base + 3], 2.0 / 3.0)

    max_semi = max(int(((f[:, :, 3] >= 25) & (f[:, :, 3] <= 220)).sum()) for f in out)
    max_diff = max(
        float(np.abs(out[i + 1].astype(np.int16) - out[i].astype(np.int16)).mean())
        for i in range(24)
    )
    compressed = [_compress_bgra_raw_deflate(f) for f in out]
    return pair_key, compressed, max_semi, max_diff


def load_key_premul(keys_dir: str, name: str, idx: int, flip: bool = False) -> np.ndarray:
    path = os.path.join(keys_dir, f"{name}-{idx:02d}.png")
    im = np.array(Image.open(path).convert("RGBA"), dtype=np.uint16)
    a = im[:, :, 3:4]
    rgb = (im[:, :, :3] * a + 127) // 255
    premul = np.concatenate([rgb, a], axis=-1).astype(np.uint8)
    if flip:
        premul = premul[:, ::-1, :].copy()
    return premul


def read_jb6_sequences_with_blobs(jb6_path: str):
    with open(jb6_path, "rb") as f:
        buf = f.read()
    magic = buf[:4]
    assert magic == b"JB6M", f"Unexpected magic: {magic}"
    size, steps, seq_count = struct.unpack_from("<iii", buf, 4)
    assert size == 256 and steps == 24
    cur = 16
    seqs = []
    for _ in range(seq_count):
        nlen = struct.unpack_from("<i", buf, cur)[0]
        cur += 4
        name = buf[cur : cur + nlen].decode("utf-8")
        cur += nlen
        fcnt = struct.unpack_from("<i", buf, cur)[0]
        cur += 4
        blobs = []
        for _ in range(fcnt):
            sz = struct.unpack_from("<i", buf, cur)[0]
            cur += 4
            blobs.append(buf[cur : cur + sz])
            cur += sz
        seqs.append((name, fcnt, blobs))
    return seqs


def main() -> None:
    t0 = time.time()
    force_rebake_base = "--force-rebake-base" in sys.argv
    force_rebake_extra = "--force-rebake-extra" in sys.argv
    pos_args = [a for a in sys.argv[1:] if not a.startswith("--")]

    project_root = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
    dst_assets = os.path.join(project_root, "resources")
    dst_keys = os.path.join(dst_assets, "keys")

    local_app_data = os.environ.get("LOCALAPPDATA", "")
    pawkit_installed_assets = os.path.join(local_app_data, "Programs", "Pawkit", "assets")
    legacy_installed_assets = os.path.join(local_app_data, "Programs", "Peeko", "assets")
    ref_assets = (
        pos_args[0]
        if len(pos_args) > 0
        else (
            dst_assets
            if os.path.isfile(os.path.join(dst_assets, "motion.jb6"))
            else (
                pawkit_installed_assets
                if local_app_data and os.path.isfile(os.path.join(pawkit_installed_assets, "motion.jb6"))
                else legacy_installed_assets
            )
        )
    )
    local_tool_model = os.path.join(project_root, "target", "tools", "rife49.onnx")
    env_model = os.environ.get("RIFE_MODEL_PATH", "").strip()
    model_path = (
        pos_args[1]
        if len(pos_args) > 1
        else (env_model if env_model else local_tool_model)
    )

    ref_jb6 = os.path.join(ref_assets, "motion.jb6")
    assert os.path.isfile(ref_jb6), f"Missing reference motion.jb6: {ref_jb6}"

    os.makedirs(dst_keys, exist_ok=True)
    if os.path.abspath(ref_assets) != os.path.abspath(dst_assets):
        shutil.copy2(os.path.join(ref_assets, "props.png"), os.path.join(dst_assets, "props.png"))
        ref_keys = os.path.join(ref_assets, "keys")
        copied_keys = 0
        for fn in sorted(os.listdir(ref_keys)):
            if fn.endswith(".png"):
                shutil.copy2(os.path.join(ref_keys, fn), os.path.join(dst_keys, fn))
                copied_keys += 1
        print(f"[1/4] Synced props.png + {copied_keys} base keyframe PNGs -> {dst_assets}", flush=True)
    else:
        print(f"[1/4] Using in-place keyframes in {dst_assets}", flush=True)

    ref_seqs = read_jb6_sequences_with_blobs(ref_jb6)
    base_names = {name for name, _, _ in ref_seqs}
    seqs = [(name, fcnt) for name, fcnt, _ in ref_seqs]
    existing_names = set(base_names)

    # Auto-discover any 8-frame extra sitting clips present in assets/keys
    extra_sitting_clips = [
        "blink",
        "chase-tail",
        "jump",
        "nuzzle",
        "pounce",
        "scratch-ear",
        "tail-wag",
        "wave",
        "yawn",
    ]
    reaction_only_clips = {"pet-head", "pet-back", "crouch", "sleep"}
    for fn in sorted(os.listdir(dst_keys)):
        if fn.endswith("-00.png"):
            cand = fn[:-7]
            if (
                cand not in existing_names
                and cand not in extra_sitting_clips
                and cand not in reaction_only_clips
            ):
                if os.path.isfile(os.path.join(dst_keys, f"{cand}-07.png")):
                    extra_sitting_clips.append(cand)

    for clip in extra_sitting_clips:
        if os.path.isfile(os.path.join(dst_keys, f"{clip}-00.png")):
            if clip not in existing_names:
                seqs.append((clip, 7 * 24 + 1))
                existing_names.add(clip)
            for b_seq in (f"bridge:frontsit:7:{clip}:0", f"bridge:{clip}:7:frontsit:7"):
                if b_seq not in existing_names:
                    seqs.append((b_seq, 25))
                    existing_names.add(b_seq)

    # Check existing out_jb6 for reusable RIFE-baked base and extended sequences
    out_jb6 = os.path.join(dst_assets, "motion.jb6")
    cached_base_blobs = {}
    cached_extra_blobs = {}
    if os.path.isfile(out_jb6):
        out_entries = read_jb6_sequences_with_blobs(out_jb6)
        out_map = {name: (fcnt, blobs) for name, fcnt, blobs in out_entries}
        # Legacy cross-dissolve JB6 has ~2150+ semi pixels on bridge:walk:0:settle:0 midpoint (frame 12),
        # whereas RIFE v4.9 JB6 has <= 1420 semi pixels.
        probe = out_map.get("bridge:walk:0:settle:0")
        base_is_rife = (
            probe is not None
            and len(probe[1]) == 25
            and _count_blob_semi(probe[1][12]) <= 1550
        )
        for name, (fcnt, blobs) in out_map.items():
            if len(blobs) != fcnt:
                continue
            if name in base_names:
                if base_is_rife and not force_rebake_base:
                    cached_base_blobs[name] = blobs
            else:
                if not force_rebake_extra:
                    cached_extra_blobs[name] = blobs

    print(
        f"[2/4] Catalog ready: {len(seqs)} sequences ({len(base_names)} canonical base + "
        f"{len(seqs) - len(base_names)} extended), {sum(c for _, c in seqs)} total frames "
        f"(cached RIFE base={len(cached_base_blobs)}, cached RIFE extended={len(cached_extra_blobs)})",
        flush=True,
    )

    def resolve_segments(seq_name: str, fcnt: int):
        if seq_name.startswith("bridge:"):
            _, c1, k1, c2, k2 = seq_name.split(":")
            f1 = c1.endswith("-left")
            b1 = c1[:-5] if f1 else c1
            f2 = c2.endswith("-left")
            b2 = c2[:-5] if f2 else c2
            return [(load_key_premul(dst_keys, b1, int(k1), f1), load_key_premul(dst_keys, b2, int(k2), f2))]
        if seq_name == "walk":
            ks = [load_key_premul(dst_keys, "walk", i, False) for i in range(8)]
            return [(ks[i], ks[(i + 1) % 8]) for i in range(8)]
        n_segs = (fcnt - 1) // 24
        ks = [load_key_premul(dst_keys, seq_name, i, False) for i in range(n_segs + 1)]
        return [(ks[i], ks[i + 1]) for i in range(n_segs)]

    static_compressed = {}
    canon_tasks = {}
    seq_plan = []

    for name, fcnt in seqs:
        is_base = name in base_names
        mode = "wb" if is_base else "chroma"
        segs = resolve_segments(name, fcnt)

        cand_cache = cached_base_blobs.get(name) if is_base else cached_extra_blobs.get(name)
        if cand_cache is not None and len(cand_cache) == fcnt:
            ep0 = _compress_bgra_raw_deflate(segs[0][0])
            ep_end = (
                _compress_bgra_raw_deflate(segs[0][0])
                if name == "walk"
                else _compress_bgra_raw_deflate(segs[-1][1])
            )
            end_ok = True if name == "walk" else (cand_cache[-1] == ep_end)
            if cand_cache[0] == ep0 and end_ok:
                seq_plan.append((name, fcnt, ("preserved", cand_cache)))
                continue

        seg_refs = []
        for a_u8, b_u8 in segs:
            ha = hashlib.md5(a_u8.tobytes()).hexdigest()
            hb = hashlib.md5(b_u8.tobytes()).hexdigest()
            if ha == hb:
                if ha not in static_compressed:
                    c_bytes = _compress_bgra_raw_deflate(a_u8)
                    static_compressed[ha] = [c_bytes] * 25
                seg_refs.append(("static", ha, False))
            else:
                if ha < hb:
                    pkey = (mode, ha, hb)
                    rev = False
                    if pkey not in canon_tasks:
                        canon_tasks[pkey] = (pkey, mode, a_u8, b_u8)
                else:
                    pkey = (mode, hb, ha)
                    rev = True
                    if pkey not in canon_tasks:
                        canon_tasks[pkey] = (pkey, mode, b_u8, a_u8)
                seg_refs.append(("rife", pkey, rev))
        seq_plan.append((name, fcnt, ("baked", seg_refs)))

    baked_pairs = {}
    global_max_semi = 0
    global_max_diff = 0.0
    total_tasks = len(canon_tasks)

    if total_tasks > 0:
        assert os.path.isfile(model_path), (
            f"Missing RIFE ONNX model (set RIFE_MODEL_PATH or place at target/tools/rife49.onnx): {model_path}"
        )
        cpu_total = os.cpu_count() or 8
        workers = min(8, max(2, cpu_total // 3))
        intra = max(1, cpu_total // workers)
        print(
            f"[3/4] Baking {total_tasks} unique RIFE pairs (x23 neural steps = {total_tasks*23} inferences) "
            f"across {workers} processes x {intra} threads...",
            flush=True,
        )
        done = 0
        with concurrent.futures.ProcessPoolExecutor(
            max_workers=workers, initializer=_init_worker, initargs=(model_path, intra)
        ) as pool:
            for pkey, comp_list, m_semi, m_diff in pool.map(_bake_pair_task, canon_tasks.values()):
                baked_pairs[pkey] = comp_list
                global_max_semi = max(global_max_semi, m_semi)
                global_max_diff = max(global_max_diff, m_diff)
                done += 1
                if done % 20 == 0 or done == total_tasks:
                    print(
                        f"      Progress: {done}/{total_tasks} pairs ({time.time() - t0:.1f}s) | "
                        f"max_semi={global_max_semi}, max_step_diff={global_max_diff:.3f}",
                        flush=True,
                    )
    else:
        print("[3/4] All 136 RIFE sequences already cached and endpoint-verified!", flush=True)

    tmp_jb6 = out_jb6 + ".tmp"
    written_frames = 0
    with open(tmp_jb6, "wb") as f:
        f.write(b"JB6M")
        f.write(struct.pack("<iii", 256, 24, len(seq_plan)))
        for name, fcnt, (kind_plan, payload) in seq_plan:
            name_bytes = name.encode("utf-8")
            if kind_plan == "preserved":
                frames_bytes = payload
            else:
                frames_bytes = []
                for idx_seg, (kind, key, rev) in enumerate(payload):
                    arr25 = (
                        static_compressed[key]
                        if kind == "static"
                        else (baked_pairs[key][::-1] if rev else baked_pairs[key])
                    )
                    frames_bytes.extend(arr25[:24])
                    if name != "walk" and idx_seg == len(payload) - 1:
                        frames_bytes.append(arr25[24])
            assert len(frames_bytes) == fcnt, f"Frame count mismatch on {name}: {len(frames_bytes)} != {fcnt}"
            f.write(struct.pack("<i", len(name_bytes)))
            f.write(name_bytes)
            f.write(struct.pack("<i", len(frames_bytes)))
            for blob in frames_bytes:
                f.write(struct.pack("<i", len(blob)))
                f.write(blob)
            written_frames += len(frames_bytes)

    os.replace(tmp_jb6, out_jb6)
    sz_mb = os.path.getsize(out_jb6) / (1024.0 * 1024.0)
    print(
        f"[4/4] Successfully wrote {out_jb6} ({sz_mb:.2f} MB, {written_frames} frames) in {time.time() - t0:.1f}s!",
        flush=True,
    )


if __name__ == "__main__":
    main()
