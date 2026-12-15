use redb::{Database, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::Arc;
use subtle::ConstantTimeEq;

/// Current persistent storage schema version.
pub const SCHEMA_VERSION: u32 = 1;

const SCHEMA_META: TableDefinition<&str, u32> = TableDefinition::new("schema_meta");
const USERS: TableDefinition<&str, &str> = TableDefinition::new("users");
const GROUPS: TableDefinition<&str, &str> = TableDefinition::new("groups");
/// Existing `apps/otak-server` map event archive tables preserved across migrations.
pub const EVENTS_TABLE: TableDefinition<i64, &str> = TableDefinition::new("events");
pub const IDS_TABLE: TableDefinition<u128, i64> = TableDefinition::new("ids");

/// Errors produced by [`ServerStore`].
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum CoreError {
    #[error("storage error: {0}")]
    Storage(String),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

impl From<redb::Error> for CoreError {
    fn from(value: redb::Error) -> Self {
        Self::Storage(value.to_string())
    }
}

impl From<redb::DatabaseError> for CoreError {
    fn from(value: redb::DatabaseError) -> Self {
        Self::Storage(value.to_string())
    }
}

impl From<redb::TableError> for CoreError {
    fn from(value: redb::TableError) -> Self {
        Self::Storage(value.to_string())
    }
}

impl From<redb::TransactionError> for CoreError {
    fn from(value: redb::TransactionError) -> Self {
        Self::Storage(value.to_string())
    }
}

impl From<redb::StorageError> for CoreError {
    fn from(value: redb::StorageError) -> Self {
        Self::Storage(value.to_string())
    }
}

impl From<redb::CommitError> for CoreError {
    fn from(value: redb::CommitError) -> Self {
        Self::Storage(value.to_string())
    }
}

/// Direction of a TAK group assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum GroupDirection {
    In,
    Out,
    Both,
}

/// TAK routing/access group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub direction: GroupDirection,
    pub active: bool,
}

/// Registered server user with group memberships.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct User {
    pub username: String,
    pub secret: String,
    pub groups: Vec<String>,
    pub active: bool,
}

/// Exported map event row for non-destructive migration and rollback verification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredEvent {
    pub seq: i64,
    pub uid: u128,
    pub xml: String,
}

/// Persistent store for server users, groups, and map archive events.
#[derive(Clone)]
pub struct ServerStore {
    db: Arc<Database>,
}

impl ServerStore {
    /// Open or create the database at `path` and run idempotent schema initialization.
    ///
    /// Preserves any existing `events` and `ids` tables written by `apps/otak-server`.
    ///
    /// # Errors
    /// Returns [`CoreError`] if the database cannot be opened or initialized.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let db = Database::create(path)?;
        let tx = db.begin_write()?;
        {
            let mut meta = tx.open_table(SCHEMA_META)?;
            meta.insert("version", SCHEMA_VERSION)?;
            tx.open_table(USERS)?;
            tx.open_table(GROUPS)?;
            tx.open_table(EVENTS_TABLE)?;
            tx.open_table(IDS_TABLE)?;
        }
        tx.commit()?;
        Ok(Self { db: Arc::new(db) })
    }

    /// Return the current schema version stored in `schema_meta`.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage read failure.
    pub fn schema_version(&self) -> Result<u32, CoreError> {
        let tx = self.db.begin_read()?;
        let meta = tx.open_table(SCHEMA_META)?;
        Ok(meta.get("version")?.map_or(0, |v| v.value()))
    }

    /// Insert or update a group.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage or serialization failure.
    pub fn upsert_group(&self, group: &Group) -> Result<(), CoreError> {
        let encoded = serde_json::to_string(group)?;
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(GROUPS)?;
            table.insert(group.name.as_str(), encoded.as_str())?;
        }
        tx.commit()?;
        Ok(())
    }

    /// List all stored groups.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage or deserialization failure.
    pub fn list_groups(&self) -> Result<Vec<Group>, CoreError> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(GROUPS)?;
        let mut out = Vec::new();
        for entry in table.iter()? {
            let (_, val) = entry?;
            out.push(serde_json::from_str(val.value())?);
        }
        Ok(out)
    }

    /// Insert or update a user.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage or serialization failure.
    pub fn upsert_user(&self, user: &User) -> Result<(), CoreError> {
        let encoded = serde_json::to_string(user)?;
        let tx = self.db.begin_write()?;
        {
            let mut table = tx.open_table(USERS)?;
            table.insert(user.username.as_str(), encoded.as_str())?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Look up a user by username.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage or deserialization failure.
    pub fn get_user(&self, username: &str) -> Result<Option<User>, CoreError> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(USERS)?;
        match table.get(username)? {
            Some(val) => Ok(Some(serde_json::from_str(val.value())?)),
            None => Ok(None),
        }
    }

    /// List all stored users.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage or deserialization failure.
    pub fn list_users(&self) -> Result<Vec<User>, CoreError> {
        let tx = self.db.begin_read()?;
        let table = tx.open_table(USERS)?;
        let mut out = Vec::new();
        for entry in table.iter()? {
            let (_, val) = entry?;
            out.push(serde_json::from_str(val.value())?);
        }
        Ok(out)
    }

    /// Authenticate an active user using constant-time secret comparison.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage failure.
    pub fn authenticate_user(
        &self,
        username: &str,
        secret: &str,
    ) -> Result<Option<User>, CoreError> {
        let Some(user) = self.get_user(username)? else {
            return Ok(None);
        };
        if !user.active {
            return Ok(None);
        }
        if bool::from(user.secret.as_bytes().ct_eq(secret.as_bytes())) {
            Ok(Some(user))
        } else {
            Ok(None)
        }
    }

    /// Export all rows from the `events` and `ids` archive tables for migration/rollback.
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage failure.
    pub fn export_events(&self) -> Result<Vec<StoredEvent>, CoreError> {
        let tx = self.db.begin_read()?;
        let events = tx.open_table(EVENTS_TABLE)?;
        let ids = tx.open_table(IDS_TABLE)?;
        let mut by_seq = std::collections::BTreeMap::new();
        for entry in ids.iter()? {
            let (uid, seq) = entry?;
            by_seq.insert(seq.value(), uid.value());
        }
        let mut out = Vec::new();
        for entry in events.iter()? {
            let (seq, xml) = entry?;
            let seq_val = seq.value();
            let uid = by_seq.get(&seq_val).copied().unwrap_or(0);
            out.push(StoredEvent {
                seq: seq_val,
                uid,
                xml: xml.value().to_owned(),
            });
        }
        Ok(out)
    }

    /// Import exported event rows idempotently (supports repeatable migration and rollback).
    ///
    /// # Errors
    /// Returns [`CoreError`] on storage failure.
    pub fn import_events(&self, rows: &[StoredEvent]) -> Result<(), CoreError> {
        let tx = self.db.begin_write()?;
        {
            let mut events = tx.open_table(EVENTS_TABLE)?;
            let mut ids = tx.open_table(IDS_TABLE)?;
            for row in rows {
                events.insert(row.seq, row.xml.as_str())?;
                if row.uid != 0 {
                    ids.insert(row.uid, row.seq)?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }
}
