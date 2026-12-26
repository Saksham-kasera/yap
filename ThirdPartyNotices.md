# Third-Party Notices

Yap incorporates or builds upon the following open-source projects, fonts, and optional models:

## Inspiration & Reference Logic

- **Notype** — Copyright (c) 2026 Nishant Tiwari & Copyright (c) 2026 Zach Latta  
  License: MIT — https://github.com/nishant-Tiwari24/notype  
  Behavior and pure logic concepts (pipeline coordination, prompt-injection guards, voice routing, and shortcut state machines) were ported cleanly to Rust for Windows. No Notype name, branding, or icon is reused.

## Bundled Local Fonts

- **EB Garamond** — SIL Open Font License 1.1 (OFL-1.1)
- **Inter** — SIL Open Font License 1.1 (OFL-1.1)
- **Bricolage Grotesque** (design reference / optional preview) — SIL Open Font License 1.1 (OFL-1.1)
- **Figtree** (design reference / optional preview) — SIL Open Font License 1.1 (OFL-1.1)

All UI fonts are bundled locally in `ui/dist/` with zero remote CDN requests.

## Core Rust & Desktop Dependencies

- **Tauri v2** (`tauri`, `wry`, `tao`) — MIT / Apache-2.0
- **Tokio** — MIT
- **reqwest** (`native-tls`) — MIT / Apache-2.0
- **rusqlite** — MIT
- **cpal** — Apache-2.0
- **rubato** — MIT
- **tiny-skia** — BSD-3-Clause
- **windows** (`windows-rs`) — MIT / Apache-2.0
- **zeroize** — Apache-2.0 / MIT
- **Svelte 5 / Tailwind CSS v4 / Vite** — MIT

## Optional Offline Speech Runtime & Models

- **sherpa-onnx** — Apache-2.0 (https://github.com/k2-fsa/sherpa-onnx)
- **ONNX Runtime** — MIT (https://github.com/microsoft/onnxruntime)
- **Whisper Tiny / Base / Small (`int8`)** — MIT (OpenAI)
- **Parakeet TDT 0.6B v3 (`int8`)** — CC-BY-4.0 (NVIDIA)
- **Nemotron 3.5 ASR Streaming (`int8`)** — OpenMDW-1.1 (NVIDIA)

Offline models are never committed to this repository and are downloaded only on explicit user action with SHA-256 verification.
