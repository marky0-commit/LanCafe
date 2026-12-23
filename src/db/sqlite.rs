use crate::error::{AppError, AppResult};
use libsqlite3_sys as ffi;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int, c_void};
use std::path::Path;
use std::ptr;

#[derive(Debug, Clone)]
pub enum SqlParam {
    Null,
    Int(i64),
    Text(String),
}

impl From<i64> for SqlParam {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}

impl From<i32> for SqlParam {
    fn from(v: i32) -> Self {
        Self::Int(v as i64)
    }
}

impl From<u32> for SqlParam {
    fn from(v: u32) -> Self {
        Self::Int(v as i64)
    }
}

impl From<bool> for SqlParam {
    fn from(v: bool) -> Self {
        Self::Int(if v { 1 } else { 0 })
    }
}

impl From<String> for SqlParam {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}

impl From<&str> for SqlParam {
    fn from(v: &str) -> Self {
        Self::Text(v.to_string())
    }
}

impl<T: Into<SqlParam>> From<Option<T>> for SqlParam {
    fn from(v: Option<T>) -> Self {
        match v {
            Some(inner) => inner.into(),
            None => Self::Null,
        }
    }
}

#[derive(Debug, Clone)]
pub enum SqlVal {
    Null,
    Int(i64),
    Text(String),
}

#[derive(Debug, Clone)]
pub struct RowData {
    cols: Vec<SqlVal>,
}

impl RowData {
    pub fn get_i64(&self, idx: usize) -> i64 {
        match self.cols.get(idx) {
            Some(SqlVal::Int(v)) => *v,
            Some(SqlVal::Text(s)) => s.parse().unwrap_or(0),
            _ => 0,
        }
    }

