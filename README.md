# LOL Sound Engine 1.0 RC1

Windows x64 可攜式 Rust 音效引擎。這是正式版候選核心，不包含尚未提供的個人 Kill Sound 規則。正式驗收須確認 Windows、實際對局與規則相容性。

## 使用方式
1. 解壓縮完整程式包，執行 LOL_Sound_Engine.exe。
2. 音效資源：選擇音效總目錄，七種 BGM 可各自指定資料夾；選擇 game.cfg 以唯讀方式取得遊戲音樂音量。
3. 選擇官方基礎範本，套用並建立 66 個音效分類（16 種原始事件）；將 MP3 放進對應資料夾即可。新安裝預設官方範本。進階使用者可匯入 Events.jsonc，原規則不覆蓋，兩個範本可獨立切換。
4. 事件來源：預設 Riot 2999；可選既有自訂 API Manager，後者須自行運行。
5. 音訊輸出：WASAPI、OBS 或雙輸出。預設 OBS 播放網址 http://127.0.0.1:18787/player（若啟用 OBS）；網頁管理 http://127.0.0.1:18787/。避免雙重收音。
6. 啟動引擎。規則檔可熱更新，無效編輯保留最近有效規則。匯入規則前停止引擎。
7. 更新 EXE 前完全退出；保留 Settings.jsonc、Events.jsonc、Events.official.jsonc、Data 及個人音效素材。不要同時啟用舊 Python 音效伺服器。

## 設定
- Events.official.jsonc：官方基礎規則；Events.jsonc：自訂規則。同一時間僅執行選定的一個檔案。兩者都支援相同 JSONC 語法。官方範本不依賴自訂 API Manager。未知 EventName 與欄位型態記錄在 Data/DiscoveredEvents.json，停止引擎後可從事件來源頁新增對應規則及資料夾。
- Settings.jsonc：路徑、API、輸出與 Port；介面保存保留未修改欄位與註解。
- Data：音量、交接、BGM、外觀、歷史及 engine.log。
- 個別事件支援相對路徑及明確指定的絕對 MP3／資料夾；相對路徑不得跳出音效總目錄，絕對資料夾須已存在。
- 12/22/32 分鐘戰況自動規則預設關閉，尚待使用者確認門檻。
- ViMa 將另行改版；保留生命週期 API，未宣稱舊版全面相容。
- 暫保留 18787，不變更舊版 8787。Python 相容層仍是選用，需確認實際呼叫契約。

## 驗證
CI 編譯、功能測試、封裝及掃描通過後產生 Windows ZIP。實機 Tray、影片編解碼、WASAPI 故障恢復、OBS 同步與完整 Kill Sound 對局規則仍須驗收。背景影片支援取決於 Windows 解碼器與硬體；沒有固定檔案大小或圖層數限制。

Independent community project, not affiliated with Riot Games or OBS Studio. Keep personal media and credentials local. See SECURITY.md.

## Single shared custom rule file
Stop the engine, choose the original JSONC in 音效資源 (or use the API Manager sibling button). The absolute path is saved in Settings.jsonc, no import copy. External rules are not bundled into local settings backups. Missing custom file fails rather than creating a replacement. `decisions` supports numeric readiness/conditions and a one-time snapshot after `at` (seconds); raw-data derived metrics are calculated from allgamedata for both input adapters. A resolved decision emits `Decision` with `decision.id`, `decision.result` and `decision.conditions`; it only plays when an `events` rule matches it. Existing official profiles are unaffected. Full private event migration is still pending.

Custom rule path: `Settings.jsonc` → `paths.events_file` is the active file path, absolute or relative to Settings.jsonc. `launcher.custom_rules_path` remembers the custom location while the official profile is selected. Explicit custom mode never generates a replacement when the selected file is missing. Both native rule selection pages save the path without copying any data. Restart the worker to switch profiles.

V3 migration definition inspection: native launcher recognizes the V3 document, resolves references, lists configured or regex-matched assets, and shows fractional levels. Native 音效控制 has expandable MAIN/EXCEPTION → event → pool rows. This is inspection only: V3 automatic playback is explicitly rejected until action/state execution is implemented; do not remove the legacy player. Basic runnable catalogs now accept finite fractional priorities in the range 1–7. Private rules are not included in the repository.

The V3 numeric/boolean expression evaluator now supports refs, vars, literal values, three-valued logic, arithmetic, membership, regex and collection access. It is used for preview priority resolution and unit tests, not yet a replacement for stateful dispatch. Store rejects V3 live startup even if a legacy .bak exists; replacing a running catalog with V3 blocks further automatic admissions until a valid runnable catalog is restored.

V3 音效資源: each pool can select a dedicated MP3 folder or restore its original assets. The editor writes only `audio_pools.<pool>.folder_override` to the selected original JSONC, preserves comments and creates `.assets.bak`. The override scans every immediate MP3 (case insensitive extension); existing keys are retained by filename where possible, new names have no inferred handoff profile. This does not yet activate V3 automatic playback or alter legacy Python readers.

Native sound control now separates category cards from path assignment. Expand a category to see direct per-file gain sliders and independent local MP3 preview (Windows default output, no game event or OBS control). Per-file gain persists in the existing volumes sidecar; running basic catalogs use the existing volume API. V3 resource rows set per-pool folder_override in the original JSONC. V3 stateful dispatch remains unavailable; no MAIN/Handoff test is claimed by independent preview.

Staging transport/UI work: explicit per-channel pause/resume/jump/seek/stop, shared background position/seek and duration state, visible slider tracks, and device-selected local preview. Native audio accepts already validated mixer files outside event root; stream switch tries replacement before dropping the current output. These changes are uncompiled; endpoint identity, full V3 automatic rules and device switching verification remain open.

Uncompiled staging: explicit V3 manual-mode startup (no game-input polling, no automatic trigger or decision projection), file-based manual catalog and fixed native three-channel footer. Original V3 JSONC is not converted or overwritten. Manual mode cannot replace Kill Sound, and formal MAIN/handoff arbitration remains disabled. Native and web transport use the same API; actual synchronized playback and Windows device behavior require validation.

Uncompiled independent audition: OBS Player and Windows preview each have a separate preview item and endpoint, with no admission to the formal mixer. OBS requires the connected browser player; Windows preview uses configured device and does not require enabling formal Windows output. Offline Windows preview stays available in the launcher. Actual end-to-end playback has not been tested.

Uncompiled web parity: seven primary navigation pages, same grouped file rows, per-file OBS/Windows audition and shared fixed mixer. Native folder picker requests are served by the local engine and write the selected original rule document. Existing advanced editors remain available under advanced/resource sections. No Windows build or end-to-end verification has been run.
