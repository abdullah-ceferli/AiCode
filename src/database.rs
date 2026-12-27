//! Lazy, per-run SQL sessions. SQL parameters are always bound by the driver.
use crate::engine::runtime;
use crate::{Access, Database, Error, MAX_BYTES, MAX_ITEMS, Result, parse_json};
use mysql::{Conn, OptsBuilder, Params, Value as MyValue, prelude::Queryable};
use rusqlite::{
    Connection, OpenFlags,
    hooks::{AuthAction, AuthContext, Authorization},
    limits::Limit,
    types::{Value as LiteValue, ValueRef},
};
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::time::Duration;

enum Backend {
    Lite(Connection),
    Mysql(Conn),
}
#[derive(Default)]
pub(crate) struct State {
    db: Option<Box<Backend>>,
    count: usize,
}

fn sqlite_error(pc: usize, e: rusqlite::Error) -> Error {
    runtime(pc, "sqlite", e.to_string())
}
fn mysql_error(pc: usize, e: mysql::Error) -> Error {
    // Server messages can echo submitted data. Expose the numeric diagnostic only.
    match e {
        mysql::Error::MySqlError(e) => runtime(
            pc,
            "mysql",
            format!("MySQL server error {} ({}).", e.code, e.state),
        ),
        _ => runtime(
            pc,
            "mysql",
            "MySQL connection or statement failed. Check the account, TLS and server settings.",
        ),
    }
}

fn authorize(ctx: AuthContext<'_>) -> Authorization {
    use AuthAction::*;
    match ctx.action {
        Select
        | Read { .. }
        | CreateTable { .. }
        | CreateIndex { .. }
        | Insert { .. }
        | Update { .. }
        | Delete { .. }
        | DropTable { .. }
        | DropIndex { .. }
        | AlterTable { .. }
        | Reindex { .. }
        | Recursive => Authorization::Allow,
        Function { function_name }
            if !["load_extension", "readfile", "writefile"]
                .iter()
                .any(|v| v.eq_ignore_ascii_case(function_name)) =>
        {
            Authorization::Allow
        }
        _ => Authorization::Deny,
    }
}

fn sqlite(path: &Path, read_only: bool) -> rusqlite::Result<Connection> {
    let mut db = if read_only {
        let db = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?;
        db.execute_batch("PRAGMA query_only=ON;")?;
        db
    } else if path == Path::new(":memory:") {
        Connection::open_in_memory()?
    } else {
        Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )?
    };
    db.busy_timeout(Duration::from_secs(2))?;
    db.execute_batch(
        "PRAGMA foreign_keys=ON; PRAGMA trusted_schema=OFF; PRAGMA temp_store=MEMORY; BEGIN;",
    )?;
    for (limit, n) in [
        (Limit::SQLITE_LIMIT_ATTACHED, 0),
        (Limit::SQLITE_LIMIT_COLUMN, 128),
        (Limit::SQLITE_LIMIT_LENGTH, MAX_BYTES as i32),
        (Limit::SQLITE_LIMIT_VARIABLE_NUMBER, 256),
        (Limit::SQLITE_LIMIT_SQL_LENGTH, 65536),
        (Limit::SQLITE_LIMIT_EXPR_DEPTH, 100),
        (Limit::SQLITE_LIMIT_COMPOUND_SELECT, 32),
        (Limit::SQLITE_LIMIT_VDBE_OP, 100000),
    ] {
        db.set_limit(limit, n)?;
    }
    let mut ticks = 0;
    db.progress_handler(
        1000,
        Some(move || {
            ticks += 1;
            ticks > 10000
        }),
    )?;
    db.authorizer(Some(authorize))?;
    Ok(db)
}

