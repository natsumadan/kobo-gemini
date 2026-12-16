# Kobo Gemini (Kobo Elipsa 2E)

A standalone, pure-Rust E-Ink Gemini chatbot built for the **Kobo Elipsa 2E** (`armv7` / MediaTek `hwtcon` framebuffer).

## Features
- **Native E-Ink UI**: Direct `/dev/fb0` grayscale rendering (`1404×1872`) with MediaTek `hwtcon` partial (`DU`) & quality (`GC16`) waveform refreshes.
- **Built-in Touch Keyboard**: Large E-Ink-friendly QWERTY + symbol/number keyboard, plus vertical swipe & button scrolling.
- **Static ARMv7 musl binary**: Zero runtime library dependencies on Kobo (`rustls` + embedded `DejaVuSans` fonts).
- **Desktop Simulator & CLI**: Test the rendered E-Ink UI (`--sim`) or chat from your terminal (`--cli`) on Linux.

## Building

### 1. Host tests & desktop preview
```bash
cargo test
cargo run -- --sim preview.pgm
```

### 2. Cross-compile for Kobo Elipsa 2E
```bash
cargo build --release --target armv7-unknown-linux-musleabihf
```
The static binary will be at:
`target/armv7-unknown-linux-musleabihf/release/kobo-gemini`

## Installing on Kobo Elipsa 2E
1. Ensure [NickelMenu](https://pgaskin.net/NickelMenu/) is installed on your Kobo.
2. Connect your Kobo via USB and create `.adds/kobo-gemini/` on the Kobo onboard storage.
3. Copy `target/armv7-unknown-linux-musleabihf/release/kobo-gemini` and `deploy/kobo-gemini.sh` into `.adds/kobo-gemini/`.
4. Copy `config.example.json` to `.adds/kobo-gemini/config.json` and paste your Gemini API key.
5. Copy `deploy/nm_kobo_gemini` into `.adds/nm/kobo_gemini`.
6. Safely eject your Kobo, connect to Wi-Fi, and tap **Gemini Chat** in the main NickelMenu!
# kobo-gemini
<img width="1404" height="1872" alt="screen_001" src="https://github.com/user-attachments/assets/00b6d5a4-24ca-455f-a1db-afe04253eb2d" />
