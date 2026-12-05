"""Fail-closed preview packaging. No recursive copying or user data."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import stat
import zipfile

dist, release, evidence = Path("dist"), Path("release"), Path("security-evidence")
if dist.exists() or release.exists():
    raise SystemExit("Unexpected pre-existing distribution directory")
dist.mkdir()
release.mkdir()
files = {
    "LOL_Sound_Engine.exe": Path("target/x86_64-pc-windows-msvc/release/LOL_Sound_Engine.exe"),
    "web/Sound_Player.html": Path("web/Sound_Player.html"),
    "web/Sound_Manager.html": Path("web/Sound_Manager.html"),
    "compat/LOL_Sound_manager.py": Path("compat/LOL_Sound_manager.py"),
    **{n: Path(n) for n in ["config.example.json","Events.example.jsonc","Events.template.jsonc","Events.official.example.jsonc","README.md","DEVELOPMENT.md","SECURITY.md","Cargo.lock"]},
    "sbom.cdx.json": evidence/"sbom.cdx.json",
}
def digest(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f,"sha256").hexdigest()
for name, src in files.items():
    if not src.is_file() or src.is_symlink() or not stat.S_ISREG(src.stat().st_mode):
        raise SystemExit("Missing or nonregular input: " + str(src))
    dest = dist/name
    dest.parent.mkdir(parents=True,exist_ok=True)
    shutil.copyfile(src,dest)
if digest(files["LOL_Sound_Engine.exe"]) != digest(dist/"LOL_Sound_Engine.exe"):
    raise SystemExit("Executable copy mismatch")
manifest = {"commit":os.environ.get("GITHUB_SHA"),"run_id":os.environ.get("GITHUB_RUN_ID"),
            "files":{n:{"sha256":digest(dist/n),"size":(dist/n).stat().st_size} for n in sorted(files)}}
(dist/"BUILD-MANIFEST.json").write_text(json.dumps(manifest,indent=2)+"\n",encoding="utf-8")
expected = set(files)|{"BUILD-MANIFEST.json"}
actual = {p.relative_to(dist).as_posix() for p in dist.rglob("*") if p.is_file()}
if actual != expected:
    raise SystemExit("Unexpected distribution content")
zip_path = release/"LOL-Sound-Engine-Windows-x64-PREVIEW.zip"
with zipfile.ZipFile(zip_path,"x",compression=zipfile.ZIP_DEFLATED) as z:
    for n in sorted(expected):
        z.write(dist/n,n)
with zipfile.ZipFile(zip_path) as z:
    if set(z.namelist()) != expected or len(z.namelist())!=len(expected) or z.testzip():
        raise SystemExit("Archive allowlist or integrity check failed")
    for n in expected:
        if hashlib.sha256(z.read(n)).hexdigest()!=digest(dist/n):
            raise SystemExit("Archive member differs: "+n)
line = digest(zip_path)+"  "+zip_path.name+"\n"
(release/"SHA256SUMS.txt").write_text(line,encoding="ascii")
(evidence/"SHA256SUMS.txt").write_text(line,encoding="ascii")
shutil.copyfile(dist/"BUILD-MANIFEST.json",evidence/"BUILD-MANIFEST.json")