fn connect_mysql(env: &str, pc: usize) -> Result<Conn> {
    let invalid = || {
        runtime(
            pc,
            "mysql_config",
            "Set the named environment variable to a JSON object with host, database, user and password.",
        )
    };
    let raw = std::env::var(env).map_err(|_| invalid())?;
    let cfg = parse_json(&raw).map_err(|_| invalid())?;
    let fields = cfg.as_object().ok_or_else(invalid)?;
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "host" | "port" | "database" | "user" | "password" | "ca" | "tls"
        )
    }) {
        return Err(invalid());
    }
    let host = cfg["host"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let port = match cfg.get("port") {
        None => 3306,
        Some(p) => p
            .as_u64()
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or_else(invalid)?,
    };
    let database = cfg["database"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let user = cfg["user"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let password = cfg["password"].as_str().ok_or_else(invalid)?;
    let local = host
        .parse::<std::net::IpAddr>()
        .is_ok_and(|ip| ip.is_loopback());
    let ca = fields
        .get("ca")
        .map(|v| v.as_str().map(PathBuf::from).ok_or_else(invalid))
        .transpose()?;
    let tls = fields
        .get("tls")
        .map(|v| v.as_bool().ok_or_else(invalid))
        .transpose()?
        .unwrap_or(!local || ca.is_some());
    if !tls && (!local || ca.is_some()) {
        return Err(invalid());
    }
    let ssl = tls.then(|| mysql::SslOpts::default().with_root_cert_path(ca));
    let timeout = Some(Duration::from_secs(5));
    let opts = OptsBuilder::new()
        .ip_or_hostname(Some(host))
        .tcp_port(port)
        .prefer_socket(false)
        .user(Some(user))
        .pass(Some(password))
        .db_name(Some(database))
        .ssl_opts(ssl)
        .tcp_connect_timeout(timeout)
        .read_timeout(timeout)
        .write_timeout(timeout)
        .max_allowed_packet(Some(2 * MAX_BYTES))
        .local_infile_handler(Some(mysql::LocalInfileHandler::new(|_, _| {
            Err(std::io::Error::other("Local imports are disabled."))
        })));
    let mut conn = Conn::new(opts).map_err(|e| mysql_error(pc, e))?;
    conn.query_drop("START TRANSACTION")
        .map_err(|e| mysql_error(pc, e))?;
    Ok(conn)
}

impl State {
    pub fn sql(
        &mut self,
        access: &Access,
        sql: &str,
        params: Value,
        rows: bool,
        pc: usize,
    ) -> Result<Value> {
        let grant = access.database.as_ref().ok_or_else(|| {
            runtime(
                pc,
                "database_disabled",
                "Choose --db-read FILE, --db FILE or --mysql ENV_NAME.",
            )
        })?;
        if !rows && matches!(grant, Database::SqliteReadOnly(_)) {
            return Err(runtime(
                pc,
                "database_read_only",
                "This SQLite connection only allows query.",
            ));
        }
        if self.count >= 256 || sql.len() > 65536 {
            return Err(runtime(
                pc,
                "sql_limit",
                "At most 256 statements per run and 64 KiB per statement.",
            ));
        }
        self.count += 1;
        let values = match params {
            Value::Array(xs) => xs,
            v => vec![v],
        };
        if values.len() > 256 || values.iter().any(|v| v.is_object() || v.is_array()) {
            return Err(runtime(
                pc,
                "sql_params",
                "Bind up to 256 scalar parameters or nulls.",
            ));
        }
        if self.db.is_none() {
            self.db = Some(Box::new(match grant {
                Database::Sqlite(path) | Database::SqliteReadOnly(path) => Backend::Lite(
                    sqlite(path, matches!(grant, Database::SqliteReadOnly(_)))
                        .map_err(|e| sqlite_error(pc, e))?,
                ),
                Database::Mysql(name) => Backend::Mysql(connect_mysql(name, pc)?),
            }));
        }
        match self.db.as_deref_mut().unwrap() {
            Backend::Lite(db) => lite_statement(db, sql, values, rows, pc),
            Backend::Mysql(db) => mysql_statement(db, sql, values, rows, pc),
        }
    }

    // On an earlier failure the connection is dropped with its transaction open.
    pub fn finish(&mut self) -> Result<()> {
        match self.db.as_deref_mut() {
            Some(Backend::Lite(db)) => {
                db.authorizer(None::<fn(AuthContext<'_>) -> Authorization>)
                    .and_then(|_| db.execute_batch("COMMIT;"))
                    .map_err(|_| {
                        Error::new("sqlite_commit", "", "SQLite could not commit this run.")
                    })?;
            }
            Some(Backend::Mysql(db)) => db.query_drop("COMMIT").map_err(|_| {
                Error::new("mysql_commit", "", "MySQL could not confirm this commit.")
            })?,
            None => {}
        }
        Ok(())
    }
}

struct Output {
    keys: Vec<String>,
    rows: Vec<Value>,
    bytes: usize,
    pc: usize,
}
impl Output {
    fn new(keys: Vec<String>, pc: usize) -> Result<Self> {
        if keys.is_empty()
            || keys.len() > 128
            || keys.iter().collect::<std::collections::BTreeSet<_>>().len() != keys.len()
        {
            return Err(runtime(
                pc,
                "sql_columns",
                "Use 1 to 128 unique column names. Alias duplicates with AS.",
            ));
        }
        Ok(Self {
            keys,
            rows: Vec::new(),
            bytes: 2,
            pc,
        })
    }
    fn push(&mut self, values: impl Iterator<Item = Result<Value>>) -> Result<()> {
        let mut row = Map::new();
        for (name, v) in self.keys.iter().zip(values) {
            row.insert(name.clone(), v?);
        }
        let v = Value::Object(row);
        self.bytes += v.to_string().len() + usize::from(!self.rows.is_empty());
        if self.bytes > MAX_BYTES
            || self.rows.len() >= 10000
            || (self.rows.len() + 1) * (self.keys.len() + 1) > MAX_ITEMS
        {
            return Err(runtime(
                self.pc,
                "sql_limit",
                "Query result too large. Select fewer columns or use LIMIT.",
            ));
        }
        self.rows.push(v);
        Ok(())
    }
}

fn params_check(expected: usize, actual: usize, pc: usize) -> Result<()> {
    if expected != actual {
        return Err(runtime(
            pc,
            "sql_params",
            format!("Expected {expected} parameters, got {actual}."),
        ));
    }
    Ok(())
}
fn mode_err(pc: usize) -> Error {
    runtime(
        pc,
        "sql_mode",
        "Use query for rows and exec for statements without rows.",
    )
}
fn number(n: f64, pc: usize) -> Result<Value> {
    if n.is_finite() {
        Ok(n.into())
    } else {
        Err(runtime(
            pc,
            "non_finite",
            "SQL returned a non-finite number.",
        ))
    }
}
fn text(bytes: &[u8], pc: usize) -> Result<Value> {
    std::str::from_utf8(bytes).map(Value::from).map_err(|_| {
        runtime(
            pc,
            "sql_type",
            "Convert binary data to text before returning it.",
        )
    })
}
fn lite_statement(
    db: &Connection,
    sql: &str,
    params: Vec<Value>,
    rows: bool,
    pc: usize,
) -> Result<Value> {
    let err = |e| sqlite_error(pc, e);
    let mut stmt = db.prepare(sql).map_err(err)?;
    params_check(stmt.parameter_count(), params.len(), pc)?;
    if rows != (stmt.column_count() != 0) || (rows && !stmt.readonly()) {
        return Err(mode_err(pc));
    }
    let params = rusqlite::params_from_iter(params.into_iter().map(|v| match v {
        Value::Null => LiteValue::Null,
        Value::Bool(b) => LiteValue::Integer(i64::from(b)),
        Value::Number(n) if n.is_i64() => LiteValue::Integer(n.as_i64().unwrap()),
        Value::Number(n) => LiteValue::Real(n.as_f64().unwrap()),
        Value::String(s) => LiteValue::Text(s),
        _ => unreachable!("checked parameters"),
    }));
    if !rows {
        stmt.execute(params).map_err(err)?;
        return Ok(Value::Null);
    }
    let mut out = Output::new(stmt.column_names().map(String::from).collect(), pc)?;
    let count = out.keys.len();
    let mut cursor = stmt.query(params).map_err(err)?;
    while let Some(row) = cursor.next().map_err(err)? {
        out.push((0..count).map(|i| match row.get_ref(i).map_err(err)? {
            ValueRef::Null => Ok(Value::Null),
            ValueRef::Integer(n) => Ok(n.into()),
            ValueRef::Real(n) => number(n, pc),
            ValueRef::Text(s) => text(s, pc),
            ValueRef::Blob(_) => Err(runtime(
                pc,
                "sql_type",
                "Convert binary data to text before returning it.",
            )),
        }))?;
    }
    Ok(Value::Array(out.rows))
}

fn mysql_statement(
    db: &mut Conn,
    sql: &str,
    params: Vec<Value>,
    rows: bool,
    pc: usize,
) -> Result<Value> {
    let err = |e| mysql_error(pc, e);
    let stmt = db.prep(sql).map_err(err)?;
    params_check(usize::from(stmt.num_params()), params.len(), pc)?;
    if rows == stmt.columns().is_empty() {
        return Err(mode_err(pc));
    }
    let values = params
        .into_iter()
        .map(|v| match v {
            Value::Null => MyValue::NULL,
            Value::Bool(b) => MyValue::Int(i64::from(b)),
            Value::Number(n) if n.is_i64() => MyValue::Int(n.as_i64().unwrap()),
            Value::Number(n) => MyValue::Double(n.as_f64().unwrap()),
            Value::String(s) => MyValue::Bytes(s.into_bytes()),
            _ => unreachable!("checked parameters"),
        })
        .collect::<Vec<_>>();
    let params = if values.is_empty() {
        Params::Empty
    } else {
        Params::Positional(values)
    };
    if !rows {
        db.exec_drop(&stmt, params).map_err(err)?;
        return Ok(Value::Null);
    }
    let mut out = Output::new(
        stmt.columns()
            .iter()
            .map(|col| col.name_str().into_owned())
            .collect(),
        pc,
    )?;
    let cursor = db.exec_iter(&stmt, params).map_err(err)?;
    for row in cursor {
        out.push(row.map_err(err)?.unwrap().into_iter().map(|v| {
            match v {
                MyValue::NULL => Ok(Value::Null),
                MyValue::Bytes(bytes) => text(&bytes, pc),
                MyValue::Int(n) => Ok(n.into()),
                MyValue::UInt(n) => i64::try_from(n)
                    .map(Value::from)
                    .map_err(|_| runtime(pc, "overflow", "SQL integer does not fit in int.")),
                MyValue::Double(n) => number(n, pc),
                MyValue::Float(n) => number(n.into(), pc),
                v @ (MyValue::Date(..) | MyValue::Time(..)) => {
                    Ok(v.as_sql(false).trim_matches('\'').into())
                }
            }
        }))?;
    }
    Ok(Value::Array(out.rows))
}
