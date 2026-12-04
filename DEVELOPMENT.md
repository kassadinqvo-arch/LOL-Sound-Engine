# Development branch: first functional preview

**Not a production replacement.** Do not replace the existing Python sound manager or OBS source with this build.

The first increment implements an isolated BACKGROUND playback preview:
- JSON paths resolved relative to the configuration file or as absolute paths;
- read-only MusicVolume parser with explicit fraction/percent scale;
- 500 ms input polling for existing API Manager status and configuration; retain last valid volume on read errors;
- match/session identification, GameEnd and reconnect-pending handling;
- persistent Shuffle Bag with arbitrary legal MP3 filenames, safe nonrecursive catalog and HTTP Range delivery;
- single WebSocket playback client, snapshot/epoch/track identity, natural-end advancement;
- pure gain policy and unit tests for non-stacking 20% ducking, not yet connected to MAIN/EXCEPTION;
- Windows Actions test/build/artifact workflow.

The development preview intentionally uses port 18787 and refuses 8787. Copy config.example.json to a private .local.json file and set the paths; configure volume_scale to match the actual game.cfg. Run the executable with --config <private JSON path>. Only use a separate test OBS source; no production replacement is authorized by this preview. The API Manager must already be running. Browser playback must be validated in actual OBS.

Still pending: full legacy API and Python bridge; MAIN/EXCEPTION state machine and envelopes; handoff and retiring decks; lifecycle/play-events and ViMa parity; integrated ducking and gain ramps; actual GameStart event synchronization (preview uses valid session/clock); native config file notification; disconnect timeout policy; error recovery, secure host validation, logging; seven category configuration and reserved 12/22/32 event hooks; full control UI, first-run setup, performance/OBS tests. Current preview does not implement those items. Windows CI and actual runtime behavior must be verified before describing even the preview as compiled/working.

## 2026-12-04 follow-up
Windows preview CI succeeded at e1a782b (run 47159035734). This increment adds strict loopback Host validation to reduce DNS rebinding exposure, ignores non-text WebSocket control frames rather than disconnecting, rejects shuffle-state extension collisions, and adds catalog-change regression coverage. New CI and OBS validation pending. No new dependencies or private source files added. MAIN/EXCEPTION and legacy bridge remain pending.

## Playback recovery follow-up
CI run 47169339757 succeeded for 338d6a5. Preview now reports media failures with epoch and track identity, clears the failed selection and retries after five seconds instead of stalling indefinitely. Shuffle sidecars append suffixes to the full filename to avoid same-stem collisions; older .bak sidecars are not migrated. Added sidecar naming regression test. Browser recovery and Windows CI remain to be verified. No dependency changes. Legacy sources and MAIN/EXCEPTION integration remain outstanding.

## Category history increment
Verified CI 47170879123 passed tests, Windows release build and artifact upload. Runtime now persists category-keyed shuffle bags and migrates existing single-bag state to FullGame. Six additional categories have independent persisted history and regression coverage; only FullGame is selected by runtime, as thresholds are undefined. Category directory configuration and event switching are not implemented. No new dependencies. CI and OBS validation of this increment pending. Legacy API source remains unavailable.

## Category directory configuration
Verified CI 47191216744 for ef9bff1: tests, release build, packaging and artifact 15767013489 succeeded. Optional six category directories now deserialize and resolve relative to the config directory or preserve absolute paths; old configs remain accepted and empty paths are rejected. Regression tests cover resolution and backward compatibility. Only FullGame is active; no thresholds or category switching added. No dependency changes; full dependency audit and legacy compatibility remain outstanding. New CI pending.

## Player gain increment
Added Web Audio gain scheduling with native fallback, retained media on socket disconnect, and queued terminal events for reconnect. Preview only; browser regression tests and CI verification still pending.

## Browser regression gate
Added Chromium tests using generated PCM audio and the real preview HTML, covering native fallback, gain scheduling, reconnect continuity and stop. Windows CI runs these before packaging. The test fixture supplies the WebSocket protocol; Rust end-to-end integration and MP3/OBS verification remain pending. Browser dependency pinned to Playwright 1.56.1; full dependency audit pending. No private assets included.

## Real engine integration gate
Verified prior CI 47313255517 succeeded. Added Windows CI integration test launching the built Rust executable, local synthetic API Manager, generated MP3 files and real Chromium player. Checks HTTP Range, Host rejection, invalid/stale track IDs, MusicVolume read-only updates, API loss and reconnect retention, duplicate end events, shuffle advancement and GameEnd fade. No new package dependencies; requires ffmpeg on runner. New CI pending. Legacy MAIN/EXCEPTION sources and full dependency audit still outstanding.

