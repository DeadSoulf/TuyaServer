"""Import a TinyTuya devices.json file locally without passing keys over HTTP."""
import json, sys
from pathlib import Path
from . import db, registry
if __name__=="__main__":
    if len(sys.argv)!=2: raise SystemExit("Usage: python -m app.import_cli /path/to/devices.json")
    p=Path(sys.argv[1])
    if p.stat().st_size>2_000_000: raise SystemExit("File too large")
    items=json.loads(p.read_text())
    if not isinstance(items,list) or len(items)>1000: raise SystemExit("Expected list of up to 1000 devices")
    db.initialize()
    print(registry.import_keys(items))
