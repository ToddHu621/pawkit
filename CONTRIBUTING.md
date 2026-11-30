# Contributing to 小兜 · Pawkit

Thank you for your interest in contributing to **小兜 · Pawkit**!

## Prerequisites (Windows 10 / 11 x64)

1. **Rust Toolchain**: Rust `1.88.0+` (Edition 2021) with the `x86_64-pc-windows-msvc` target (`rustup target add x86_64-pc-windows-msvc`).
2. **Visual Studio Build Tools / Windows 10 or 11 SDK**:
   - MSVC C++ linker (`link.exe`).
   - Windows Resource Compiler (`rc.exe`), used by `apps/desktop/build.rs` to embed `app.rc` (`resources/pawkit.ico`, `pawkit.manifest`, and `VERSIONINFO`).
3. **NSIS 3.13** *(optional, for building `Pawkit-Setup-*.exe`)*: install locally or let `tooling/build/package.ps1` fetch and SHA-256-verify NSIS into `target/tools/`.

## Workspace Structure (14 Crates)

- `apps/desktop` (`pawkit`): Host desktop shell, Win32 transparent layered stage, tray, Paw Panel, Settings UI.
- `crates/pawkit-core`: Microkernel plugin SDK (`PawkitPlugin`, `PluginRegistry`, `WidgetTree`), shared pet types, atomic persistence, network proxy helpers.
- `crates/pawkit-pet`: Pure-Rust pet behavior state machine, keyframe/JB6 atlas loader, petting & touch deformation engine.
- `crates/pawkit-ext`: External JSON-IPC plugin runner & `.pawtheme.json` theme pack loader.
- `plugins/*` (10 crates): `ai-quota`, `ai-sessions`, `bluetooth`, `calendar`, `lyrics`, `mail-otp`, `messenger`, `safe-clipboard`, `stock-watch`, `weather`.

See [docs/plugin-architecture.md](docs/plugin-architecture.md) for plugin and theme authoring details.

## Building & Testing

Run the full workspace test suite before opening a pull request:

```powershell
cargo test --locked --workspace
```

Build the release binary:

```powershell
cargo build --locked --release --bin pawkit --target x86_64-pc-windows-msvc
```

Package a portable ZIP and Windows installer:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\tooling\build\package.ps1
```

## Versioning & Releases (SemVer 2.0)

Pawkit follows Semantic Versioning (`MAJOR.MINOR.PATCH`):
- **Patch (`0.1.1` → `0.1.2`)**: Bug fixes, UI polish, and incremental improvements.
- **Minor (`0.1.x` → `0.2.0`)**: Major feature additions or new built-in plugins.
- **Major (`1.0.0`)**: Stable milestone release.

All 14 workspace crates inherit `version.workspace = true` from the root `Cargo.toml`. Use the version-bump helper to keep `Cargo.toml`, `apps/desktop/app.rc`, `apps/desktop/pawkit.manifest`, `README.md`, and `Cargo.lock` in sync:

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File .\tooling\build\bump-version.ps1 patch   # or: minor / major / 0.1.2
```

## Code Quality & Pull Request Checklist

- **UTF-8 safety**: Never slice user-provided or localized strings by raw byte offsets without char-boundary checks (use `.chars()` or `.char_indices()`).
- **Zero path / PII leaks**: Do not hardcode machine-specific paths (`C:\Users\...`) in source code or scripts, and keep `env!("CARGO_MANIFEST_DIR")` asset fallbacks gated behind `#[cfg(any(debug_assertions, test))]`.
- **No secrets on disk**: Never store passwords, cookies, or API tokens in `settings.json`, cache files, or diagnostic logs; use Windows Credential Manager.
- **No blocking UI / Win32 hooks**: Keep tray `wndproc` and UI frames non-blocking; dispatch network or disk I/O to background threads/lanes.
- **Keep release resilience**: Keep `panic = "unwind"` in `[profile.release]` so worker panics cannot abort the desktop app, and avoid `.unwrap()` on fallible I/O or external data.
- **Tests**: Add unit or integration tests for every bug fix and new behavior, and confirm `cargo test --locked --workspace` passes cleanly.

## License

By contributing to Pawkit, you agree that your contributions will be licensed under the project's [MIT License](LICENSE).
