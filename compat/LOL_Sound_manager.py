"""Thin optional launcher/API adapter for the Rust engine. Does not run a Python audio server."""
import json
import os
from pathlib import Path
import subprocess
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
import webbrowser

_lock = threading.RLock()
_proc = None
_owned = False
class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None

_http = urllib.request.build_opener(urllib.request.ProxyHandler({}), _NoRedirect())

def _parse_jsonc(raw):
    # Preserve strings (including escaped quotes, backslashes, URLs); remove only comments.
    out = []
    i = 0
    quoted = False
    while i < len(raw):
        ch = raw[i]
        if quoted:
            out.append(ch)
            i += 1
            if ch == "\\" and i < len(raw):
                out.append(raw[i])
                i += 1
            elif ch == '"':
                quoted = False
        elif ch == '"':
            quoted = True
            out.append(ch)
            i += 1
        elif raw.startswith("//", i):
            end = raw.find("\n", i + 2)
            out.append(" ")
            i = len(raw) if end < 0 else end
        elif raw.startswith("/*", i):
            end = raw.find("*/", i + 2)
            if end < 0:
                raise ValueError("unclosed JSONC comment")
            out.append(" ")
            i = end + 2
        else:
            out.append(ch)
            i += 1
    return json.loads("".join(out))

def _config():
    here = Path(__file__).resolve().parent
    legacy = here / "engine.local.json"
    shared = here.parent / "Settings.jsonc"
    if not shared.exists():
        shared = here / "Settings.jsonc"
    default = legacy if legacy.exists() else shared
    cfg = Path(os.environ.get("LOL_SOUND_ENGINE_CONFIG", str(default))).expanduser().resolve()
    data = _parse_jsonc(cfg.read_text(encoding="utf-8-sig"))
    exe = Path(data["paths"].get("engine_exe", "LOL_Sound_Engine.exe"))
    if not exe.is_absolute():
        exe = cfg.parent / exe
    port = int(data["server"]["port"])
    state = Path(data["paths"]["shuffle_state"])
    if not state.is_absolute():
        state = cfg.parent / state
    # Rust sibling_path appends the suffix to the full state filename.
    sidecar = Path(str(state) + ".port.json")
    try:
        if sidecar.exists():
            port = int(json.loads(sidecar.read_text(encoding="utf-8-sig")))
    except (OSError, ValueError, TypeError):
        pass
    if not 1024 <= port <= 65535 or port in (8787, 2999, int(data["server"].get("api_manager_port", 8790))):
        raise ValueError("loopback port reserved or invalid")
    return cfg, exe, "http://127.0.0.1:" + str(port)

def _request(method, path, payload=None, timeout=1.5):
    _, _, base = _config()
    data = None if payload is None else json.dumps(payload).encode("utf-8")
    request = urllib.request.Request(base + path, data=data, method=method,
        headers={"Content-Type": "application/json", "Origin": base})
    try:
        with _http.open(request, timeout=timeout) as response:
            return json.loads(response.read())
    except urllib.error.HTTPError as err:
        try:
            result = json.loads(err.read())
            if isinstance(result, dict):
                return result
        except Exception:
            pass
        return {"ok": False, "reason": "HTTP_ERROR", "status": err.code}

def _health():
    try:
        result = _request("GET", "/api/health", timeout=0.4)
        return result if result.get("ok") and result.get("engine") == "lol-sound-engine" else {}
    except Exception:
        return {}

def is_service_running():
    return bool(_health())

def start_service(open_browser=False):
    global _proc, _owned
    with _lock:
        try:
            cfg, exe, base = _config()
            if not is_service_running():
                _owned = False
                _proc = subprocess.Popen([str(exe), "--config", str(cfg)], cwd=str(cfg.parent),
                    creationflags=getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0) if os.name == "nt" else 0)
                deadline = time.monotonic() + 5
                while time.monotonic() < deadline:
                    health = _health()
                    if health:
                        _owned = _proc.poll() is None and health.get("pid") == _proc.pid
                        break
                    if _proc.poll() is not None:
                        return False
                    time.sleep(0.1)
                else:
                    if _proc.poll() is None:
                        _proc.terminate()
                    return False
            if open_browser:
                webbrowser.open(base)
            return True
        except (OSError, ValueError, KeyError):
            return False

