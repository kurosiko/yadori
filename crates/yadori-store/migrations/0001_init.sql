CREATE TABLE plugins (
  id TEXT PRIMARY KEY,
  version TEXT NOT NULL,
  name TEXT NOT NULL,
  publisher_key TEXT NOT NULL,
  wasm_sha256 TEXT NOT NULL,
  manifest_json TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0,
  installed_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);

CREATE TABLE plugin_permissions (
  plugin_id TEXT NOT NULL,
  capability TEXT NOT NULL,
  granted INTEGER NOT NULL,
  PRIMARY KEY (plugin_id, capability)
);

CREATE TABLE profiles (
  id TEXT PRIMARY KEY,
  slug TEXT UNIQUE NOT NULL,
  name TEXT NOT NULL
);

CREATE TABLE profile_plugins (
  profile_id TEXT NOT NULL,
  plugin_id TEXT NOT NULL,
  PRIMARY KEY (profile_id, plugin_id)
);

CREATE TABLE tool_policies (
  scope TEXT NOT NULL,
  plugin_id TEXT NOT NULL,
  tool TEXT NOT NULL,
  policy TEXT NOT NULL,
  until_ts INTEGER,
  PRIMARY KEY (scope, plugin_id, tool)
);

CREATE TABLE grants (
  id TEXT PRIMARY KEY,
  client_id TEXT NOT NULL,
  client_name TEXT,
  profile_id TEXT NOT NULL,
  scopes TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL,
  revoked_at INTEGER
);

CREATE TABLE audit_log (
  id INTEGER PRIMARY KEY,
  ts INTEGER NOT NULL,
  request_id TEXT NOT NULL,
  client_id TEXT,
  profile_id TEXT,
  plugin_id TEXT,
  tool TEXT,
  decision TEXT NOT NULL,
  reason TEXT,
  duration_ms INTEGER,
  status TEXT,
  args_preview TEXT,
  output_bytes INTEGER,
  egress_json TEXT
);

CREATE INDEX audit_ts ON audit_log(ts);

CREATE TABLE kv (
  plugin_id TEXT NOT NULL,
  key TEXT NOT NULL,
  value BLOB NOT NULL,
  PRIMARY KEY (plugin_id, key)
);

CREATE TABLE secrets (
  plugin_id TEXT NOT NULL,
  key TEXT NOT NULL,
  sealed BLOB NOT NULL,
  PRIMARY KEY (plugin_id, key)
);

CREATE TABLE plugin_config (
  plugin_id TEXT PRIMARY KEY,
  config_json TEXT NOT NULL
);
