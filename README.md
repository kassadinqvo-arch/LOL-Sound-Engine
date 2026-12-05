# LOL Sound Engine 1.0 RC1

Windows x64 可攜式 Rust 音效引擎。這是正式版候選核心，不包含尚未提供的個人 Kill Sound 規則。正式驗收須確認 Windows、實際對局與規則相容性。

## 使用方式
1. 解壓縮完整程式包，執行 LOL_Sound_Engine.exe。
2. 音效資源：選擇音效總目錄，七種 BGM 可各自指定資料夾；選擇 game.cfg 以唯讀方式取得遊戲音樂音量。
3. 在 EXE 同一資料夾放入 Events.jsonc，或在音效資源匯入。新安裝建立空白事件表，不會播放範例事件；現有規則不會覆蓋。Events.example.jsonc 只是語法示例。
4. 事件來源：預設 Riot 2999；可選既有自訂 API Manager，後者須自行運行。
5. 音訊輸出：WASAPI、OBS 或雙輸出。預設 OBS 播放網址 http://127.0.0.1:18787/player（若啟用 OBS）；網頁管理 http://127.0.0.1:18787/。避免雙重收音。
6. 啟動引擎。規則檔可熱更新，無效編輯保留最近有效規則。匯入規則前停止引擎。
7. 更新 EXE 前完全退出；保留 Settings.jsonc、Events.jsonc、Data 及個人音效素材。不要同時啟用舊 Python 音效伺服器。

## 設定
- Events.jsonc：事件定義、觸發條件、優先級、時間、音量及素材。
- Settings.jsonc：路徑、API、輸出與 Port；介面保存保留未修改欄位與註解。
- Data：音量、交接、BGM、外觀、歷史及 engine.log。
- 個別事件支援相對路徑及明確指定的絕對 MP3／資料夾；相對路徑不得跳出音效總目錄，絕對資料夾須已存在。
- 12/22/32 分鐘戰況自動規則預設關閉，尚待使用者確認門檻。
- ViMa 將另行改版；保留生命週期 API，未宣稱舊版全面相容。
- 暫保留 18787，不變更舊版 8787。Python 相容層仍是選用，需確認實際呼叫契約。

## 驗證
CI 編譯、功能測試、封裝及掃描通過後產生 Windows ZIP。實機 Tray、影片編解碼、WASAPI 故障恢復、OBS 同步與完整 Kill Sound 對局規則仍須驗收。背景影片支援取決於 Windows 解碼器與硬體；沒有固定檔案大小或圖層數限制。

Independent community project, not affiliated with Riot Games or OBS Studio. Keep personal media and credentials local. See SECURITY.md.