def _call(method, path, data=None, timeout=1.5):
    if not start_service():
        return {"ok": False, "reason": "SERVICE_UNAVAILABLE"}
    try:
        return _request(method, path, data, timeout)
    except Exception as err:
        return {"ok": False, "reason": "REQUEST_FAILED", "message": str(err)}

def play_main_sound(name):
    return _call("POST", "/api/main-play", {"name": name})

def handoff_main_sound(name, cut_delay_ms=0, fade_ms=150, incoming_fade_ms=180, incoming_envelope=None,
                       method="emergency", reason="PREEMPTED_SAFE_HANDOFF"):
    return _call("POST", "/api/main-handoff", {"name": name, "cut_delay_ms": int(cut_delay_ms),
        "fade_ms": int(fade_ms), "incoming_fade_ms": int(incoming_fade_ms), "incoming_envelope": incoming_envelope,
        "method": method, "reason": reason})

def schedule_main_grace_release(playback_id, cut_delay_ms, fade_ms=120, method="level6_grace_safe_cut",
                                reason="LEVEL6_GRACE_SAFE_CUT", replaced_by=None, replacement_play_delay_ms=None):
    return _call("POST", "/api/main-schedule-release", {"playback_id": playback_id, "cut_delay_ms": int(cut_delay_ms),
        "fade_ms": int(fade_ms), "method": method, "reason": reason, "replaced_by": replaced_by,
        "replacement_play_delay_ms": replacement_play_delay_ms})

def stop_main_sound(reason="STOPPED", replaced_by=None, replacement_play_delay_ms=None):
    return _call("POST", "/api/main-stop", {"reason": reason, "replaced_by": replaced_by,
        "replacement_play_delay_ms": replacement_play_delay_ms})

def fade_stop_main_sound(duration_ms=300, reason="PREEMPTED", replaced_by=None, replacement_play_delay_ms=None):
    return _call("POST", "/api/main-fade-stop", {"duration_ms": int(duration_ms), "reason": reason,
        "replaced_by": replaced_by, "replacement_play_delay_ms": replacement_play_delay_ms})

def get_main_status():
    return _call("GET", "/api/main-status")

def get_lifecycle_events(after=0, wait_ms=0, epoch=None):
    wait_ms = max(0, min(30000, int(wait_ms or 0)))
    query = {"after": max(0, int(after or 0)), "wait_ms": wait_ms}
    if epoch:
        query["epoch"] = str(epoch)
    result = _call("GET", "/api/lifecycle-events?" + urllib.parse.urlencode(query), timeout=max(1.5, wait_ms / 1000 + 1))
    result.setdefault("events", [])
    return result

def play_exception_sound(name, context=None):
    return _call("POST", "/api/exception-play", {"name": name, "context": context})

def stop_exception_sound():
    return _call("POST", "/api/exception-stop", {})

def get_exception_status():
    return _call("GET", "/api/exception-status")

def stop_all_sounds():
    return _call("POST", "/api/stop-all", {})

def play_sound(name):
    return play_main_sound(name)

def stop_sound():
    return stop_main_sound()

def pause_sound():
    return _call("POST", "/api/pause", {})

def resume_sound():
    return _call("POST", "/api/resume", {})

def seek_sound(position_ms):
    return _call("POST", "/api/seek", {"position_ms": position_ms})

def set_volume(volume):
    return _call("POST", "/api/master-volume", {"volume": volume})

def set_sound_volume(name, volume):
    return _call("POST", "/api/sound-volume", {"name": name, "volume": volume})

def get_status():
    return get_main_status()

def shutdown_service():
    if not is_service_running():
        return {"ok": True, "already_stopped": True}
    try:
        return _request("POST", "/api/shutdown", {})
    except Exception as err:
        return {"ok": False, "reason": "REQUEST_FAILED", "message": str(err)}

def service_started_by_this_process():
    with _lock:
        return bool(_owned and _proc and _proc.poll() is None and _health().get("pid") == _proc.pid)

def shutdown_service_if_owned():
    global _owned, _proc
    with _lock:
        if not service_started_by_this_process():
            return {"ok": True, "skipped": True, "reason": "NOT_OWNED"}
        result = shutdown_service()
        if result.get("ok"):
            _owned = False
            _proc = None
        return result
