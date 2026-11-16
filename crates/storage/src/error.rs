//! `StorageError`: every failure mode this crate can surface, including a
//! migration-version mismatch so a stale binary refuses to silently
//! misread a newer on-disk schema.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Database(#[from] redb::DatabaseError),
    #[error("transaction error: {0}")]
    Transaction(#[from] redb::TransactionError),
    #[error("table error: {0}")]
    Table(#[from] redb::TableError),
    #[error("commit error: {0}")]
    Commit(#[from] redb::CommitError),
    #[error("storage engine error: {0}")]
    Engine(#[from] redb::StorageError),
    #[error("serialization error: {0}")]
    Serde(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error(
        "on-disk schema is at version {on_disk}, this binary expects {expected}; refusing to \
         open without an explicit migration"
    )]
    MigrationMismatch { on_disk: u64, expected: u64 },
    #[error("unknown logical table: {0}")]
    UnknownTable(String),
    #[error("datetime parse error: {0}")]
    DateTimeParse(String),
    #[cfg(feature = "sqlite")]
    #[error("sqlite error: {0}")]
    Sqlite(#[from] sqlx::Error),
}

pub type StorageResult<T> = Result<T, StorageError>;
