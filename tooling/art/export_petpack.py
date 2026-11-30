#!/usr/bin/env python3
"""
全物种通用 `.petpack` 角色包导出与面部特征点烘焙工具
--------------------------------------------------
配合 `pet-desktop-maker` 技能使用，解除原版仅识别蓝眼睛布偶猫的限制：
支持蓝眼 (blue)、琥珀黄眼 (amber)、翠绿眼 (green)、深褐/黑眼 (dark) 及轮廓几何兜底，
一键产出标准 `<id>.petpack/`（含 `pet-manifest.json` + `landmarks.json`）。

示例用法：
  python tooling/art/export_petpack.py \
      --assets ./resources \
      --out ./resources/petpacks/jinbao.petpack \
      --name "进宝" \
      --breed "海豹手套重点色布偶" \
      --eye-mode blue
"""

import argparse
import json
import shutil
from pathlib import Path
from PIL import Image


def match_iris_pixel(r: int, g: int, b: int, a: int, mode: str) -> bool:
    if a < 180:
        return False
    if mode == "blue":
        return b > 85 and b > r * 1.25 and b > g * 1.08
    if mode == "amber":
        return r > 135 and g > 85 and b < 80 and r > b * 1.8
    if mode == "green":
        return g > 95 and g > r * 1.18 and g > b * 1.18
    if mode == "dark":
        return r < 42 and g < 42 and b < 45
    return False