## Basic event playback and central ducking preview
Located the December 3 legacy manager locally and verified MAIN exception override is 70% of original MAIN volume, not multiplied, with a two-second restore. New isolated preview event catalog (local event_root, event_sounds mapping) and same-origin control route actually play two independent MP3 decks. MAIN gain follows exception override and restoration; BACKGROUND uses current MusicVolume * 0.2 whenever either deck exists and restores after both end/stop. IDs reject stale terminal messages; assets are limited to canonical configured root. New Rust regression and real browser integration assertions included. Native per-event audio gain ramps for now. This is not the legacy API: timeline rules, retiring decks, safe handoff/cut, complete lifecycle, ViMa, legacy bridge, and full dependency scan remain pending. No original private files or paths copied. New CI pending.

## Retiring decks and late MAIN duck preview
Ported exact legacy late-duck sound keys, timings and targets (including KILL 45% and non-inheritance); actual media position reports drive timeline. Exception 70% overrides timeline without multiplication; delayed timeline starts after the full two-second restore. Explicit preview handoff accepts cut delay, fade duration and optional validated pre-voice gain envelope; old MAIN remains addressable as retiring until terminal/fade end, holding BACKGROUND ducking. Four-retiring-deck bound is a preview resource limit. Added deterministic Rust tests. Safe-cut profile selection, Level 6 grace scheduling, ViMa, full lifecycle and legacy API are not yet implemented. Retiring deadlines are server-clock based; exact browser timing and reconnect behavior still require validation. No dependencies or private paths added.

## P0 profile planner and compatibility preview
Added local optional handoff profile loader, exact/numbered fallback, clean/natural/safe-cut/emergency selection, Level 6 manual grace scheduler with early owner-ID-bound release and delayed final cross. Legacy-named preview HTTP play/stop/handoff/release/fade/status routes and bounded lifecycle long-poll (PLAYING from media position, FADING, terminal/interrupt) support initial ViMa integration. Existing production port still blocked. Missing command IDs, replacement/context metadata, exact fade/terminal acknowledgments, direct ViMa final-cross notification, pause/seek/volume routes and Python bridge still need work. No private profiles uploaded; configure local profile file. Tests added for profile selection; not compiled in this turn.

## Python bridge and ViMa cross notification
Added opt-in compatibility module in compat/LOL_Sound_manager.py; configure LOL_SOUND_ENGINE_CONFIG or colocated engine.local.json. Import performs no startup. Start only the Rust preview executable, check service identity and PID, ownership-aware shutdown, preserve public wrapper signatures, no legacy Python server. Added pause/resume/seek handling, graceful shutdown and command IDs, optional ViMa Final Cross POST (set server.vima_final_cross_port only against an authorized test ViMa). Bridge contract tests wired into CI and packaging. Master/per-sound volume setters still lack server endpoints; context/replacement/method metadata and all legacy status fields are not complete; do not replace production manager. Browser/CI verification pending. No new runtime dependencies or private files.

## Standalone architecture foundation: readable event catalog
New optional local events_file (JSONC) accepts line/block comments and seconds strings with millisecond precision; sample Events.example.jsonc includes Chinese documentation. Existing static event_sounds continues to work. Event definitions supply folder/files/mixed MP3 pools, root confinement, optional recursion, manual folder creation and play-time rescanning, and fixed/random/sequential/in-memory shuffle selection. Preview control page shows catalog and actual file counts and can create directories/rescan, with 650ms delayed fading help. Trigger/priority/cooldown/late-duck fields are validated/stored but standalone evaluation is NOT wired yet; latest Kill Sound migration pending. auto_scan is currently informational (scan on request); persistent per-event shuffle, last-known-good reload, graphical path editing and comment-preserving save, native EXE UI, WASAPI and source/output toggles remain to implement. Preview still uses old config JSON; no change to production port or private files. No new dependencies; CI tests added but not run in this turn.

## Comment-preserving event settings editor
Added a single serialized event document store with raw JSONC editor, validated atomic replacement, previous valid .bak backup, stale-edit detection and last-known-good in-memory fallback on malformed external edits. Startup falls back to valid backup if available. Web UI preserves comments exactly and reports validation errors; native EXE graphical controls still pending. External editors do not share our lock: optimistic comparison minimizes but cannot eliminate simultaneous filesystem edits. Save requires a readable current document. No new dependencies; tests added, not compiled here.

## Resource and mixer integration
JSONC late_duck now overrides the legacy hard-coded timeline for new event definitions, including explicit disable and zero-duration fade; delayed Level 6 handoff retains the selected rule. Per-event shuffle bags and sequential cursors persist to a separate sidecar under the existing shuffle-state location. Web catalog displays actual file names, channel, priority, volume and one-click correct-channel test playback. Prior CI 47369559513 passed Rust tests (18), release build and Chromium regression (2); failed at missing FFmpeg. Replaced runner dependency with pinned test-only lamejs 1.2.1 synthetic MP3 encoder; full end-to-end CI still pending. Official Live Client 2999 and external author API Manager 8790 (also upstream 2999) are intended alternative sources; no Python manager bundled, source switch and independent event evaluation not implemented yet. Resource UI editing beyond raw JSONC, native mixer output and full lifecycle validation remain pending.