    pub fn get_opt_i64(&self, idx: usize) -> Option<i64> {
        match self.cols.get(idx) {
            Some(SqlVal::Int(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn get_bool(&self, idx: usize) -> bool {
        self.get_i64(idx) != 0
    }

    pub fn get_string(&self, idx: usize) -> String {
        match self.cols.get(idx) {
            Some(SqlVal::Text(s)) => s.clone(),
            Some(SqlVal::Int(v)) => v.to_string(),
            _ => String::new(),
        }
    }

    pub fn get_opt_string(&self, idx: usize) -> Option<String> {
        match self.cols.get(idx) {
            Some(SqlVal::Text(s)) => Some(s.clone()),
            _ => None,
        }
    }
}

pub struct SqliteConn {
    raw: *mut ffi::sqlite3,
}

unsafe impl Send for SqliteConn {}

impl SqliteConn {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let path_str = path.to_string_lossy();
        let c_path = CString::new(path_str.as_ref())
            .map_err(|_| AppError::Db("Database path contains NUL byte".into()))?;
        let mut raw: *mut ffi::sqlite3 = ptr::null_mut();
        let flags = ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_FULLMUTEX;
        let rc = unsafe { ffi::sqlite3_open_v2(c_path.as_ptr(), &mut raw, flags, ptr::null()) };
        if rc != ffi::SQLITE_OK {
            let msg = if raw.is_null() {
                format!("sqlite3_open_v2 failed with code {rc}")
            } else {
                let m = err_msg(raw);
                unsafe { ffi::sqlite3_close(raw) };
                m
            };
            return Err(AppError::Db(msg));
        }
        let conn = Self { raw };
        conn.apply_pragmas(true)?;
        Ok(conn)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> AppResult<Self> {
        let c_path = CString::new(":memory:").unwrap();
        let mut raw: *mut ffi::sqlite3 = ptr::null_mut();
        let flags = ffi::SQLITE_OPEN_READWRITE | ffi::SQLITE_OPEN_CREATE | ffi::SQLITE_OPEN_FULLMUTEX;
        let rc = unsafe { ffi::sqlite3_open_v2(c_path.as_ptr(), &mut raw, flags, ptr::null()) };
        if rc != ffi::SQLITE_OK {
            return Err(AppError::Db(format!("sqlite3_open_v2(:memory:) failed: {rc}")));
        }
        let conn = Self { raw };
        conn.apply_pragmas(false)?;
        Ok(conn)
    }

    fn apply_pragmas(&self, enable_wal: bool) -> AppResult<()> {
        let sql = if enable_wal {
            "PRAGMA journal_mode = WAL;\n\
             PRAGMA synchronous = NORMAL;\n\
             PRAGMA foreign_keys = ON;\n\
             PRAGMA busy_timeout = 5000;\n\
             PRAGMA temp_store = MEMORY;\n\
             PRAGMA cache_size = -8000;"
        } else {
            "PRAGMA foreign_keys = ON;\n\
             PRAGMA busy_timeout = 5000;\n\
             PRAGMA temp_store = MEMORY;"
        };
        self.execute_batch(sql)
    }

    pub fn execute_batch(&self, sql: &str) -> AppResult<()> {
        let c_sql = CString::new(sql)
            .map_err(|_| AppError::Db("SQL batch contains NUL byte".into()))?;
        let mut err_ptr: *mut c_char = ptr::null_mut();
        let rc = unsafe { ffi::sqlite3_exec(self.raw, c_sql.as_ptr(), None, ptr::null_mut(), &mut err_ptr) };
        if rc != ffi::SQLITE_OK {
            let msg = if !err_ptr.is_null() {
                let s = unsafe { CStr::from_ptr(err_ptr).to_string_lossy().into_owned() };
                unsafe { ffi::sqlite3_free(err_ptr as *mut c_void) };
                s
            } else {
                err_msg(self.raw)
            };
            return Err(AppError::Db(msg));
        }
        Ok(())
    }

    pub fn execute(&self, sql: &str, params: &[SqlParam]) -> AppResult<usize> {
        let stmt = self.prepare(sql)?;
        bind_params(stmt, params, self.raw)?;
        let rc = unsafe { ffi::sqlite3_step(stmt) };
        let changes = unsafe { ffi::sqlite3_changes(self.raw) };
        unsafe { ffi::sqlite3_finalize(stmt) };
        if rc != ffi::SQLITE_DONE && rc != ffi::SQLITE_ROW {
            return Err(AppError::Db(err_msg(self.raw)));
        }
        Ok(changes.max(0) as usize)
    }

    pub fn last_insert_rowid(&self) -> i64 {
        unsafe { ffi::sqlite3_last_insert_rowid(self.raw) }
    }

    pub fn query_all<T, F>(&self, sql: &str, params: &[SqlParam], mut f: F) -> AppResult<Vec<T>>
    where
        F: FnMut(&RowData) -> T,
    {
        let stmt = self.prepare(sql)?;
        if let Err(e) = bind_params(stmt, params, self.raw) {
            unsafe { ffi::sqlite3_finalize(stmt) };
            return Err(e);
        }
        let col_count = unsafe { ffi::sqlite3_column_count(stmt) } as usize;
        let mut out = Vec::new();
        loop {
            let rc = unsafe { ffi::sqlite3_step(stmt) };
            if rc == ffi::SQLITE_ROW {
                let mut cols = Vec::with_capacity(col_count);
                for i in 0..col_count {
                    let c_idx = i as c_int;
                    let ty = unsafe { ffi::sqlite3_column_type(stmt, c_idx) };
                    let val = match ty {
                        ffi::SQLITE_INTEGER => {
                            SqlVal::Int(unsafe { ffi::sqlite3_column_int64(stmt, c_idx) })
                        }
                        ffi::SQLITE_NULL => SqlVal::Null,
                        _ => {
                            let ptr = unsafe { ffi::sqlite3_column_text(stmt, c_idx) };
                            let len = unsafe { ffi::sqlite3_column_bytes(stmt, c_idx) } as usize;
                            if ptr.is_null() {
                                SqlVal::Text(String::new())
                            } else {
                                let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
                                SqlVal::Text(String::from_utf8_lossy(slice).into_owned())
                            }
                        }
                    };
                    cols.push(val);
                }
                out.push(f(&RowData { cols }));
            } else if rc == ffi::SQLITE_DONE {
                break;
            } else {
                let msg = err_msg(self.raw);
                unsafe { ffi::sqlite3_finalize(stmt) };
                return Err(AppError::Db(msg));
            }
        }
        unsafe { ffi::sqlite3_finalize(stmt) };
        Ok(out)
    }

    pub fn query_opt<T, F>(&self, sql: &str, params: &[SqlParam], f: F) -> AppResult<Option<T>>
    where
        F: FnMut(&RowData) -> T,
    {
        Ok(self.query_all(sql, params, f)?.into_iter().next())
    }

    pub fn with_tx<T, F>(&self, f: F) -> AppResult<T>
    where
        F: FnOnce(&SqliteConn) -> AppResult<T>,
    {
        self.execute_batch("BEGIN IMMEDIATE;")?;
        match f(self) {
            Ok(v) => {
                self.execute_batch("COMMIT;")?;
                Ok(v)
            }
            Err(e) => {
                let _ = self.execute_batch("ROLLBACK;");
                Err(e)
            }
        }
    }

    fn prepare(&self, sql: &str) -> AppResult<*mut ffi::sqlite3_stmt> {
        let c_sql = CString::new(sql)
            .map_err(|_| AppError::Db("SQL query contains NUL byte".into()))?;
        let mut stmt: *mut ffi::sqlite3_stmt = ptr::null_mut();
        let rc = unsafe {
            ffi::sqlite3_prepare_v2(self.raw, c_sql.as_ptr(), -1, &mut stmt, ptr::null_mut())
        };
        if rc != ffi::SQLITE_OK {
            return Err(AppError::Db(format!("Prepare failed: {} | SQL: {sql}", err_msg(self.raw))));
        }
        Ok(stmt)
    }
}

impl Drop for SqliteConn {
    fn drop(&mut self) {
        if !self.raw.is_null() {
            unsafe {
                ffi::sqlite3_close(self.raw);
            }
            self.raw = ptr::null_mut();
        }
    }
}

fn bind_params(stmt: *mut ffi::sqlite3_stmt, params: &[SqlParam], db: *mut ffi::sqlite3) -> AppResult<()> {
    for (idx, param) in params.iter().enumerate() {
        let p_idx = (idx + 1) as c_int;
        let rc = match param {
            SqlParam::Null => unsafe { ffi::sqlite3_bind_null(stmt, p_idx) },
            SqlParam::Int(v) => unsafe { ffi::sqlite3_bind_int64(stmt, p_idx, *v) },
            SqlParam::Text(s) => {
                let bytes = s.as_bytes();
                unsafe {
                    ffi::sqlite3_bind_text(
                        stmt,
                        p_idx,
                        bytes.as_ptr() as *const c_char,
                        bytes.len() as c_int,
                        ffi::SQLITE_TRANSIENT(),
                    )
                }
            }
        };
        if rc != ffi::SQLITE_OK {
            return Err(AppError::Db(err_msg(db)));
        }
    }
    Ok(())
}

fn err_msg(db: *mut ffi::sqlite3) -> String {
    unsafe {
        let p = ffi::sqlite3_errmsg(db);
        if p.is_null() {
            "unknown sqlite error".to_string()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    }
}
