# Audion Skins

This directory contains reference skins for Audion. Audion supports both **modular folder skins** (`skin.ini`, `user.css`, `effect.js`) and portable **`.audionskin` v2 JSON** packages.

## Reference Skins
- `winamp-classic/` & `winamp-classic.audionskin` — Retro Hi-Fi deck with `skin.ini`, `user.css`, and an animated canvas spectrum analyzer (`effect.js`).
- `apple-music/` & `apple-music.audionskin` — Cupertino-inspired light/dark/OLED/Classical schemes with `skin.ini` and `user.css`.
- `braun-hifi/` & `braun-hifi.audionskin` — Tactile industrial Hi-Fi skin with a floating player deck, machined panels, calibrated faders, 4 light/dark schemes (`Light`, `Charcoal`, `Black`, `Olive`), and an accent-reactive acoustic matrix/reel overlay (`effect.js`).

## Installing Custom Skins
Place your skin folder or `.audionskin` file in Audion's skins directory:
- **Windows**: `%APPDATA%\audion\skins\`
- **macOS**: `~/Library/Application Support/audion/skins/`
- **Linux**: `~/.config/audion/skins/`

A folder skin overrides a standalone `.audionskin` file of the same name.

For the full `.audionskin` v2 schema, `skin.ini` keys, `--skin-*` CSS variables, and `effect.js` contract, see [`PLUGINS.md`](../PLUGINS.md#part-2-audion-skins).
