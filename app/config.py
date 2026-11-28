from pathlib import Path
import os

VERSION = "0.8.2.18"
ROOT = Path(__file__).resolve().parent.parent
DATA_DIR = Path(os.environ.get("TUYA_DATA_DIR", str(ROOT / "data")))
DB_PATH = DATA_DIR / "tuyaserver.sqlite3"
