# Third-Party Notices & Attributions

**小兜 · Pawkit** is licensed under the [MIT License](LICENSE) (`Copyright (c) 2026 ToddHu621 and Pawkit Contributors`).

This application incorporates open-source software, fonts, and modified vendored crates listed below. All third-party components remain subject to their original licenses and copyright notices.

---

## 1. Open-Source Rust Crates

The full pinned dependency graph is recorded in `Cargo.lock`. Major direct and transitive dependencies include:

### MIT / Apache-2.0 Dual-Licensed Crates
- `eframe` (0.31.1), `egui` (0.31.1), `egui_extras` (0.31.1) — Emil Ernerfeldt (MIT OR Apache-2.0)
- `wgpu` (24.0.5), `glow` (0.16.0) — gfx-rs / glow contributors (MIT OR Apache-2.0)
- `windows` (0.58.0) — Microsoft Corporation (MIT OR Apache-2.0)
- `image` (0.25.10) — image-rs contributors (MIT OR Apache-2.0)
- `serde` (1.0.229), `serde_json` (1.0.154) — Erick Tryzelaar & David Tolnay (MIT OR Apache-2.0)
- `chrono` (0.4.45), `chrono-tz` (0.10.4) — chrono contributors (MIT OR Apache-2.0)
- `ureq` (2.12.1) — Martin Algesten & Jacob Hoffman-Andrews (MIT OR Apache-2.0)
- `imap` (2.4.1), `imap-proto` (0.10.2) — Matt McCoy, Jon Gjengset, Dirkjan Ochtman (MIT OR Apache-2.0)
- `memmap2` (0.9.12), `raw-window-handle` (0.6.2), `ttf-parser` (0.25.1), `roxmltree` (0.19.0) (MIT OR Apache-2.0)
- `rustls` (0.23.46) — rustls contributors (Apache-2.0 OR ISC OR MIT)

### Apache-2.0 / BSD / ISC Crates
- `ab_glyph` (0.2.32) — Alex Butler (Apache-2.0)
- `tiny-skia` (0.11.4) — Yevhenii Reizner (BSD-3-Clause)

### MPL-2.0 Crates (Source Availability Notice)
The following crates are licensed under the **Mozilla Public License 2.0 (MPL-2.0)**:
- `resvg` (0.37.0) — <https://github.com/linebender/resvg>
- `usvg` (0.37.0) — <https://github.com/linebender/resvg>
- `webpki-roots` (0.26.11 / 1.0.11) — <https://github.com/rustls/webpki-roots>

Pawkit uses these crates unmodified from crates.io. In accordance with MPL-2.0 §3.2, exact pinned source versions are identified in `Cargo.lock` and remain publicly available from crates.io and their upstream repositories.

---

## 2. Modified Vendored Crates (`third_party/`, Apache-2.0 §4(b) Notice)

Pawkit includes local patches under `third_party/` (wired via `[patch.crates-io]` in `Cargo.toml`) to upstream MIT/Apache-2.0 crates:

- **`third_party/eframe` (based on `eframe` 0.31.1, MIT OR Apache-2.0)**:
  - Modified by Pawkit Contributors to support independent root-viewport DPI scaling (`set_root_viewport_scale`, `scale_root_input`, `scale_root_output`) without scaling secondary settings viewports, plus Windows transparent layered stage compatibility adjustments.
- **`third_party/egui` (based on `egui` 0.31.1, MIT OR Apache-2.0)**:
  - Vendored and adjusted by Pawkit Contributors for Pawkit desktop UI rendering consistency.
- **`third_party/imap` (based on `imap` 2.4.1, MIT OR Apache-2.0)**:
  - Modified by Pawkit Contributors to track stream desynchronization (`desynced` flag on `Connection`) and return `Error::ConnectionLost` instead of panicking via `assert_eq!` when a tagged response mismatches after an interrupted read.
- **`third_party/imap-proto` (based on `imap-proto` 0.10.2, MIT OR Apache-2.0)** & **`third_party/ureq` (based on `ureq` 2.12.1, MIT OR Apache-2.0)**:
  - Vendored alongside the workspace for deterministic offline builds and transport compatibility.

---

## 3. Fonts Notice

### Native Windows System Fonts (Loaded Dynamically at Runtime)
Pawkit does **not** bundle any proprietary CJK font files. At runtime, it loads standard fonts already installed on the host Windows operating system (`%WINDIR%\Fonts`), including **Segoe UI**, **Microsoft YaHei UI** (fallback: **DengXian**), **Cascadia Mono / Consolas**, **Malgun Gothic**, and **Segoe UI Symbol**.

### `epaint_default_fonts` (0.31.1)
Bundled via `eframe` (`default_fonts` feature) as fallback glyphs/emoji:
- **Hack** — MIT License / Bitstream Vera License
- **NotoEmoji-Regular** & **emoji-icon-font** — SIL Open Font License 1.1 (`OFL-1.1`)
- **Ubuntu-Light** — Ubuntu Font Licence 1.0 (`Ubuntu-font-1.0`)

---

## 4. Third-Party Trademarks & Brand Icons Disclaimer

Product names, service names, and provider vector icons referenced or bundled for service identification — including but not limited to **WeChat / 微信**, **WeCom / 企业微信**, **QQ**, **Feishu / Lark / 飞书**, **DingTalk / 钉钉**, **OpenAI / Codex**, **Anthropic / Claude**, **DeepSeek**, **Zhipu GLM / Z.ai**, **MiniMax**, **Moonshot / Kimi**, **OpenRouter**, **Kiro**, **OpenCode**, **WorkBuddy**, **Cursor**, **Google / Gemini**, **Doubao / 豆包**, and **Microsoft Windows** — are trademarks or registered trademarks of their respective owners.

They are used solely for identification and interoperability, imply no endorsement or affiliation, and are **not** licensed under Pawkit's MIT License.
