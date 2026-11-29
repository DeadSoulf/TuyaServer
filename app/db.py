import sqlite3
from contextlib import contextmanager
from .config import DATA_DIR, DB_PATH

@contextmanager
def connect():
    db = sqlite3.connect(DB_PATH, timeout=10)
    db.row_factory = sqlite3.Row
    try:
        with db:
            yield db
    finally:
        db.close()

def initialize():
    DATA_DIR.mkdir(mode=0o700, parents=True, exist_ok=True)
    with connect() as db:
        db.execute("PRAGMA journal_mode=WAL")
        db.execute("""CREATE TABLE IF NOT EXISTS devices (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, protocol TEXT NOT NULL,
            address TEXT, last_seen TEXT)""")
        cols = {r[1] for r in db.execute("PRAGMA table_info(devices)")}
        for name, kind in [("version", "TEXT"), ("local_key", "BLOB"), ("category", "TEXT"), ("product", "TEXT"), ("dps", "TEXT"), ("connection", "TEXT"), ("checked_at", "TEXT"), ("switches", "TEXT"), ("mapping", "TEXT"), ("model", "TEXT"), ("cloud_synced", "TEXT")]:
            if name not in cols:
                db.execute(f"ALTER TABLE devices ADD COLUMN {name} {kind}")
        db.execute("CREATE TABLE IF NOT EXISTS admin (id INTEGER PRIMARY KEY CHECK(id=1), password TEXT NOT NULL)")
        db.execute("CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY, ts TEXT DEFAULT CURRENT_TIMESTAMP, message TEXT NOT NULL)")
        db.execute("""CREATE TABLE IF NOT EXISTS zigbee_gateways(
            gateway_id TEXT PRIMARY KEY, checked_at TEXT, result TEXT NOT NULL)""")
        db.execute("""CREATE TABLE IF NOT EXISTS zigbee_nodes(
            gateway_id TEXT NOT NULL, cid TEXT NOT NULL, cloud_id TEXT, name TEXT, model TEXT,
            category TEXT, product TEXT, online INTEGER, seen_at TEXT, dps TEXT,
            read_at TEXT, read_result TEXT, PRIMARY KEY(gateway_id,cid))""")
        db.execute("""CREATE TABLE IF NOT EXISTS device_links(
            cloud_id TEXT PRIMARY KEY, target_kind TEXT NOT NULL CHECK(target_kind IN ('local','zigbee','yandex')),
            target_id TEXT NOT NULL, gateway_id TEXT NOT NULL DEFAULT '', confirmed_at TEXT DEFAULT CURRENT_TIMESTAMP)""")
        db.execute("""CREATE TABLE IF NOT EXISTS yandex_visible(
            cloud_id TEXT PRIMARY KEY, selected_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP)""")
        db.execute("""CREATE TABLE IF NOT EXISTS energy_samples(
            device_id TEXT NOT NULL, metric TEXT NOT NULL, ts INTEGER NOT NULL,
            value REAL NOT NULL, span_s INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(device_id,metric,ts)) WITHOUT ROWID""")
        db.execute("CREATE INDEX IF NOT EXISTS energy_samples_time ON energy_samples(ts)")
        db.execute("CREATE INDEX IF NOT EXISTS energy_samples_device_time ON energy_samples(device_id,ts)")
        db.execute("""CREATE TABLE IF NOT EXISTS climate_samples(
            source_id TEXT NOT NULL, metric TEXT NOT NULL, ts INTEGER NOT NULL,
            value REAL NOT NULL, PRIMARY KEY(source_id,metric,ts)) WITHOUT ROWID""")
        db.execute("CREATE INDEX IF NOT EXISTS climate_samples_time ON climate_samples(ts)")
        db.execute("""CREATE TABLE IF NOT EXISTS energy_topology(
            id INTEGER PRIMARY KEY CHECK(id=1), root_id TEXT,
            parents TEXT NOT NULL, revision INTEGER NOT NULL, effective_from INTEGER NOT NULL)""")
        db.execute("""CREATE TABLE IF NOT EXISTS outdoor_readings(
            id INTEGER PRIMARY KEY, ts INTEGER NOT NULL UNIQUE, kwh REAL NOT NULL CHECK(kwh>=0),
            root_id TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL)""")
        columns={r[1] for r in db.execute("PRAGMA table_info(outdoor_readings)")}
        for phase in ("phase_a","phase_b","phase_c"):
            if phase not in columns:db.execute("ALTER TABLE outdoor_readings ADD COLUMN "+phase+" REAL CHECK("+phase+">=0)")
        db.execute("""CREATE TABLE IF NOT EXISTS alert_rules(
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, kind TEXT NOT NULL,
            source TEXT NOT NULL, metric TEXT NOT NULL, op TEXT NOT NULL,
            threshold REAL, hold_seconds INTEGER NOT NULL, daily_time TEXT,
            enabled INTEGER NOT NULL, pending_at INTEGER, active INTEGER NOT NULL DEFAULT 0,
            last_day TEXT, state TEXT NOT NULL DEFAULT 'waiting', last_value REAL,
            evaluated_at INTEGER)""")
        db.execute("""CREATE TABLE IF NOT EXISTS alert_events(
            id INTEGER PRIMARY KEY AUTOINCREMENT, rule_id INTEGER NOT NULL,
            ts INTEGER NOT NULL, kind TEXT NOT NULL, message TEXT NOT NULL,
            acknowledged INTEGER NOT NULL DEFAULT 0)""")
        db.execute("""CREATE TABLE IF NOT EXISTS scenario_drafts(
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
            trigger_json TEXT NOT NULL, actions_json TEXT NOT NULL)""")
        db.execute("""CREATE TABLE IF NOT EXISTS scenario_tests(
            id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL,
            scenario_id INTEGER NOT NULL, name TEXT NOT NULL, result_json TEXT NOT NULL)""")
        db.execute("""CREATE TABLE IF NOT EXISTS device_labels(
            source TEXT PRIMARY KEY, alias TEXT NOT NULL DEFAULT '',
            location TEXT NOT NULL DEFAULT '') WITHOUT ROWID""")
        db.execute("""CREATE TABLE IF NOT EXISTS zigbee_observations(
            id INTEGER PRIMARY KEY AUTOINCREMENT, gateway_id TEXT NOT NULL, cid TEXT NOT NULL,
            ts INTEGER NOT NULL, values_json TEXT NOT NULL, changes_json TEXT NOT NULL,
            kind TEXT NOT NULL)""")
        db.execute("CREATE INDEX IF NOT EXISTS zigbee_observations_node ON zigbee_observations(gateway_id,cid,id)")
        db.execute("""CREATE TABLE IF NOT EXISTS device_order(
            id INTEGER PRIMARY KEY CHECK(id=1), keys_json TEXT NOT NULL,
            revision INTEGER NOT NULL)""")
        db.execute("""CREATE TABLE IF NOT EXISTS card_preferences(
            source TEXT PRIMARY KEY, hidden_json TEXT, revision INTEGER NOT NULL) WITHOUT ROWID""")
        db.execute("CREATE TABLE IF NOT EXISTS device_favorites(source TEXT PRIMARY KEY) WITHOUT ROWID")
        db.execute("""CREATE TABLE IF NOT EXISTS users(username TEXT PRIMARY KEY, role TEXT NOT NULL CHECK(role IN ('admin','operator','viewer')), enabled INTEGER NOT NULL CHECK(enabled IN (0,1)), password TEXT NOT NULL, revision INTEGER NOT NULL) WITHOUT ROWID""")
        db.execute("CREATE TABLE IF NOT EXISTS user_favorites(username TEXT NOT NULL,source TEXT NOT NULL,PRIMARY KEY(username,source)) WITHOUT ROWID")
        previous_version=db.execute("PRAGMA user_version").fetchone()[0]
        db.execute("CREATE TABLE IF NOT EXISTS system_timezone(id INTEGER PRIMARY KEY CHECK(id=1), name TEXT NOT NULL)")
        if 0<previous_version<=20:
            # Preserve the previous calendar semantics during upgrades.
            db.execute("INSERT OR IGNORE INTO system_timezone VALUES(1,?)",("Europe/Kyiv",))
        db.execute("""CREATE TABLE IF NOT EXISTS family_access(username TEXT NOT NULL,source TEXT NOT NULL,level TEXT NOT NULL CHECK(level IN ('view','control')),PRIMARY KEY(username,source)) WITHOUT ROWID""")
        db.execute("PRAGMA user_version=22")

def event(message):
    with connect() as db:
        db.execute("INSERT INTO events(message) VALUES (?)", (message,))
        db.execute("DELETE FROM events WHERE id < (SELECT max(id)-1000 FROM events)")
