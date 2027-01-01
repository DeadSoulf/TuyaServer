#!/usr/bin/env python3
"""Edge observations do not become switchable without explicit native binding."""
from pathlib import Path
root=Path(__file__).resolve().parents[1]
src=(root/'src/org/tuyaserver/mobile/MainActivity.java').read_text()
device=src[src.index(' void renderDeviceList(){'):src.index(' void deviceArt(')]
assert 'r.optBoolean("route_approved")' in device and 'native_device_id' in device
assert 'if(approved&&nativeIds.contains("wifi:"+did))continue;' in device
assert 'edgeNative.contains(id)' in device and 'edgeSearchHints.getOrDefault(id,"")' in device
assert 'if(approved){' in device and 'addDevice(new JSONObject()' in device
assert 'if(g!=generation||!admin()||token==null||busy)return' in device
assert '/devices/switch' not in device and 'route_approved' in device
form=src[src.index(' void addDevice(JSONObject candidate)'):src.index(' void renderDeviceList()')]
assert 'candidate.optBoolean("edge_route")' in form and 'id.setEnabled(false);address.setEnabled(false)' in form
assert 'client.post("/devices/add",t,body)' in form
print('ANDROID EDGE BINDING PASS: exact authorized native identity, normal registration, deduplicated cards, no speculative control')
