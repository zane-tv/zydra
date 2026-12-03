//! Pure-Rust Android SQLite shim backed by bundled `rusqlite` and jailed inside `VirtualFs`.

use parking_lot::Mutex;
use rusqlite::types::{ToSqlOutput, Value, ValueRef};
use rusqlite::{params_from_iter, Connection, ToSql};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use zydra_abi::VirtualFs;
use zydra_types::{ZydraError, ZydraResult};

/// Typed SQL parameter / cell value mapped cleanly to SQLite's dynamic type system.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

impl ToSql for SqlValue {
    fn to_sql(&self) -> rusqlite::Result<ToSqlOutput<'_>> {
        let val = match self {
            Self::Null => Value::Null,
            Self::Integer(v) => Value::Integer(*v),
            Self::Real(v) => Value::Real(*v),
            Self::Text(s) => Value::Text(s.clone()),
            Self::Blob(b) => Value::Blob(b.clone()),
        };
        Ok(ToSqlOutput::Owned(val))
    }
}

impl SqlValue {
    fn from_value_ref(v: ValueRef<'_>) -> Self {
        match v {
            ValueRef::Null => Self::Null,
            ValueRef::Integer(i) => Self::Integer(i),
            ValueRef::Real(r) => Self::Real(r),
            ValueRef::Text(t) => Self::Text(String::from_utf8_lossy(t).into_owned()),
            ValueRef::Blob(b) => Self::Blob(b.to_vec()),
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match *self {
            Self::Integer(v) => Some(v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Text(s) => Some(s.as_str()),
            _ => None,
        }
    }
}

/// Tabular result returned by [`SqliteShim::query_rows`].
#[derive(Debug, Clone, PartialEq)]
pub struct SqlQueryResult {
    pub columns: Vec<String>,
    pub rows: Vec<Vec<SqlValue>>,
}

fn map_sql_err(err: rusqlite::Error) -> ZydraError {
    ZydraError::Runtime(format!("sqlite error: {err}"))
}

fn validate_jailed_db_path(vfs: &dyn VirtualFs, android_path: &str) -> ZydraResult<PathBuf> {
    if android_path.is_empty() || android_path.contains('\0') {
        return Err(ZydraError::Sandbox("invalid empty or NUL database path".into()));
    }
    for comp in Path::new(android_path).components() {
        if matches!(comp, Component::ParentDir) {
            return Err(ZydraError::Sandbox(format!(
                "SQLite path traversal blocked for `{android_path}`"
            )));
        }
    }
    let normalized = if android_path.starts_with('/') {
        android_path.to_string()
    } else {
        format!("/{android_path}")
    };
    let resolved = vfs.resolve_android_path(&normalized)?;
    let root = vfs.root_host_dir();
    if !resolved.starts_with(root) {
        return Err(ZydraError::Sandbox(format!(
            "SQLite database `{}` escapes instance rootfs `{}`",
            resolved.display(),
            root.display()
        )));
    }
    if let Some(parent) = resolved.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(resolved)
}

fn run_query(conn: &Connection, sql: &str, params: &[SqlValue]) -> ZydraResult<SqlQueryResult> {
    let mut stmt = conn.prepare(sql).map_err(map_sql_err)?;
    let columns: Vec<String> = stmt
        .column_names()
        .into_iter()
        .map(ToOwned::to_owned)
        .collect();
    let col_count = columns.len();

    let mut rows_out = Vec::new();
    let mut rows = stmt.query(params_from_iter(params.iter())).map_err(map_sql_err)?;
    while let Some(row) = rows.next().map_err(map_sql_err)? {
        let mut cells = Vec::with_capacity(col_count);
        for idx in 0..col_count {
            let vref = row.get_ref(idx).map_err(map_sql_err)?;
            cells.push(SqlValue::from_value_ref(vref));
        }
        rows_out.push(cells);
    }

    Ok(SqlQueryResult {
        columns,
        rows: rows_out,
    })
}

/// Active SQLite transaction handle yielded to [`SqliteShim::with_transaction`].
pub struct SqliteTx<'a> {
    conn: &'a Connection,
}

impl<'a> SqliteTx<'a> {
    pub fn exec(&self, sql: &str) -> ZydraResult<()> {
        self.conn.execute_batch(sql).map_err(map_sql_err)
    }

    pub fn execute(&self, sql: &str, params: &[SqlValue]) -> ZydraResult<usize> {
        self.conn
            .execute(sql, params_from_iter(params.iter()))
            .map_err(map_sql_err)
    }

