use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension as _, TransactionBehavior, params, params_from_iter};
use rusqlite_migration::{M, Migrations};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use zeroize::Zeroizing;

static MIGRATIONS: LazyLock<Migrations<'static>> =
    LazyLock::new(|| Migrations::new(vec![M::up(include_str!("../migrations/0001_init.sql"))]));

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("migration error: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("seal/open failed: {0}")]
    Seal(String),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("KV quota exceeded for plugin '{plugin_id}': used={used}, quota={quota}")]
    QuotaExceeded {
        plugin_id: String,
        used: u64,
        quota: u64,
    },
    #[error("record not found: {0}")]
    NotFound(String),
    #[error("decrypted secret is not valid UTF-8")]
    InvalidUtf8,
}

/// Platform sealing abstraction (Android Keystore AES-256-GCM or hostd keystore).
/// Secrets are never persisted in plaintext.
pub trait SecretSealer: Send + Sync {
    fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, StoreError>;
    fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginRecord {
    pub id: String,
    pub version: String,
    pub name: String,
    pub publisher_key: String,
    pub wasm_sha256: String,
    pub manifest_json: String,
    pub enabled: bool,
    pub installed_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub id: String,
    pub slug: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolPolicyRecord {
    pub scope: String,
    pub plugin_id: String,
    pub tool: String,
    pub policy: String,
    pub until_ts: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GrantRecord {
    pub id: String,
    pub client_id: String,
    pub client_name: Option<String>,
    pub profile_id: String,
    pub scopes: Vec<String>,
    pub created_at: i64,
    pub expires_at: i64,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewAuditEntry {
    pub ts: i64,
    pub request_id: String,
    pub client_id: Option<String>,
    pub profile_id: Option<String>,
    pub plugin_id: Option<String>,
    pub tool: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub duration_ms: Option<i64>,
    pub status: Option<String>,
    /// Always `None` unless the user explicitly enables redacted argument previews.
    pub args_preview: Option<String>,
    pub output_bytes: Option<i64>,
    pub egress_json: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    pub ts: i64,
    pub request_id: String,
    pub client_id: Option<String>,
    pub profile_id: Option<String>,
    pub plugin_id: Option<String>,
    pub tool: Option<String>,
    pub decision: String,
    pub reason: Option<String>,
    pub duration_ms: Option<i64>,
    pub status: Option<String>,
    pub args_preview: Option<String>,
    pub output_bytes: Option<i64>,
    pub egress_json: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditQuery {
    pub plugin_id: Option<String>,
    pub profile_id: Option<String>,
    pub client_id: Option<String>,
    pub decision: Option<String>,
    pub since_ts: Option<i64>,
    pub until_ts: Option<i64>,
    pub limit: Option<usize>,
}

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, StoreError> {
        let mut conn = Connection::open(path)?;
        conn.busy_timeout(Duration::from_secs(5))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        MIGRATIONS.to_latest(&mut conn)?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        let mut conn = Connection::open_in_memory()?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        MIGRATIONS.to_latest(&mut conn)?;
        Ok(Self { conn })
    }

    // --- Plugins ---

    pub fn upsert_plugin(&self, p: &PluginRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO plugins (id, version, name, publisher_key, wasm_sha256, manifest_json, enabled, installed_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
               version = excluded.version,
               name = excluded.name,
               publisher_key = excluded.publisher_key,
               wasm_sha256 = excluded.wasm_sha256,
               manifest_json = excluded.manifest_json,
               enabled = excluded.enabled,
               updated_at = excluded.updated_at",
            params![
                p.id,
                p.version,
                p.name,
                p.publisher_key,
                p.wasm_sha256,
                p.manifest_json,
                i64::from(p.enabled),
                p.installed_at,
                p.updated_at
            ],
        )?;
        Ok(())
    }

    pub fn get_plugin(&self, id: &str) -> Result<Option<PluginRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, version, name, publisher_key, wasm_sha256, manifest_json, enabled, installed_at, updated_at
                 FROM plugins WHERE id = ?1",
                params![id],
                row_to_plugin,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_plugins(&self) -> Result<Vec<PluginRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, version, name, publisher_key, wasm_sha256, manifest_json, enabled, installed_at, updated_at
             FROM plugins ORDER BY id ASC",
        )?;
        let rows = stmt
            .query_map([], row_to_plugin)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn set_plugin_enabled(
        &self,
        id: &str,
        enabled: bool,
        updated_at: i64,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE plugins SET enabled = ?2, updated_at = ?3 WHERE id = ?1",
            params![id, i64::from(enabled), updated_at],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(format!("plugin '{id}'")));
        }
        Ok(())
    }

    pub fn delete_plugin(&mut self, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM plugin_permissions WHERE plugin_id = ?1",
            params![id],
        )?;
        tx.execute(
            "DELETE FROM profile_plugins WHERE plugin_id = ?1",
            params![id],
        )?;
        tx.execute(
            "DELETE FROM tool_policies WHERE plugin_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM kv WHERE plugin_id = ?1", params![id])?;
        tx.execute("DELETE FROM secrets WHERE plugin_id = ?1", params![id])?;
        tx.execute(
            "DELETE FROM plugin_config WHERE plugin_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM plugins WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    // --- Permissions ---

    pub fn set_plugin_permission(
        &self,
        plugin_id: &str,
        capability: &str,
        granted: bool,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO plugin_permissions (plugin_id, capability, granted)
             VALUES (?1, ?2, ?3)
             ON CONFLICT(plugin_id, capability) DO UPDATE SET granted = excluded.granted",
            params![plugin_id, capability, i64::from(granted)],
        )?;
        Ok(())
    }

    pub fn list_plugin_permissions(
        &self,
        plugin_id: &str,
    ) -> Result<Vec<(String, bool)>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT capability, granted FROM plugin_permissions WHERE plugin_id = ?1 ORDER BY capability ASC",
        )?;
        let rows = stmt
            .query_map(params![plugin_id], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? != 0))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // --- Profiles ---

    pub fn upsert_profile(&self, p: &ProfileRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO profiles (id, slug, name) VALUES (?1, ?2, ?3)
             ON CONFLICT(id) DO UPDATE SET slug = excluded.slug, name = excluded.name",
            params![p.id, p.slug, p.name],
        )?;
        Ok(())
    }

    pub fn get_profile_by_slug(&self, slug: &str) -> Result<Option<ProfileRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, slug, name FROM profiles WHERE slug = ?1",
                params![slug],
                |r| {
                    Ok(ProfileRecord {
                        id: r.get(0)?,
                        slug: r.get(1)?,
                        name: r.get(2)?,
                    })
                },
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_profiles(&self) -> Result<Vec<ProfileRecord>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, slug, name FROM profiles ORDER BY slug ASC")?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ProfileRecord {
                    id: r.get(0)?,
                    slug: r.get(1)?,
                    name: r.get(2)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn delete_profile(&mut self, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM profile_plugins WHERE profile_id = ?1",
            params![id],
        )?;
        tx.execute("DELETE FROM profiles WHERE id = ?1", params![id])?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_profile_plugins(
        &mut self,
        profile_id: &str,
        plugin_ids: &[String],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM profile_plugins WHERE profile_id = ?1",
            params![profile_id],
        )?;
        for plugin_id in plugin_ids {
            tx.execute(
                "INSERT OR IGNORE INTO profile_plugins (profile_id, plugin_id) VALUES (?1, ?2)",
                params![profile_id, plugin_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn list_profile_plugins(&self, profile_id: &str) -> Result<Vec<String>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT plugin_id FROM profile_plugins WHERE profile_id = ?1 ORDER BY plugin_id ASC",
        )?;
        let rows = stmt
            .query_map(params![profile_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // --- Tool Policies ---

    pub fn set_tool_policy(&self, p: &ToolPolicyRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO tool_policies (scope, plugin_id, tool, policy, until_ts)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(scope, plugin_id, tool) DO UPDATE SET
               policy = excluded.policy,
               until_ts = excluded.until_ts",
            params![p.scope, p.plugin_id, p.tool, p.policy, p.until_ts],
        )?;
        Ok(())
    }

    pub fn delete_tool_policy(
        &self,
        scope: &str,
        plugin_id: &str,
        tool: &str,
    ) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM tool_policies WHERE scope = ?1 AND plugin_id = ?2 AND tool = ?3",
            params![scope, plugin_id, tool],
        )?;
        Ok(())
    }

    pub fn list_tool_policies(&self) -> Result<Vec<ToolPolicyRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT scope, plugin_id, tool, policy, until_ts
             FROM tool_policies ORDER BY scope, plugin_id, tool",
        )?;
        let rows = stmt
            .query_map([], |r| {
                Ok(ToolPolicyRecord {
                    scope: r.get(0)?,
                    plugin_id: r.get(1)?,
                    tool: r.get(2)?,
                    policy: r.get(3)?,
                    until_ts: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // --- Grants ---

    pub fn upsert_grant(&self, g: &GrantRecord) -> Result<(), StoreError> {
        let scopes_json = serde_json::to_string(&g.scopes)?;
        self.conn.execute(
            "INSERT INTO grants (id, client_id, client_name, profile_id, scopes, created_at, expires_at, revoked_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(id) DO UPDATE SET
               client_name = excluded.client_name,
               scopes = excluded.scopes,
               expires_at = excluded.expires_at,
               revoked_at = excluded.revoked_at",
            params![
                g.id,
                g.client_id,
                g.client_name,
                g.profile_id,
                scopes_json,
                g.created_at,
                g.expires_at,
                g.revoked_at
            ],
        )?;
        Ok(())
    }

    pub fn get_grant(&self, id: &str) -> Result<Option<GrantRecord>, StoreError> {
        self.conn
            .query_row(
                "SELECT id, client_id, client_name, profile_id, scopes, created_at, expires_at, revoked_at
                 FROM grants WHERE id = ?1",
                params![id],
                row_to_grant,
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn list_grants(&self) -> Result<Vec<GrantRecord>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT id, client_id, client_name, profile_id, scopes, created_at, expires_at, revoked_at
             FROM grants ORDER BY created_at DESC",
        )?;
        let rows = stmt
            .query_map([], row_to_grant)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn revoke_grant(&self, id: &str, revoked_at: i64) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE grants SET revoked_at = ?2 WHERE id = ?1",
            params![id, revoked_at],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(format!("grant '{id}'")));
        }
        Ok(())
    }

    // --- Plugin Config ---

    pub fn set_plugin_config(&self, plugin_id: &str, config_json: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO plugin_config (plugin_id, config_json) VALUES (?1, ?2)
             ON CONFLICT(plugin_id) DO UPDATE SET config_json = excluded.config_json",
            params![plugin_id, config_json],
        )?;
        Ok(())
    }

    pub fn get_plugin_config(&self, plugin_id: &str) -> Result<Option<String>, StoreError> {
        self.conn
            .query_row(
                "SELECT config_json FROM plugin_config WHERE plugin_id = ?1",
                params![plugin_id],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::from)
    }

    // --- KV (atomic per-plugin byte quota) ---

    pub fn kv_get(&self, plugin_id: &str, key: &str) -> Result<Option<Vec<u8>>, StoreError> {
        self.conn
            .query_row(
                "SELECT value FROM kv WHERE plugin_id = ?1 AND key = ?2",
                params![plugin_id, key],
                |r| r.get(0),
            )
            .optional()
            .map_err(StoreError::from)
    }

    pub fn kv_set(
        &mut self,
        plugin_id: &str,
        key: &str,
        value: &[u8],
        quota_bytes: u64,
    ) -> Result<(), StoreError> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let current_total: i64 = tx.query_row(
            "SELECT COALESCE(SUM(LENGTH(CAST(key AS BLOB)) + LENGTH(value)), 0)
             FROM kv WHERE plugin_id = ?1",
            params![plugin_id],
            |r| r.get(0),
        )?;
        let existing_entry: i64 = tx
            .query_row(
                "SELECT LENGTH(CAST(key AS BLOB)) + LENGTH(value)
                 FROM kv WHERE plugin_id = ?1 AND key = ?2",
                params![plugin_id, key],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0);
        let new_entry = (key.len() as u64).saturating_add(value.len() as u64);
        let projected = (current_total.max(0) as u64)
            .saturating_sub(existing_entry.max(0) as u64)
            .saturating_add(new_entry);
        if projected > quota_bytes {
            return Err(StoreError::QuotaExceeded {
                plugin_id: plugin_id.to_string(),
                used: projected,
                quota: quota_bytes,
            });
        }
        tx.execute(
            "INSERT INTO kv (plugin_id, key, value) VALUES (?1, ?2, ?3)
             ON CONFLICT(plugin_id, key) DO UPDATE SET value = excluded.value",
            params![plugin_id, key, value],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn kv_delete(&self, plugin_id: &str, key: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM kv WHERE plugin_id = ?1 AND key = ?2",
            params![plugin_id, key],
        )?;
        Ok(())
    }

    pub fn kv_list_keys(&self, plugin_id: &str, prefix: &str) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM kv WHERE plugin_id = ?1 ORDER BY key ASC")?;
        let rows = stmt
            .query_map(params![plugin_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows.into_iter().filter(|k| k.starts_with(prefix)).collect())
    }

    pub fn kv_usage_bytes(&self, plugin_id: &str) -> Result<u64, StoreError> {
        let used: i64 = self.conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(CAST(key AS BLOB)) + LENGTH(value)), 0)
             FROM kv WHERE plugin_id = ?1",
            params![plugin_id],
            |r| r.get(0),
        )?;
        Ok(used.max(0) as u64)
    }

    // --- Secrets (always sealed at rest) ---

    pub fn secret_set(
        &self,
        plugin_id: &str,
        key: &str,
        value: &str,
        sealer: &dyn SecretSealer,
    ) -> Result<(), StoreError> {
        let sealed = sealer.seal(value.as_bytes())?;
        self.conn.execute(
            "INSERT INTO secrets (plugin_id, key, sealed) VALUES (?1, ?2, ?3)
             ON CONFLICT(plugin_id, key) DO UPDATE SET sealed = excluded.sealed",
            params![plugin_id, key, sealed],
        )?;
        Ok(())
    }

    pub fn secret_get(
        &self,
        plugin_id: &str,
        key: &str,
        sealer: &dyn SecretSealer,
    ) -> Result<Option<Zeroizing<String>>, StoreError> {
        let sealed: Option<Vec<u8>> = self
            .conn
            .query_row(
                "SELECT sealed FROM secrets WHERE plugin_id = ?1 AND key = ?2",
                params![plugin_id, key],
                |r| r.get(0),
            )
            .optional()?;
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let plain = sealer.open(&sealed)?;
        let s = String::from_utf8(plain.to_vec()).map_err(|_| StoreError::InvalidUtf8)?;
        Ok(Some(Zeroizing::new(s)))
    }

    pub fn secret_delete(&self, plugin_id: &str, key: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM secrets WHERE plugin_id = ?1 AND key = ?2",
            params![plugin_id, key],
        )?;
        Ok(())
    }

    pub fn secret_list_keys(&self, plugin_id: &str) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM secrets WHERE plugin_id = ?1 ORDER BY key ASC")?;
        let rows = stmt
            .query_map(params![plugin_id], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    // --- Audit Log ---

    pub fn audit_append(&self, e: &NewAuditEntry) -> Result<i64, StoreError> {
        self.conn.execute(
            "INSERT INTO audit_log
             (ts, request_id, client_id, profile_id, plugin_id, tool, decision, reason,
              duration_ms, status, args_preview, output_bytes, egress_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                e.ts,
                e.request_id,
                e.client_id,
                e.profile_id,
                e.plugin_id,
                e.tool,
                e.decision,
                e.reason,
                e.duration_ms,
                e.status,
                e.args_preview,
                e.output_bytes,
                e.egress_json
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn audit_query(&self, q: &AuditQuery) -> Result<Vec<AuditEntry>, StoreError> {
        let mut sql = String::from(
            "SELECT id, ts, request_id, client_id, profile_id, plugin_id, tool, decision,
                    reason, duration_ms, status, args_preview, output_bytes, egress_json
             FROM audit_log WHERE 1=1",
        );
        let mut values: Vec<rusqlite::types::Value> = Vec::new();
        if let Some(ref v) = q.plugin_id {
            sql.push_str(" AND plugin_id = ?");
            values.push(v.clone().into());
        }
        if let Some(ref v) = q.profile_id {
            sql.push_str(" AND profile_id = ?");
            values.push(v.clone().into());
        }
        if let Some(ref v) = q.client_id {
            sql.push_str(" AND client_id = ?");
            values.push(v.clone().into());
        }
        if let Some(ref v) = q.decision {
            sql.push_str(" AND decision = ?");
            values.push(v.clone().into());
        }
        if let Some(v) = q.since_ts {
            sql.push_str(" AND ts >= ?");
            values.push(v.into());
        }
        if let Some(v) = q.until_ts {
            sql.push_str(" AND ts <= ?");
            values.push(v.into());
        }
        sql.push_str(" ORDER BY ts DESC, id DESC");
        if let Some(limit) = q.limit {
            sql.push_str(" LIMIT ?");
            values.push((limit as i64).into());
        }

        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt
            .query_map(params_from_iter(values), row_to_audit)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn audit_prune_before(&self, cutoff_ts: i64) -> Result<usize, StoreError> {
        let deleted = self
            .conn
            .execute("DELETE FROM audit_log WHERE ts < ?1", params![cutoff_ts])?;
        Ok(deleted)
    }

    pub fn audit_export_jsonl(&self, q: &AuditQuery) -> Result<String, StoreError> {
        let entries = self.audit_query(q)?;
        let mut out = String::new();
        for entry in entries {
            out.push_str(&serde_json::to_string(&entry)?);
            out.push('\n');
        }
        Ok(out)
    }
}

fn row_to_plugin(r: &rusqlite::Row<'_>) -> rusqlite::Result<PluginRecord> {
    Ok(PluginRecord {
        id: r.get(0)?,
        version: r.get(1)?,
        name: r.get(2)?,
        publisher_key: r.get(3)?,
        wasm_sha256: r.get(4)?,
        manifest_json: r.get(5)?,
        enabled: r.get::<_, i64>(6)? != 0,
        installed_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn row_to_grant(r: &rusqlite::Row<'_>) -> rusqlite::Result<GrantRecord> {
    let scopes_json: String = r.get(4)?;
    let scopes: Vec<String> = serde_json::from_str(&scopes_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(GrantRecord {
        id: r.get(0)?,
        client_id: r.get(1)?,
        client_name: r.get(2)?,
        profile_id: r.get(3)?,
        scopes,
        created_at: r.get(5)?,
        expires_at: r.get(6)?,
        revoked_at: r.get(7)?,
    })
}

fn row_to_audit(r: &rusqlite::Row<'_>) -> rusqlite::Result<AuditEntry> {
    Ok(AuditEntry {
        id: r.get(0)?,
        ts: r.get(1)?,
        request_id: r.get(2)?,
        client_id: r.get(3)?,
        profile_id: r.get(4)?,
        plugin_id: r.get(5)?,
        tool: r.get(6)?,
        decision: r.get(7)?,
        reason: r.get(8)?,
        duration_ms: r.get(9)?,
        status: r.get(10)?,
        args_preview: r.get(11)?,
        output_bytes: r.get(12)?,
        egress_json: r.get(13)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct XorSealer(u8);

    impl SecretSealer for XorSealer {
        fn seal(&self, plaintext: &[u8]) -> Result<Vec<u8>, StoreError> {
            Ok(plaintext.iter().map(|b| b ^ self.0).collect())
        }

        fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, StoreError> {
            Ok(Zeroizing::new(sealed.iter().map(|b| b ^ self.0).collect()))
        }
    }

    #[test]
    fn migration_reopen_and_crud_work() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("yadori.db");

        {
            let mut store = Store::open(&db_path).unwrap();
            let plugin = PluginRecord {
                id: "modile".into(),
                version: "1.0.0".into(),
                name: "Modile".into(),
                publisher_key: "pk".into(),
                wasm_sha256: "abc".into(),
                manifest_json: "{}".into(),
                enabled: false,
                installed_at: 100,
                updated_at: 100,
            };
            store.upsert_plugin(&plugin).unwrap();
            store.set_plugin_enabled("modile", true, 101).unwrap();
            assert!(store.get_plugin("modile").unwrap().unwrap().enabled);

            store
                .set_plugin_permission("modile", "notifications", true)
                .unwrap();
            assert_eq!(
                store.list_plugin_permissions("modile").unwrap(),
                vec![("notifications".into(), true)]
            );

            store
                .upsert_profile(&ProfileRecord {
                    id: "p1".into(),
                    slug: "university".into(),
                    name: "University".into(),
                })
                .unwrap();
            store.set_profile_plugins("p1", &["modile".into()]).unwrap();
            assert_eq!(
                store.list_profile_plugins("p1").unwrap(),
                vec!["modile".to_string()]
            );

            store
                .set_tool_policy(&ToolPolicyRecord {
                    scope: "global".into(),
                    plugin_id: "modile".into(),
                    tool: "submit".into(),
                    policy: "allow_until".into(),
                    until_ts: Some(500),
                })
                .unwrap();
            assert_eq!(store.list_tool_policies().unwrap().len(), 1);

            store
                .upsert_grant(&GrantRecord {
                    id: "g1".into(),
                    client_id: "c1".into(),
                    client_name: Some("Claude".into()),
                    profile_id: "p1".into(),
                    scopes: vec!["tools:read".into()],
                    created_at: 100,
                    expires_at: 1000,
                    revoked_at: None,
                })
                .unwrap();
            store.revoke_grant("g1", 200).unwrap();
            assert_eq!(
                store.get_grant("g1").unwrap().unwrap().revoked_at,
                Some(200)
            );

            store
                .set_plugin_config("modile", r#"{"base_url":"https://m.example"}"#)
                .unwrap();
            assert_eq!(
                store.get_plugin_config("modile").unwrap().as_deref(),
                Some(r#"{"base_url":"https://m.example"}"#)
            );

            store.delete_plugin("modile").unwrap();
            assert!(store.get_plugin("modile").unwrap().is_none());
            assert!(store.list_profile_plugins("p1").unwrap().is_empty());
            assert!(store.list_tool_policies().unwrap().is_empty());
        }

        // Reopening must be idempotent
        let store = Store::open(&db_path).unwrap();
        assert_eq!(store.list_profiles().unwrap().len(), 1);
    }

    #[test]
    fn kv_enforces_exact_quota_and_isolates_plugins() {
        let mut store = Store::open_in_memory().unwrap();
        // "k1" (2 bytes) + "abcd" (4 bytes) = 6 bytes
        store.kv_set("p1", "k1", b"abcd", 10).unwrap();
        assert_eq!(store.kv_usage_bytes("p1").unwrap(), 6);
        assert_eq!(
            store.kv_get("p1", "k1").unwrap().as_deref(),
            Some(&b"abcd"[..])
        );

        // Overwriting k1 with 8 bytes -> total 2 + 8 = 10 bytes (exact boundary)
        store.kv_set("p1", "k1", b"12345678", 10).unwrap();
        assert_eq!(store.kv_usage_bytes("p1").unwrap(), 10);

        // Overflowing must fail without corrupting existing data
        assert!(matches!(
            store.kv_set("p1", "k1", b"123456789", 10),
            Err(StoreError::QuotaExceeded { .. })
        ));
        assert_eq!(
            store.kv_get("p1", "k1").unwrap().as_deref(),
            Some(&b"12345678"[..])
        );

        // Separate plugin has its own quota
        store.kv_set("p2", "k1", b"12345678", 10).unwrap();
        assert_eq!(store.kv_list_keys("p1", "k").unwrap(), vec!["k1"]);
        store.kv_delete("p1", "k1").unwrap();
        assert_eq!(store.kv_usage_bytes("p1").unwrap(), 0);
        assert_eq!(store.kv_usage_bytes("p2").unwrap(), 10);
    }

    #[test]
    fn secrets_are_never_stored_in_plaintext_on_disk() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("secrets.db");
        let secret_value = "SUPER_SECRET_MOODLE_TOKEN_987654321";
        let sealer = XorSealer(0x5A);

        {
            let store = Store::open(&db_path).unwrap();
            store
                .secret_set("modile", "moodle_token", secret_value, &sealer)
                .unwrap();
            let got = store
                .secret_get("modile", "moodle_token", &sealer)
                .unwrap()
                .unwrap();
            assert_eq!(got.as_str(), secret_value);
            assert_eq!(
                store.secret_list_keys("modile").unwrap(),
                vec!["moodle_token"]
            );
            // Cross-plugin lookup returns None
            assert!(
                store
                    .secret_get("other", "moodle_token", &sealer)
                    .unwrap()
                    .is_none()
            );
        }

        // Scan raw SQLite file (and WAL if present) to ensure plaintext is absent.
        for suffix in ["", "-wal"] {
            let p = dir.path().join(format!("secrets.db{suffix}"));
            if p.exists() {
                let raw = std::fs::read(&p).unwrap();
                assert!(
                    !raw.windows(secret_value.len())
                        .any(|w| w == secret_value.as_bytes()),
                    "plaintext secret found in raw DB file {p:?}"
                );
            }
        }
    }

    #[test]
    fn audit_log_filter_prune_and_jsonl_export() {
        let store = Store::open_in_memory().unwrap();
        let base = 1_766_400_000;
        let old_ts = base - 31 * 86_400;

        store
            .audit_append(&NewAuditEntry {
                ts: old_ts,
                request_id: "r_old".into(),
                plugin_id: Some("modile".into()),
                decision: "allow".into(),
                ..Default::default()
            })
            .unwrap();
        store
            .audit_append(&NewAuditEntry {
                ts: base,
                request_id: "r_new_allow".into(),
                client_id: Some("c1".into()),
                profile_id: Some("p1".into()),
                plugin_id: Some("modile".into()),
                tool: Some("list".into()),
                decision: "allow".into(),
                reason: Some("user_allowed".into()),
                duration_ms: Some(12),
                status: Some("ok".into()),
                output_bytes: Some(256),
                ..Default::default()
            })
            .unwrap();
        store
            .audit_append(&NewAuditEntry {
                ts: base + 1,
                request_id: "r_new_deny".into(),
                client_id: Some("c2".into()),
                plugin_id: Some("echo".into()),
                decision: "deny".into(),
                ..Default::default()
            })
            .unwrap();

        let filtered = store
            .audit_query(&AuditQuery {
                plugin_id: Some("modile".into()),
                decision: Some("allow".into()),
                ..Default::default()
            })
            .unwrap();
        assert_eq!(filtered.len(), 2);
        assert!(filtered[0].args_preview.is_none());

        let pruned = store.audit_prune_before(base - 30 * 86_400).unwrap();
        assert_eq!(pruned, 1);

        let jsonl = store
            .audit_export_jsonl(&AuditQuery {
                plugin_id: Some("modile".into()),
                ..Default::default()
            })
            .unwrap();
        let lines: Vec<&str> = jsonl.lines().collect();
        assert_eq!(lines.len(), 1);
        let parsed: AuditEntry = serde_json::from_str(lines[0]).unwrap();
        assert_eq!(parsed.request_id, "r_new_allow");
    }
}
