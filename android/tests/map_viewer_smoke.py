"""Source-level regression: Android must not edit the server's floor plan."""
from pathlib import Path
import re
root = Path(__file__).resolve().parents[1]
src = root / "src/org/tuyaserver/mobile"
main = (src / "MainActivity.java").read_text(encoding="utf-8")
canvas = (src / "MapCanvas.java").read_text(encoding="utf-8")
editors = (src / "MobileEditors.java").read_text(encoding="utf-8")
all_java = "\n".join(p.read_text(encoding="utf-8") for p in src.rglob("*.java"))
assert "MAP_EDIT" not in all_java
assert "/site-plans/save" not in all_java and "/site-plans/remove" not in all_java
assert "graphicPlan(" not in all_java and "mapObject(" not in all_java
assert "tab=admin()?MAP:HOME;" in main
assert 'a.get("/site-plans/"+id,t)' in main
assert 'optional(a,t,"/site-plans",err)' in main
assert "int[] sections={0,1,5,2,4};" in main
assert "item.setOnClickListener(v->selectPage(primaryPage(section)));" in main
assert "showMenu" not in main and "showSection" not in main
assert "additionalSections()" in main
assert "mapView.updateDevices(mapSources())" in main
assert "view.fit()" in main and "showDevice(d)" in main
assert "cameraFrame(source.substring(7))" in main
assert "ScaleGestureDetector" in canvas and "ox+=x-lastX" in canvas
assert not re.search(r"\.put\s*\(|\.remove\s*\(", canvas.replace("artwork.put(", ""))
assert "TileTemperature" in canvas
print("ANDROID MAP VIEWER PASS: no editing paths, direct navigation, plan and live sensor viewer preserved")
