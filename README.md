# LOL Sound Engine

**A local, event-driven audio automation engine for League of Legends streamers using OBS Studio.**

> Development status: **Planning / pre-alpha.** This repository describes the intended Rust implementation. The new engine, compatibility layer, and Windows builds have not yet been released or validated.

## 專案用途 | Purpose

LOL Sound Engine 是為英雄聯盟實況設計的本機音效自動化系統。透過 Live Client Data API 提供的遊戲事件，自動管理事件音效、人物語音及整局背景音樂，並透過 OBS Browser Source 輸出，讓實況主可以使用 OBS 原有的混音、監聽及直播音軌功能。

The project aims to replace the legacy Python sound-service backend with a lightweight Rust service while preserving existing playback behavior, browser-based controls, and OBS integration. No separate desktop browser, virtual audio cable, or application-audio capture source is intended to be required during normal playback.

## Planned features | 功能規劃

| Channel | Purpose | Volume policy |
| --- | --- | --- |
| MAIN | Priority-based game-event sounds; Owner/Retiring decks support safe handoff | Existing master and per-sound settings |
| EXCEPTION | Special voice and sound effects (A–E) | Existing settings and MAIN arbitration rules |
| BACKGROUND | Randomized in-game MP3 soundtrack | Read-only `MusicVolume` from the local LoL `game.cfg` |

- Preserve existing MAIN priority, safe-zone envelopes, safe cuts, handoffs, Level 6 final cross, timeline ducking and EXCEPTION behavior; verify compatibility against the legacy implementation.
- Use persistent WebSocket connections for playback commands and state updates, while retaining compatible HTTP APIs and HTTP audio delivery.
- Maintain playback IDs, acknowledgements, lifecycle events, reconnection and duplicate-command protection for visual synchronization and reliable playback.
- Keep BACKGROUND independent of the existing MAIN/EXCEPTION master volume. When MAIN (including a retiring deck) or EXCEPTION is playing, BACKGROUND retains 20% of its current base gain. Concurrent effects do not multiply the reduction. For example, 75% becomes 15%; recovery follows the latest MusicVolume after all event audio ends.
- Start and fade in BGM on GameStart; fade out and stop on GameEnd. Distinguish temporary API disconnects from actual match completion.
- Support randomized continuous playback from the default soundtrack directory. Reserve six situation-dependent BGM categories for 12, 22 and 32 minutes; their decision rules are not yet specified and will remain disabled initially.
- Provide browser-based controls, configurable absolute/relative paths, and portable Windows deployment without additional taskbar or system-tray icons.

## Architecture | 系統架構

```mermaid
flowchart TD
    Riot[League of Legends Live Client Data API] --> API[Existing local API Manager]
    API --> Kill[Existing game-event rules]
    API --> Engine[Rust Sound Engine]
    Watcher[Existing launcher / OBS Watcher] --> Bridge[LOL_Sound_manager.py]
    Kill --> Bridge
    Bridge -->|Start / stop and compatible HTTP calls| Engine
    Config[Local JSON configuration] --> Bridge
    Config --> Engine
    CFG[game.cfg: read-only MusicVolume] --> Engine
    Assets[Local audio assets] --> Engine
    Engine <-->|WebSocket commands and state| Player[Sound_Player.html]
    Engine -->|HTTP audio files| Player
    Control[Sound_Manager.html] <-->|HTTP / WebSocket| Engine
    Engine -->|Compatible lifecycle API| Visual[Optional external visual manager]
    Player --> OBS[OBS Browser Source / Audio Mixer]
    OBS --> Monitor[Audio monitoring]
    OBS --> Stream[Stream / recording]
```

The planned Python bridge only locates the local JSON configuration, launches or stops the Rust executable, and forwards legacy function calls. Rust owns backend state, scheduling, configuration, asset delivery and volume arbitration. HTML/JavaScript in the OBS Browser Source remains responsible for actual playback and gain-envelope execution. No second Python sound server should run alongside the Rust service.

## BGM categories | 背景音樂分類

| Match time | Category | Initial status |
| --- | --- | --- |
| GameStart | Default / 整局 | Planned initial mode |
| 12:00 | Early advantage / 前期順風 | Reserved |
| 12:00 | Early disadvantage / 前期逆風 | Reserved |
| 22:00 | Mid advantage / 中期順風 | Reserved |
| 22:00 | Mid disadvantage / 中期逆風 | Reserved |
| 32:00 | Late advantage / 後期順風 | Reserved |
| 32:00 | Late disadvantage / 後期逆風 | Reserved |
| GameEnd | Fade out and stop | Planned |

Initial playback uses only the default category for the entire match. No advantage/disadvantage thresholds are implemented or implied by this table.

## Configuration and OBS | 設定與 OBS

The intended deployment will read a local JSON file, supporting Windows absolute paths and paths relative to the JSON file. Users will be able to choose the executable, both HTML files, audio directories, game.cfg, settings and logs independently. Local paths and audio assets are not part of the public repository.

The compatibility target is a local HTTP server at `127.0.0.1:8787`, with the control page at `/` and the OBS Browser Source at `/player`. These are planned interfaces, not a working installation guide yet.

The engine will only read the game's MusicVolume; it must not write to game.cfg or modify the game process. MusicVolume changes can only be observed after the game saves them to disk.

## Development roadmap | 開發計畫

- [ ] Rust backend and legacy Python bridge
- [ ] HTTP API compatibility and WebSocket protocol
- [ ] MAIN / EXCEPTION behavior parity and lifecycle regression tests
- [ ] BACKGROUND playback, read-only configuration monitoring and volume arbitration
- [ ] Configurable local paths and sanitized example settings
- [ ] OBS browser playback and reconnection validation
- [ ] Windows x64 GitHub Actions build and portable ZIP distribution
- [ ] Performance measurement and playback reliability tests
- [ ] Situation-based BGM rules (12 / 22 / 32 minutes, pending specification)

## Privacy and safety | 隱私與安全

- The planned service binds to loopback by default and uses local game data and user-provided audio assets.
- Do not commit personal configuration, absolute local paths, OBS credentials, logs, playback history or copyrighted music assets.
- No game memory modification or game input automation is intended.
- This is an independent community project, not affiliated with or endorsed by Riot Games or OBS Studio. League of Legends and related marks belong to their respective owners.
- Users are responsible for obtaining appropriate rights to the music and sound effects they use in their streams.

## License

A source-code license has not yet been selected. Public visibility alone does not grant a license to reuse or redistribute the source code.
