"""Read-only checks for Pawkit petpacks, window perches, office strips and edge blinks."""

import argparse
import json
import re
import sys
from pathlib import Path

from PIL import Image


REQUIRED_CLIPS = {
    "frontsit", "sleep", "walk", "settle", "stretch",
    "groom", "crouch", "play", "roll", "eat",
}
FRAME_SIZE = 256
BOW_FRAMES = 8
JINBAO_NAP_FRAMES = 12
TIMING_GIF = "03-walk-right.gif"
OLD_ACTION_GIFS = {
    "01-sit-blink", "02-sleep-breathe", "03-walk-right", "04-wake-to-stand",
    "05-stretch", "06-groom", "07-play", "08-roll", "09-petted-head", "10-eat",
}


def read_object(path):
    data = json.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError(f"{path.name}: expected a JSON object")
    return data


def asset_path(root, name, value, *, forbid_parent=False):
    if not isinstance(value, str) or not value.strip() or Path(value).is_absolute():
        raise ValueError(f"{name}: expected a relative path inside the petpack")
    if forbid_parent and (".." in Path(value).parts or Path(value).drive):
        raise ValueError(f"{name}: expected an office asset relative to its own directory")
    path = (root / value).resolve()
    if not path.is_relative_to(root):
        raise ValueError(f"{name}: path leaves the petpack")
    return path


def read_alpha(path, size=None, formats=("PNG",)):
    with Image.open(path) as image:
        if image.format not in formats:
            raise ValueError(f"{path.name}: expected a {' or '.join(formats)}")
        if size and image.size != size:
            raise ValueError(f"{path.name}: size {image.size}, expected {size}")
        return image.convert("RGBA").getchannel("A")


def check_alpha(alpha, label, threshold=0):
    minimum, maximum = alpha.getextrema()
    if maximum <= threshold:
        raise ValueError(f"{label}: no visible pixels")
    if minimum > threshold:
        raise ValueError(f"{label}: missing transparent background")


def check_perch_clip(keys, clip, count):
    for index in range(count):
        stem = f"{clip}-{index:02d}"
        path = keys / f"{stem}.webp"
        if not path.is_file():
            path = keys / f"{stem}.png"
        if not path.is_file():
            raise ValueError(f"{keys}: missing {stem}.webp or {stem}.png")
        alpha = read_alpha(path, (FRAME_SIZE, FRAME_SIZE), ("WEBP", "PNG"))
        check_alpha(alpha, path.name)

    marks = keys / f"{clip}.face.json"
    with marks.open("rb") as stream:
        raw = stream.read(16 * 1024 + 1)
    if len(raw) > 16 * 1024:
        raise ValueError(f"{marks.name}: exceeds the 16 KiB loader limit")
    frames = json.loads(raw.decode("utf-8"))
    if not isinstance(frames, list) or len(frames) != count:
        raise ValueError(f"{marks.name}: expected an array with {count} frame landmarks")
    for index, frame in enumerate(frames):
        if not isinstance(frame, dict) or not coordinate(frame.get("face")):
            raise ValueError(f"{marks.name}: invalid face in frame {index:02d}")
        eyes = frame.get("eyes")
        if not isinstance(eyes, list) or not all(coordinate(eye) for eye in eyes):
            raise ValueError(f"{marks.name}: invalid eyes in frame {index:02d}")
    print(f"OK {clip}: {count} transparent frames and matching landmarks")


def check_perch_dir(keys):
    check_perch_clip(keys, "window-perch", 12)
    climb_assets = (keys / "window-climb.face.json").is_file() or any(
        keys.glob("window-climb-*.webp")
    ) or any(keys.glob("window-climb-*.png"))
    if climb_assets:
        check_perch_clip(keys, "window-climb", 4)
    else:
        print("Note: this directory does not supply the optional window-climb clip.")


def check_office_strip(path, frames, visible_rows=FRAME_SIZE):
    tile = FRAME_SIZE
    alpha = read_alpha(path, (frames * tile, tile))
    for index in range(frames):
        label = f"{path.name} frame {index + 1}"
        frame = alpha.crop((index * tile, 0, (index + 1) * tile, tile))
        check_alpha(frame, label)
        if frame.crop((0, 0, tile, visible_rows)).getextrema()[1] < 92:
            raise ValueError(f"{label}: no visible artwork above the neck cutoff")


