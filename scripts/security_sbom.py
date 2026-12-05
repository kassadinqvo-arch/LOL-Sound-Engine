"""CycloneDX build dependency inventory derived from the locked Windows Cargo graph."""
import json
from pathlib import Path
from urllib.parse import quote
root = Path("security-evidence")
graph = json.loads((root / "cargo-metadata.json").read_text(encoding="utf-8-sig"))
packages = {p["id"]: p for p in graph["packages"]}
nodes = {n["id"]: n for n in graph["resolve"]["nodes"]}
main = graph["resolve"]["root"]
def component(pid):
    p = packages[pid]
    c = {"type": "application" if pid == main else "library", "bom-ref": pid,
         "name": p["name"], "version": p["version"]}
    if p.get("source", "") and p["source"].startswith("registry+"):
        c["purl"] = "pkg:cargo/" + quote(p["name"], safe="") + "@" + quote(p["version"], safe="")
    if p.get("license"):
        c["licenses"] = [{"expression": p["license"]}]
    return c
doc = {"bomFormat":"CycloneDX","specVersion":"1.5","version":1,
       "metadata":{"component":component(main)},
       "components":[component(k) for k in sorted(nodes) if k != main],
       "dependencies":[{"ref":k,"dependsOn":sorted(v["dependencies"])} for k,v in sorted(nodes.items())]}
(root/"sbom.cdx.json").write_text(json.dumps(doc,indent=2,ensure_ascii=False)+"\n",encoding="utf-8")
