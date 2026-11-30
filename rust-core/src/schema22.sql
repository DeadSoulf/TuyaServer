CREATE TABLE IF NOT EXISTS devices (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, protocol TEXT NOT NULL,
            address TEXT, last_seen TEXT, version TEXT, local_key BLOB, category TEXT, product TEXT, dps TEXT, connection TEXT, checked_at TEXT, switches TEXT, mapping TEXT, model TEXT, cloud_synced TEXT);
CREATE TABLE IF NOT EXISTS admin (id INTEGER PRIMARY KEY CHECK(id=1), password TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS events (id INTEGER PRIMARY KEY, ts TEXT DEFAULT CURRENT_TIMESTAMP, message TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS zigbee_gateways(
            gateway_id TEXT PRIMARY KEY, checked_at TEXT, result TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS zigbee_nodes(
            gateway_id TEXT NOT NULL, cid TEXT NOT NULL, cloud_id TEXT, name TEXT, model TEXT,
            category TEXT, product TEXT, online INTEGER, seen_at TEXT, dps TEXT,
            read_at TEXT, read_result TEXT, PRIMARY KEY(gateway_id,cid));
CREATE TABLE IF NOT EXISTS device_links(
            cloud_id TEXT PRIMARY KEY, target_kind TEXT NOT NULL CHECK(target_kind IN ('local','zigbee','yandex')),
            target_id TEXT NOT NULL, gateway_id TEXT NOT NULL DEFAULT '', confirmed_at TEXT DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS yandex_visible(
            cloud_id TEXT PRIMARY KEY, selected_at TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP);
CREATE TABLE IF NOT EXISTS energy_samples(
            device_id TEXT NOT NULL, metric TEXT NOT NULL, ts INTEGER NOT NULL,
            value REAL NOT NULL, span_s INTEGER NOT NULL DEFAULT 0,
            PRIMARY KEY(device_id,metric,ts)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS energy_samples_time ON energy_samples(ts);
CREATE INDEX IF NOT EXISTS energy_samples_device_time ON energy_samples(device_id,ts);
CREATE TABLE IF NOT EXISTS climate_samples(
            source_id TEXT NOT NULL, metric TEXT NOT NULL, ts INTEGER NOT NULL,
            value REAL NOT NULL, PRIMARY KEY(source_id,metric,ts)) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS climate_samples_time ON climate_samples(ts);
CREATE TABLE IF NOT EXISTS energy_topology(
            id INTEGER PRIMARY KEY CHECK(id=1), root_id TEXT,
            parents TEXT NOT NULL, revision INTEGER NOT NULL, effective_from INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS outdoor_readings(
            id INTEGER PRIMARY KEY, ts INTEGER NOT NULL UNIQUE, kwh REAL NOT NULL CHECK(kwh>=0),
            root_id TEXT NOT NULL, note TEXT NOT NULL DEFAULT '', created_at INTEGER NOT NULL, phase_a REAL CHECK(phase_a>=0), phase_b REAL CHECK(phase_b>=0), phase_c REAL CHECK(phase_c>=0));
CREATE TABLE IF NOT EXISTS alert_rules(
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, kind TEXT NOT NULL,
            source TEXT NOT NULL, metric TEXT NOT NULL, op TEXT NOT NULL,
            threshold REAL, hold_seconds INTEGER NOT NULL, daily_time TEXT,
            enabled INTEGER NOT NULL, pending_at INTEGER, active INTEGER NOT NULL DEFAULT 0,
            last_day TEXT, state TEXT NOT NULL DEFAULT 'waiting', last_value REAL,
            evaluated_at INTEGER);
CREATE TABLE IF NOT EXISTS alert_events(
            id INTEGER PRIMARY KEY AUTOINCREMENT, rule_id INTEGER NOT NULL,
            ts INTEGER NOT NULL, kind TEXT NOT NULL, message TEXT NOT NULL,
            acknowledged INTEGER NOT NULL DEFAULT 0);
CREATE TABLE IF NOT EXISTS scenario_drafts(
            id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL,
            trigger_json TEXT NOT NULL, actions_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS scenario_tests(
            id INTEGER PRIMARY KEY AUTOINCREMENT, ts INTEGER NOT NULL,
            scenario_id INTEGER NOT NULL, name TEXT NOT NULL, result_json TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS device_labels(
            source TEXT PRIMARY KEY, alias TEXT NOT NULL DEFAULT '',
            location TEXT NOT NULL DEFAULT '') WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS zigbee_observations(
            id INTEGER PRIMARY KEY AUTOINCREMENT, gateway_id TEXT NOT NULL, cid TEXT NOT NULL,
            ts INTEGER NOT NULL, values_json TEXT NOT NULL, changes_json TEXT NOT NULL,
            kind TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS zigbee_observations_node ON zigbee_observations(gateway_id,cid,id);
CREATE TABLE IF NOT EXISTS device_order(
            id INTEGER PRIMARY KEY CHECK(id=1), keys_json TEXT NOT NULL,
            revision INTEGER NOT NULL);
CREATE TABLE IF NOT EXISTS card_preferences(
            source TEXT PRIMARY KEY, hidden_json TEXT, revision INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS device_favorites(source TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS users(username TEXT PRIMARY KEY, role TEXT NOT NULL CHECK(role IN ('admin','operator','viewer')), enabled INTEGER NOT NULL CHECK(enabled IN (0,1)), password TEXT NOT NULL, revision INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS user_favorites(username TEXT NOT NULL,source TEXT NOT NULL,PRIMARY KEY(username,source)) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS system_timezone(id INTEGER PRIMARY KEY CHECK(id=1), name TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS family_access(username TEXT NOT NULL,source TEXT NOT NULL,level TEXT NOT NULL CHECK(level IN ('view','control')),PRIMARY KEY(username,source)) WITHOUT ROWID;
INSERT INTO system_timezone VALUES(1,'UTC');
PRAGMA user_version=22;