def check_office_manifest(path):
    data = read_object(path)
    cutoff = data.get("neck_cutoff_y")
    anchor = data.get("face_anchor_x")
    if type(cutoff) is not int or not 2 <= cutoff <= FRAME_SIZE:
        raise ValueError(f"{path.name}: neck_cutoff_y must be an integer in 2..256")
    if type(anchor) not in (int, float) or not 0 <= anchor < FRAME_SIZE:
        raise ValueError(f"{path.name}: face_anchor_x is outside the canvas")
    # The 128-row runtime mask rounds odd source rows up.
    visible_rows = ((cutoff + 1) // 2) * 2

    def check_eyes(eyes, label):
        if not isinstance(eyes, list) or len(eyes) != 2 or not all(coordinate(eye) for eye in eyes):
            raise ValueError(f"{path.name}: {label} needs two valid eye points")
        if not (eyes[0][0] < eyes[1][0] and all(y < visible_rows for _, y in eyes)):
            raise ValueError(f"{path.name}: {label} eyes must be ordered left to right and above the cutoff")

    check_eyes(data.get("upright_eyes"), "upright")
    frames = data.get("frames")
    if not isinstance(frames, list) or len(frames) != BOW_FRAMES:
        raise ValueError(f"{path.name}: expected {BOW_FRAMES} bow frames")
    for index, frame in enumerate(frames):
        check_eyes(frame.get("eyes") if isinstance(frame, dict) else None, f"bow frame {index + 1}")

    paws = data.get("paws")
    if not isinstance(paws, list) or len(paws) != 2:
        raise ValueError(f"{path.name}: expected two front paw samples")
    for index, paw in enumerate(paws, 1):
        label = f"{path.name}: paw {index}"
        origin = paw.get("origin") if isinstance(paw, dict) else None
        size = paw.get("size") if isinstance(paw, dict) else None
        if not all(isinstance(pair, list) and len(pair) == 2
                   and all(type(value) is int for value in pair) for pair in (origin, size)):
            raise ValueError(f"{label}: origin and size must be integer pairs")
        if not all(start >= 0 and length >= 2 and start + length <= FRAME_SIZE
                   for start, length in zip(origin, size)):
            raise ValueError(f"{label}: sample rectangle is outside the source canvas")
        edges = paw.get("edges")
        if not isinstance(edges, list) or len(edges) != 6 or not all(
            isinstance(row, list) and len(row) == 2 and all(type(value) in (int, float) for value in row)
            and 0 <= row[0] < row[1] <= size[0] for row in edges
        ):
            raise ValueError(f"{label}: expected six ordered edge pairs inside the sample rectangle")
    check_office_strip(asset_path(path.parent, "bow_file", data.get("bow_file"), forbid_parent=True), BOW_FRAMES, visible_rows)
    print(f"OK {path.name}: bow strip, eye points and paw samples")


def check_edge_sprites(keys, require_images=False, require_blink=False):
    for kind in ("left", "bottom"):
        image = keys / f"edge-peek-{kind}.png"
        sidecar = image.with_suffix(".eyes.json")
        if not (require_images or require_blink or image.is_file() or sidecar.is_file()):
            continue
        alpha = read_alpha(image)
        check_alpha(alpha, image.name, threshold=96)
        if not (require_blink or sidecar.is_file()):
            continue
        eyes = json.loads(sidecar.read_text(encoding="utf-8"))
        if not isinstance(eyes, list) or len(eyes) != 2 or not all(
            isinstance(eye, list) and len(eye) == 5
            and all(type(value) in (int, float) and -1 <= value <= 1 for value in eye)
            for eye in eyes
        ):
            raise ValueError(f"{sidecar.name}: expected two [x, y, rx, ry, slant] eye landmarks")
        # Source landmarks are full-canvas UVs. The renderer crops alpha > 96.
        left, top, right, bottom = alpha.point(lambda value: 255 if value > 96 else 0).getbbox()
        for index, (x, y, rx, ry, slant) in enumerate(eyes, 1):
            horizontal = rx * alpha.width
            vertical = (abs(slant) + 2 * ry) * alpha.height
            center_x, center_y = x * alpha.width, y * alpha.height
            if (rx <= 0 or ry <= 0 or center_x - horizontal < left or center_x + horizontal > right
                    or center_y - vertical < top or center_y + vertical > bottom):
                raise ValueError(f"{sidecar.name}: eye {index} eyelid window exceeds the tight alpha crop")
        print(f"OK {sidecar.name}: both eyelid windows fit the tight alpha crop")


def check_keys(keys):
    clips = {}
    for key in sorted(keys.iterdir()):
        match = re.fullmatch(r"(.+)-(\d{2,})\.png", key.name)
        if match and key.is_file():
            name, number = match.groups()
            index = int(number)
            if key.name != f"{name}-{index:02}.png":
                raise ValueError(f"{key.name}: use the loader's two-digit numbering")
            clips.setdefault(name, []).append(index)
            check_alpha(read_alpha(key, (256, 256)), key.name)
    missing = REQUIRED_CLIPS - clips.keys()
    if missing:
        raise ValueError(f"missing required clips: {', '.join(sorted(missing))}")
    for name, indices in clips.items():
        if len(indices) > 64 or sorted(indices) != list(range(len(indices))):
            raise ValueError(f"{name}: use 1–64 consecutive frames starting at 00")
    return {name: len(indices) for name, indices in clips.items()}


def check_props(path):
    alpha = read_alpha(path)
    half_w = alpha.width // 2
    half_h = alpha.height // 2
    if half_w == 0 or half_h == 0:
        raise ValueError(f"{path.name}: expected a 2x2 prop sheet")
    for index in range(3):
        x, y = (index % 2) * half_w, (index // 2) * half_h
        cell = alpha.crop((x, y, x + half_w, y + half_h))
        if cell.getextrema()[1] < 180:
            raise ValueError(f"{path.name}: empty prop cell {index + 1}")


def check_gifs(folder, clips, notes):
    if not folder.is_dir():
        return
    timing_path = folder / TIMING_GIF
    if timing_path.is_file():
        with Image.open(timing_path) as timing:
            if timing.format != "GIF" or timing.n_frames != clips["walk"]:
                raise ValueError(f"{TIMING_GIF}: number of GIF frames must match walk PNGs")
    for gif in sorted(folder.iterdir()):
        if not gif.is_file() or gif.suffix.lower() != ".gif" or gif.stem in OLD_ACTION_GIFS:
            continue
        with Image.open(gif) as action:
            if action.format != "GIF":
                raise ValueError(f"{gif.name}: expected a GIF")
            if gif.stem in clips:
                notes.append(f"{gif.name} overrides {gif.stem} PNGs in the runtime")
            clips[gif.stem] = action.n_frames


def coordinate(value):
    return isinstance(value, list) and len(value) == 2 and all(
        type(number) in (int, float) and 0 <= number < 256 for number in value
    )


def check_landmarks(path, clips):
    data = read_object(path)
    marks = data.get("clips", {})
    if "frames" in data and not marks:
        raise ValueError(f"{path.name}: legacy frames table. Use clips with face and eye pairs")
    if not isinstance(marks, dict):
        raise ValueError(f"{path.name}: clips must be an object")
    for name, frames in marks.items():
        count = clips.get(name)
        if not isinstance(frames, list) or not frames or (count and len(frames) not in (1, count)):
            raise ValueError(f"{path.name}: {name} needs one landmark or one per playback frame")
        for index, frame in enumerate(frames):
            if not isinstance(frame, dict) or not coordinate(frame.get("face")):
                raise ValueError(f"{path.name}: invalid face in {name} frame {index}")
            eyes = frame.get("eyes")
            if not isinstance(eyes, list) or not all(coordinate(eye) for eye in eyes):
                raise ValueError(f"{path.name}: invalid eyes in {name} frame {index}")
    stride = data.get("walk_stride_stage_px")
    if stride is not None and (type(stride) not in (int, float) or not 12 <= stride <= 400):
        raise ValueError(f"{path.name}: walk_stride_stage_px must be in 12..400")
    contacts = data.get("bowl_contacts", {})
    if not isinstance(contacts, dict):
        raise ValueError(f"{path.name}: bowl_contacts must be an object")
    for name in ("eat", "drink"):
        contact = contacts.get(name)
        if contact is None:
            continue
        if not isinstance(contact, dict) or not coordinate(contact.get("mouth")):
            raise ValueError(f"{path.name}: invalid {name} mouth")
        frames = contact.get("frames")
        if not isinstance(frames, list) or not frames or not all(
            type(index) is int and 0 <= index < clips.get(name, 0) for index in frames
        ):
            raise ValueError(f"{path.name}: invalid {name} contact frame index")


def check_petpack(args):
    root = args.pack.resolve()
    manifest = read_object(root / "pet-manifest.json")
    if type(manifest.get("format_version")) is not int or manifest["format_version"] != 1:
        raise ValueError("pet-manifest.json: expected format_version 1")
    profile = manifest.get("profile")
    if not isinstance(manifest.get("id"), str) or not manifest["id"].strip():
        raise ValueError("pet-manifest.json: specify a role id")
    if not isinstance(profile, dict) or not isinstance(profile.get("name"), str) or not profile["name"].strip():
        raise ValueError("pet-manifest.json: specify a profile name")
    for field in ("breed", "birthday", "home_date"):
        if not isinstance(profile.get(field), str):
            raise ValueError(f"pet-manifest.json: profile.{field} must be a string")
    if profile.get("personality") not in ("Gentle", "Clingy", "Aloof", "Playful"):
        raise ValueError("pet-manifest.json: invalid profile.personality")
    weight = profile.get("weight_kg")
    if type(weight) not in (int, float) or not 0 <= weight <= 3.4e38:
        raise ValueError("pet-manifest.json: invalid profile.weight_kg")
    for field in ("author", "description", "motion_file", "landmarks_file", "icon_file"):
        if field in manifest and not isinstance(manifest[field], str):
            if field != "icon_file" or manifest[field] is not None:
                raise ValueError(f"pet-manifest.json: invalid {field}")
    for field in ("motion_file", "icon_file"):
        value = manifest.get(field)
        if value and not asset_path(root, field, value).is_file():
            raise ValueError(f"pet-manifest.json: missing {field}: {value}")

    keys = asset_path(root, "keys_dir", manifest.get("keys_dir", "keys"))
    clips = check_keys(keys)
    source_walk = clips["walk"]
    notes = []
    check_gifs(root / "actions", clips, notes)
    if args.walk_frames is not None and not source_walk == clips["walk"] == args.walk_frames:
        raise ValueError(f"walk: expected {args.walk_frames}, found {source_walk} keys and {clips['walk']} playback frames")
    check_props(asset_path(root, "props_file", manifest.get("props_file", "props.png")))
    bowl = root / "water_bowl.png"
    if bowl.is_file():
        check_alpha(read_alpha(bowl), bowl.name)
    landmark_name = manifest.get("landmarks_file", "landmarks.json")
    if landmark_name:
        landmarks = asset_path(root, "landmarks_file", landmark_name)
        if landmarks.is_file() or "landmarks_file" in manifest:
            check_landmarks(landmarks, clips)
        else:
            notes.append("no landmarks.json, runtime uses its fallback")
    check_edge_sprites(keys, require_images=args.edge, require_blink=args.edge_blink)
    if manifest.get("office_file") is not None:
        office = asset_path(root, "office_file", manifest["office_file"], forbid_parent=True)
        check_office_manifest(office)
    for note in notes:
        print(f"Note: {note}")
    print(f"OK {manifest['id']}: {len(clips)} clips, {sum(clips.values())} frames, walk {clips['walk']} frames")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("pack", type=Path, nargs="?", help="petpack directory")
    parser.add_argument("--perch-dir", type=Path, help="check window-perch art and any window-climb art in one resolved keys directory")
    parser.add_argument("--edge", action="store_true", help="require left and bottom edge images in the pack")
    parser.add_argument("--edge-dir", type=Path, help="check standalone edge assets in the given keys directory")
    parser.add_argument("--edge-blink", action="store_true", help="require eye landmarks for both edge images")
    parser.add_argument("--walk-frames", type=int, help="check the approved walking frame count")
    parser.add_argument("--office-strip", type=Path, help="check a standalone eight-frame office bow strip")
    parser.add_argument("--office-nap-strip", type=Path, help="check a standalone 12-frame Jinbao-style nap strip")
    args = parser.parse_args()
    if not (args.pack or args.perch_dir or args.edge_dir or args.office_strip or args.office_nap_strip):
        parser.error("provide a petpack directory or an asset to check")
    if args.pack and args.edge_dir:
        parser.error("check pack edges or a standalone edge directory in each invocation")
    if not args.pack and (args.edge or args.walk_frames is not None):
        parser.error("--edge and --walk-frames require a petpack")
    if args.edge_blink and not (args.pack or args.edge_dir):
        parser.error("--edge-blink requires a petpack or --edge-dir")
    try:
        if args.pack:
            check_petpack(args)
        if args.perch_dir:
            check_perch_dir(args.perch_dir)
        if args.edge_dir:
            check_edge_sprites(args.edge_dir, require_images=True, require_blink=args.edge_blink)
        for path, frames in ((args.office_strip, BOW_FRAMES), (args.office_nap_strip, JINBAO_NAP_FRAMES)):
            if path:
                check_office_strip(path, frames)
                print(f"OK {path.name}: {frames} transparent {FRAME_SIZE}x{FRAME_SIZE} cells")
    except (OSError, ValueError) as error:
        print(f"Invalid petpack: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