def extract_frame_landmark(png_path: Path, eye_mode: str) -> dict:
    img = Image.open(png_path).convert("RGBA").resize((256, 256), Image.Resampling.BILINEAR)
    px = img.load()

    min_x, min_y, max_x, max_y = 256, 256, 0, 0
    opaque_count = 0
    for y in range(256):
        for x in range(256):
            if px[x, y][3] > 60:
                opaque_count += 1
                if x < min_x:
                    min_x = x
                if x > max_x:
                    max_x = x
                if y < min_y:
                    min_y = y
                if y > max_y:
                    max_y = y

    if opaque_count < 40:
        return {"face": [128.0, 110.0, 34.0], "eyes": []}

    # 仅在身体上半区扫描虹膜候选像素，避免误将项圈/阴影当作眼睛
    head_max_y = min_y + int((max_y - min_y) * 0.62)
    iris_pts = []
    if eye_mode != "silhouette":
        for y in range(min_y, max(min_y + 1, head_max_y)):
            for x in range(min_x, max_x + 1):
                r, g, b, a = px[x, y]
                if match_iris_pixel(r, g, b, a, eye_mode):
                    iris_pts.append((x, y))

    eyes = []
    if len(iris_pts) >= 6:
        mid_x = sum(p[0] for p in iris_pts) / len(iris_pts)
        left_grp = [p for p in iris_pts if p[0] <= mid_x - 3.0]
        right_grp = [p for p in iris_pts if p[0] >= mid_x + 3.0]
        if len(left_grp) >= 3 and len(right_grp) >= 3:
            lx = sum(p[0] for p in left_grp) / len(left_grp)
            ly = sum(p[1] for p in left_grp) / len(left_grp)
            rx = sum(p[0] for p in right_grp) / len(right_grp)
            ry = sum(p[1] for p in right_grp) / len(right_grp)
            if 10.0 <= (rx - lx) <= 78.0 and abs(ry - ly) <= 24.0:
                eyes = [
                    [round(lx, 2), round(ly, 2), 6.2, 5.2],
                    [round(rx, 2), round(ry, 2), 6.2, 5.2],
                ]

    if len(eyes) == 2:
        fx = (eyes[0][0] + eyes[1][0]) * 0.5
        fy = (eyes[0][1] + eyes[1][1]) * 0.5 - 2.0
        fr = max(26.0, min(48.0, (eyes[1][0] - eyes[0][0]) * 1.35))
    else:
        # 闭眼睡姿/侧身舔毛：取上半身剪影质心作为头部抚摸锚点
        top_band = min_y + int((max_y - min_y) * 0.42)
        sx, sy, cnt = 0.0, 0.0, 0
        for y in range(min_y, max(min_y + 1, top_band)):
            for x in range(min_x, max_x + 1):
                if px[x, y][3] > 80:
                    sx += x
                    sy += y
                    cnt += 1
        if cnt > 0:
            fx, fy = sx / cnt, sy / cnt
        else:
            fx, fy = (min_x + max_x) * 0.5, min_y + (max_y - min_y) * 0.28
        fr = max(26.0, min(46.0, (max_x - min_x) * 0.24))

    return {
        "face": [round(fx, 2), round(fy, 2), round(fr, 2)],
        "eyes": eyes,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description="导出标准 .petpack 多宠物角色包")
    parser.add_argument("--assets", required=True, help="源资产目录（含 motion.jb6, keys/, props.png）")
    parser.add_argument("--out", required=True, help="输出 .petpack 目录路径")
    parser.add_argument("--id", default="custom-pet", help="角色包英文 ID")
    parser.add_argument("--name", required=True, help="宠物昵称")
    parser.add_argument("--breed", default="可爱毛孩子", help="品种与毛色描述")
    parser.add_argument(
        "--eye-mode",
        choices=["blue", "amber", "green", "dark", "silhouette"],
        default="blue",
        help="虹膜颜色特征模式（非蓝眼宠物请选 amber/green/dark/silhouette）",
    )
    parser.add_argument("--link-motion", action="store_true", help="对大体积 motion.jb6 使用硬链接节省磁盘")
    args = parser.parse_args()

    src = Path(args.assets).resolve()
    dst = Path(args.out).resolve()
    keys_src = src / "keys"
    motion_src = src / "motion.jb6"
    props_src = src / "props.png"

    if not keys_src.is_dir() or not props_src.is_file():
        raise SystemExit(f"源目录缺少必要资产 (keys/ / props.png): {src}")

    dst.mkdir(parents=True, exist_ok=True)
    keys_dst = dst / "keys"
    if keys_dst.exists():
        shutil.rmtree(keys_dst)
    shutil.copytree(keys_src, keys_dst)
    shutil.copy2(props_src, dst / "props.png")

    has_motion = motion_src.is_file()
    if has_motion:
        motion_dst = dst / "motion.jb6"
        if not motion_dst.exists():
            if args.link_motion:
                motion_dst.hardlink_to(motion_src)
            else:
                shutil.copy2(motion_src, motion_dst)

    frames = {}
    for png in sorted(keys_dst.rglob("*.png")):
        rel_key = png.relative_to(keys_dst).with_suffix("").as_posix()
        frames[rel_key] = extract_frame_landmark(png, args.eye_mode)

    landmarks = {"version": 1, "eye_mode": args.eye_mode, "frames": frames}
    (dst / "landmarks.json").write_text(
        json.dumps(landmarks, ensure_ascii=False, indent=2), encoding="utf-8"
    )

    manifest = {
        "format_version": 1,
        "id": args.id,
        "author": "PetDesktopMaker",
        "description": f"{args.name} ({args.breed}) 桌面陪伴角色包",
        "profile": {
            "name": args.name,
            "breed": args.breed,
            "birthday": "2024-05-20",
            "home_date": "2024-08-15",
            "weight_kg": 5.0,
            "personality": "Gentle",
        },
        "motion_file": "motion.jb6" if has_motion else "",
        "keys_dir": "keys",
        "props_file": "props.png",
        "landmarks_file": "landmarks.json",
        "icon_file": None,
    }
    (dst / "pet-manifest.json").write_text(
        json.dumps(manifest, ensure_ascii=False, indent=2), encoding="utf-8"
    )
    print(f"已导出标准角色包：{dst}（共烘焙 {len(frames)} 帧面部关键点）")


if __name__ == "__main__":
    main()
