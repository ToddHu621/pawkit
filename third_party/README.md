# Third-Party Patched Crates

This directory holds minimal local patches applied via `[patch.crates-io]` in the workspace root `Cargo.toml`.

| Crate | Upstream Version | Reason for Local Patch | Removal / Upstream Condition |
| :--- | :--- | :--- | :--- |
| `eframe` | `0.31.1` | Windows transparent layered stage window, Win11 backdrop/composition and IME lifecycle refinements | Remove once upstream `eframe` supports Pawkit's transparent DirectComposition + Win32 stage hook requirements |
| `egui` | `0.31.1` | Paired with patched `eframe` `0.31.1` (IME & viewport focus/hover adjustments) | Remove alongside `eframe` upgrade |
| `imap` | `2.4.1` | Compatibility with `mail-otp` proxy/TLS and non-blocking timeout behavior | Replace with `imap` 3.x once stable & audited |
| `imap-proto` | `0.10.2` | Paired with `imap 2.4.1`; local semicolon-free `alt!`/`do_parse!` overrides in `src/macros.rs` eliminate 196 Rust future-incompatibility warnings (`#79813`) | Replace when upgrading `imap` to a `nom 7+` `imap-proto` release |
| `ureq` | `2.12.1` | Local HTTP/TLS/proxy adjustments for Windows system proxy fallback | Evaluate upstream `ureq 3.x` when migrating HTTP stack |

## Maintenance Rules
- Keep patches strictly minimal and documented in this file.
- Every patch must compile cleanly with zero future-incompatibility warnings on the workspace MSRV (`1.88.0`).
- Re-evaluate upstream security advisories before each release.