    pub fn query_rows(&self, sql: &str, params: &[SqlValue]) -> ZydraResult<SqlQueryResult> {
        run_query(self.conn, sql, params)
    }
}

/// Thread-safe, VirtualFS-jailed SQLite database shim for `android.database.sqlite.*`.
pub struct SqliteShim {
    conn: Mutex<Connection>,
    android_path: Option<String>,
    in_memory: bool,
}

impl SqliteShim {
    /// Open or create a SQLite database jailed inside the instance's `VirtualFs` with WAL enabled.
    pub fn open_jailed(vfs: &Arc<dyn VirtualFs>, android_path: &str) -> ZydraResult<Self> {
        let host_path = validate_jailed_db_path(vfs.as_ref(), android_path)?;
        let conn = Connection::open(&host_path).map_err(map_sql_err)?;
        conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON;")
            .map_err(map_sql_err)?;

        Ok(Self {
            conn: Mutex::new(conn),
            android_path: Some(android_path.to_string()),
            in_memory: false,
        })
    }

    /// Open a fast in-memory SQLite database (useful for ephemeral caches and unit tests).
    pub fn open_in_memory() -> ZydraResult<Self> {
        let conn = Connection::open_in_memory().map_err(map_sql_err)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(map_sql_err)?;

        Ok(Self {
            conn: Mutex::new(conn),
            android_path: None,
            in_memory: true,
        })
    }

    pub fn android_path(&self) -> Option<&str> {
        self.android_path.as_deref()
    }

    pub fn is_in_memory(&self) -> bool {
        self.in_memory
    }

    /// Execute one or more SQL statements without returning rows.
    pub fn exec(&self, sql: &str) -> ZydraResult<()> {
        self.conn.lock().execute_batch(sql).map_err(map_sql_err)
    }

    /// Execute a single parameterized DML statement and return the number of modified rows.
    pub fn execute(&self, sql: &str, params: &[SqlValue]) -> ZydraResult<usize> {
        self.conn
            .lock()
            .execute(sql, params_from_iter(params.iter()))
            .map_err(map_sql_err)
    }

    /// Execute a parameterized `SELECT` query and return column names and typed rows.
    pub fn query_rows(&self, sql: &str, params: &[SqlValue]) -> ZydraResult<SqlQueryResult> {
        let conn = self.conn.lock();
        run_query(&conn, sql, params)
    }

    /// Explicitly start an immediate transaction (`BEGIN IMMEDIATE`).
    pub fn begin_transaction(&self) -> ZydraResult<()> {
        self.exec("BEGIN IMMEDIATE;")
    }

    /// Commit an active transaction.
    pub fn commit(&self) -> ZydraResult<()> {
        self.exec("COMMIT;")
    }

    /// Roll back an active transaction.
    pub fn rollback(&self) -> ZydraResult<()> {
        self.exec("ROLLBACK;")
    }

    /// Run `f` inside an atomic SQLite transaction, committing on `Ok` and rolling back on `Err`.
    pub fn with_transaction<T>(
        &self,
        f: impl FnOnce(&SqliteTx<'_>) -> ZydraResult<T>,
    ) -> ZydraResult<T> {
        let conn = self.conn.lock();
        conn.execute_batch("BEGIN IMMEDIATE;").map_err(map_sql_err)?;
        let tx = SqliteTx { conn: &conn };
        match f(&tx) {
            Ok(val) => {
                conn.execute_batch("COMMIT;").map_err(map_sql_err)?;
                Ok(val)
            }
            Err(err) => {
                let _ = conn.execute_batch("ROLLBACK;");
                Err(err)
            }
        }
    }

    /// Toggle WAL journal mode and return the active journal mode reported by SQLite.
    pub fn set_wal_mode(&self, enabled: bool) -> ZydraResult<String> {
        let mode = if enabled { "WAL" } else { "DELETE" };
        let conn = self.conn.lock();
        conn.query_row(&format!("PRAGMA journal_mode = {mode};"), [], |row| {
            row.get::<_, String>(0)
        })
        .map_err(map_sql_err)
    }

    /// Query the current `PRAGMA journal_mode`.
    pub fn journal_mode(&self) -> ZydraResult<String> {
        self.conn
            .lock()
            .query_row("PRAGMA journal_mode;", [], |row| row.get::<_, String>(0))
            .map_err(map_sql_err)
    }

    /// Return the SQLite `last_insert_rowid()`.
    pub fn last_insert_rowid(&self) -> i64 {
        self.conn.lock().last_insert_rowid()
    }
}
