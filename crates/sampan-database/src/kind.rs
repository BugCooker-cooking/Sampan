//! What is different from one database to the next: addresses, drivers, names
//! in quotes, and how to ask for one page of rows.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A database, as its JDBC address names it. Those that speak the protocol of
/// another one, such as TiDB, count as that one.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename = "DatabaseKind")]
pub enum Kind {
    Mysql,
    Mariadb,
    Postgres,
    Oracle,
    SqlServer,
    Sqlite,
    H2,
    Dameng,
    Kingbase,
    OpenGauss,
    OceanBase,
    ClickHouse,
    Db2,
    Hsqldb,
    Derby,
    #[default]
    Other,
}

/// An artifact in Maven's central repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Artifact {
    pub group: &'static str,
    pub name: &'static str,
    pub version: &'static str,
}

struct Facts {
    name: &'static str,
    /// What follows `jdbc:`.
    schemes: &'static [&'static str],
    driver: &'static str,
    port: Option<u16>,
    /// Where drivers for it come from, the usual one first.
    artifacts: &'static [(&'static str, &'static str)],
    /// The version to download if there is none anywhere. It needs no other jar.
    version: Option<&'static str>,
}

/// In the order in which a choice of them is offered.
pub const ALL: [Kind; 15] = [
    Kind::Mysql,
    Kind::Postgres,
    Kind::Oracle,
    Kind::SqlServer,
    Kind::Dameng,
    Kind::Kingbase,
    Kind::OpenGauss,
    Kind::OceanBase,
    Kind::Mariadb,
    Kind::Sqlite,
    Kind::H2,
    Kind::ClickHouse,
    Kind::Db2,
    Kind::Hsqldb,
    Kind::Derby,
];

impl Kind {
    fn facts(self) -> Facts {
        match self {
            Kind::Mysql => Facts {
                name: "MySQL",
                schemes: &["mysql:", "mysql+srv:"],
                driver: "com.mysql.cj.jdbc.Driver",
                port: Some(3306),
                artifacts: &[
                    ("com.mysql", "mysql-connector-j"),
                    ("mysql", "mysql-connector-java"),
                ],
                version: Some("8.0.33"),
            },
            Kind::Mariadb => Facts {
                name: "MariaDB",
                schemes: &["mariadb:"],
                driver: "org.mariadb.jdbc.Driver",
                port: Some(3306),
                artifacts: &[("org.mariadb.jdbc", "mariadb-java-client")],
                version: Some("2.7.12"),
            },
            Kind::Postgres => Facts {
                name: "PostgreSQL",
                schemes: &["postgresql:"],
                driver: "org.postgresql.Driver",
                port: Some(5432),
                artifacts: &[("org.postgresql", "postgresql")],
                version: Some("42.7.4"),
            },
            Kind::Oracle => Facts {
                name: "Oracle",
                schemes: &["oracle:"],
                driver: "oracle.jdbc.OracleDriver",
                port: Some(1521),
                artifacts: &[
                    ("com.oracle.database.jdbc", "ojdbc8"),
                    ("com.oracle.database.jdbc", "ojdbc11"),
                    ("com.oracle.database.jdbc", "ojdbc10"),
                    ("com.oracle.ojdbc", "ojdbc8"),
                    ("com.oracle", "ojdbc8"),
                    ("com.oracle", "ojdbc6"),
                ],
                version: Some("21.9.0.0"),
            },
            Kind::SqlServer => Facts {
                name: "SQL Server",
                schemes: &["sqlserver:", "jtds:sqlserver:"],
                driver: "com.microsoft.sqlserver.jdbc.SQLServerDriver",
                port: Some(1433),
                artifacts: &[("com.microsoft.sqlserver", "mssql-jdbc")],
                version: Some("12.6.1.jre8"),
            },
            Kind::Sqlite => Facts {
                name: "SQLite",
                schemes: &["sqlite:"],
                driver: "org.sqlite.JDBC",
                port: None,
                artifacts: &[("org.xerial", "sqlite-jdbc")],
                version: Some("3.51.1.0"),
            },
            Kind::H2 => Facts {
                name: "H2",
                schemes: &["h2:"],
                driver: "org.h2.Driver",
                port: None,
                artifacts: &[("com.h2database", "h2")],
                version: None,
            },
            Kind::Dameng => Facts {
                name: "达梦",
                schemes: &["dm:"],
                driver: "dm.jdbc.driver.DmDriver",
                port: Some(5236),
                artifacts: &[
                    ("com.dameng", "DmJdbcDriver18"),
                    ("com.dameng", "DmJdbcDriver8"),
                    ("com.dameng", "DmJdbcDriver11"),
                    ("com.dameng", "DmJdbcDriver17"),
                ],
                version: Some("8.1.3.62"),
            },
            Kind::Kingbase => Facts {
                name: "人大金仓",
                schemes: &["kingbase8:", "kingbase:"],
                driver: "com.kingbase8.Driver",
                port: Some(54321),
                artifacts: &[("cn.com.kingbase", "kingbase8")],
                version: Some("8.6.0"),
            },
            Kind::OpenGauss => Facts {
                name: "openGauss",
                schemes: &["opengauss:"],
                driver: "org.opengauss.Driver",
                port: Some(5432),
                artifacts: &[("org.opengauss", "opengauss-jdbc")],
                version: Some("5.0.0"),
            },
            Kind::OceanBase => Facts {
                name: "OceanBase",
                schemes: &["oceanbase:"],
                driver: "com.oceanbase.jdbc.Driver",
                port: Some(2881),
                artifacts: &[("com.oceanbase", "oceanbase-client")],
                version: Some("2.4.9"),
            },
            Kind::ClickHouse => Facts {
                name: "ClickHouse",
                schemes: &["clickhouse:", "ch:"],
                driver: "com.clickhouse.jdbc.ClickHouseDriver",
                port: Some(8123),
                artifacts: &[("com.clickhouse", "clickhouse-jdbc")],
                version: None,
            },
            Kind::Db2 => Facts {
                name: "Db2",
                schemes: &["db2:"],
                driver: "com.ibm.db2.jcc.DB2Driver",
                port: Some(50000),
                artifacts: &[("com.ibm.db2", "jcc")],
                version: None,
            },
            Kind::Hsqldb => Facts {
                name: "HSQLDB",
                schemes: &["hsqldb:"],
                driver: "org.hsqldb.jdbc.JDBCDriver",
                port: None,
                artifacts: &[("org.hsqldb", "hsqldb")],
                version: None,
            },
            Kind::Derby => Facts {
                name: "Derby",
                schemes: &["derby:"],
                driver: "org.apache.derby.jdbc.ClientDriver",
                port: Some(1527),
                artifacts: &[("org.apache.derby", "derbyclient"), ("org.apache.derby", "derby")],
                version: None,
            },
            Kind::Other => Facts {
                name: "JDBC",
                schemes: &[],
                driver: "",
                port: None,
                artifacts: &[],
                version: None,
            },
        }
    }

    /// As its makers write it.
    pub fn name(self) -> &'static str {
        self.facts().name
    }

    /// The class of the usual driver.
    pub fn driver(self) -> &'static str {
        self.facts().driver
    }

    pub fn port(self) -> Option<u16> {
        self.facts().port
    }

    /// The group and name of artifacts with a driver for it.
    pub fn artifacts(self) -> &'static [(&'static str, &'static str)] {
        self.facts().artifacts
    }

    /// What to download if there is no driver anywhere.
    pub fn download(self) -> Option<Artifact> {
        let Facts {
            artifacts, version, ..
        } = self.facts();
        let &(group, name) = artifacts.first()?;
        Some(Artifact {
            group,
            name,
            version: version?,
        })
    }

    /// The kind an address such as `jdbc:mysql://…` is for.
    pub fn of(url: &str) -> Self {
        let Some(rest) = plain(url).get(5..).map(str::to_lowercase) else {
            return Kind::Other;
        };
        let is_meant = |k: &Kind| k.facts().schemes.iter().any(|s| rest.starts_with(s));
        ALL.into_iter().find(is_meant).unwrap_or_default()
    }

    /// MySQL and what behaves like it.
    pub fn is_mysql(self) -> bool {
        matches!(self, Kind::Mysql | Kind::Mariadb | Kind::OceanBase)
    }

    /// PostgreSQL and what has grown out of it.
    pub fn is_postgres(self) -> bool {
        matches!(self, Kind::Postgres | Kind::Kingbase | Kind::OpenGauss)
    }

    /// Oracle and what is made to replace it.
    pub fn is_oracle(self) -> bool {
        matches!(self, Kind::Oracle | Kind::Dameng)
    }

    /// Whether the program is the database, and a file or the memory has the data.
    pub fn is_embedded(self) -> bool {
        matches!(self, Kind::Sqlite | Kind::H2 | Kind::Hsqldb | Kind::Derby)
    }

    /// MySQL calls catalog what others call schema. JDBC tells them apart.
    pub fn uses_catalogs(self) -> bool {
        self.is_mysql()
    }

    /// The schemas that belong to the database itself.
    pub fn is_system_schema(self, name: &str) -> bool {
        let lower = name.to_lowercase();
        let one_of = |names: &[&str]| names.contains(&lower.as_str());
        match self {
            k if k.is_mysql() => one_of(&[
                "information_schema",
                "performance_schema",
                "mysql",
                "sys",
                "oceanbase",
                "__recyclebin",
                "__public",
            ]),
            k if k.is_postgres() => {
                lower.starts_with("pg_")
                    || lower.starts_with("sys_")
                    || one_of(&[
                        "information_schema",
                        "sys",
                        "dbms_sql",
                        "xlog_record_read",
                        "anon",
                        "sysaudit",
                        "src_restrict",
                        "sysmac",
                        "cstore",
                        "blockchain",
                        "snapshot",
                        "sqladvisor",
                        "dbe_perf",
                        "dbe_pldebugger",
                        "dbe_pldeveloper",
                        "dbe_sql_util",
                        "pkg_service",
                    ])
            }
            Kind::Oracle => one_of(&[
                "sys",
                "system",
                "outln",
                "xdb",
                "ctxsys",
                "mdsys",
                "ordsys",
                "orddata",
                "ordplugins",
                "olapsys",
                "wmsys",
                "exfsys",
                "dbsnmp",
                "appqossys",
                "anonymous",
                "lbacsys",
                "dvsys",
                "dvf",
                "gsmadmin_internal",
                "gsmcatuser",
                "gsmuser",
                "gsmrootuser",
                "audsys",
                "ojvmsys",
                "sysbackup",
                "sysdg",
                "syskm",
                "sysrac",
                "sys$umf",
                "dbsfwuser",
                "remote_scheduler_agent",
                "si_informtn_schema",
                "xs$null",
                "ggsys",
                "dip",
                "mddata",
                "oracle_ocm",
                "pdbadmin",
            ]),
            Kind::Dameng => one_of(&[
                "sys", "sysaudit", "syssso", "ctisys", "sysdbo", "sysjob", "sysgeo",
            ]),
            Kind::SqlServer => one_of(&["sys", "information_schema", "guest"]) || lower.starts_with("db_"),
            Kind::H2 | Kind::Hsqldb => one_of(&[
                "information_schema",
                "system_lobs",
                "sys",
                "sys_catalog",
                "pg_catalog",
            ]),
            Kind::ClickHouse => one_of(&["information_schema", "system"]),
            Kind::Db2 => lower.starts_with("sys") || one_of(&["nullid", "sqlj", "errorschema"]),
            Kind::Derby => lower.starts_with("sys") || one_of(&["nullid", "sqlj"]),
            _ => false,
        }
    }

    /// A name in quotes.
    pub fn quoted(self, name: &str) -> String {
        match self {
            k if k.is_mysql() || k == Kind::ClickHouse => format!("`{}`", name.replace('`', "``")),
            Kind::SqlServer => format!("[{}]", name.replace(']', "]]")),
            _ => format!("\"{}\"", name.replace('"', "\"\"")),
        }
    }

    /// A name, in quotes only if it needs them.
    pub fn name_of(self, name: &str) -> String {
        if self.is_plain(name) {
            name.to_owned()
        } else {
            self.quoted(name)
        }
    }

    /// A name as one would type it in small letters. Where names without quotes
    /// become large anyway, `T_USER` can be written as `t_user`.
    pub fn small_name_of(self, name: &str) -> String {
        if self.folds_up() && self.is_plain(name) {
            name.to_lowercase()
        } else {
            self.name_of(name)
        }
    }

    /// Whether names without quotes are made of large letters.
    fn folds_up(self) -> bool {
        matches!(
            self,
            Kind::Oracle | Kind::Dameng | Kind::H2 | Kind::Hsqldb | Kind::Derby | Kind::Db2
        )
    }

    /// Whether a name means itself without quotes.
    fn is_plain(self, name: &str) -> bool {
        let mut chars = name.chars();
        let starts_well = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        // Without quotes, some make all letters small and others all large.
        let folds_well = match self {
            k if k.is_postgres() => !name.contains(|c: char| c.is_ascii_uppercase()),
            k if k.folds_up() => !name.contains(|c: char| c.is_ascii_lowercase()),
            _ => true,
        };
        starts_well
            && folds_well
            && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && !crate::words::is_reserved(self, name)
    }

    /// `schema.table`, with the quotes that are needed.
    pub fn path(self, schema: &str, table: &str) -> String {
        if schema.is_empty() {
            self.name_of(table)
        } else {
            format!("{}.{}", self.name_of(schema), self.name_of(table))
        }
    }

    /// What makes names without a schema mean the ones in this one, if a
    /// connection can be told so.
    pub fn enter(self, schema: &str) -> Option<String> {
        if schema.is_empty() {
            return None;
        }
        let name = self.quoted(schema);
        match self {
            k if k.is_mysql() || k == Kind::ClickHouse => Some(format!("USE {name}")),
            // What everybody shares, extensions above all, stays within reach.
            k if k.is_postgres() && schema == "public" => Some("SET search_path TO public".to_owned()),
            k if k.is_postgres() => Some(format!("SET search_path TO {name}, public")),
            Kind::Oracle => Some(format!("ALTER SESSION SET CURRENT_SCHEMA = {name}")),
            Kind::Dameng | Kind::H2 | Kind::Hsqldb | Kind::Derby => Some(format!("SET SCHEMA {name}")),
            Kind::Db2 => Some(format!("SET CURRENT SCHEMA {name}")),
            _ => None,
        }
    }

    /// One page of what a query returns. The query has no limit of its own.
    /// There can be one column more at the end, see [`Kind::counts_rows`].
    pub fn page(self, query: &str, has_order: bool, limit: u32, offset: u64) -> String {
        match self {
            // Before version 12 there is no other way than to count.
            Kind::Oracle if offset == 0 => format!("SELECT * FROM (\n{query}\n) WHERE ROWNUM <= {limit}"),
            Kind::Oracle => format!(
                "SELECT * FROM (SELECT T__.*, ROWNUM AS {ROW_NUMBER} FROM (\n{query}\n) T__ WHERE ROWNUM <= {}) WHERE {ROW_NUMBER} > {offset}",
                offset + u64::from(limit)
            ),
            Kind::SqlServer | Kind::Derby | Kind::Db2 => {
                let order = if has_order || self != Kind::SqlServer {
                    ""
                } else {
                    " ORDER BY (SELECT NULL)"
                };
                format!("{query}{order} OFFSET {offset} ROWS FETCH NEXT {limit} ROWS ONLY")
            }
            _ if offset == 0 => format!("{query} LIMIT {limit}"),
            _ => format!("{query} LIMIT {limit} OFFSET {offset}"),
        }
    }

    /// Whether [`Kind::page`] has added a column that counts the rows.
    pub fn counts_rows(self, offset: u64) -> bool {
        self == Kind::Oracle && offset > 0
    }

    /// What has to be in front of a statement to see how it would be done.
    pub fn explain(self) -> Option<&'static str> {
        match self {
            Kind::Sqlite => Some("EXPLAIN QUERY PLAN "),
            // Their plans are stored somewhere, or need another mode.
            Kind::Oracle | Kind::SqlServer | Kind::Db2 | Kind::Derby | Kind::Other => None,
            Kind::Hsqldb => Some("EXPLAIN PLAN FOR "),
            _ => Some("EXPLAIN "),
        }
    }

    /// What makes a driver hand over many rows bit by bit instead of keeping
    /// all of them in memory: a fetch size, and whether it takes a transaction.
    pub fn streaming(self) -> (i32, bool) {
        match self {
            Kind::Mysql | Kind::OceanBase => (i32::MIN, false),
            k if k.is_postgres() => (1000, true),
            _ => (1000, false),
        }
    }

    /// The same for rows of which only the first are wanted. Most drivers read
    /// them in small portions anyway. MySQL's would keep all of them in memory,
    /// with every picture in them.
    pub fn first_rows(self) -> i32 {
        match self.streaming() {
            (i32::MIN, _) => i32::MIN,
            _ => 0,
        }
    }

    /// What the driver needs to know to be a good source for an IDE. The address
    /// has the last word, so nothing that is set there is repeated here.
    pub fn properties(self, url: &str) -> Vec<(&'static str, &'static str)> {
        let all: &[(&str, &str)] = match self {
            Kind::Mysql => &[
                ("useInformationSchema", "true"),
                // `TINYINT(1)` is a number to whoever looks at a table.
                ("tinyInt1isBit", "false"),
                ("yearIsDateType", "false"),
                ("connectTimeout", "10000"),
            ],
            Kind::Mariadb | Kind::OceanBase => &[
                ("tinyInt1isBit", "false"),
                ("yearIsDateType", "false"),
                ("connectTimeout", "10000"),
            ],
            Kind::Postgres => &[("ApplicationName", "Sampan"), ("connectTimeout", "10")],
            // Without this there are no comments.
            Kind::Oracle => &[
                ("remarksReporting", "true"),
                ("oracle.net.CONNECT_TIMEOUT", "10000"),
            ],
            Kind::SqlServer => &[("applicationName", "Sampan"), ("loginTimeout", "10")],
            // To read and write, but not to make a file that is not there.
            Kind::Sqlite => &[("open_mode", "2")],
            Kind::H2 | Kind::Hsqldb if !Address::parse(url).is_in_memory() => &[("ifexists", "true")],
            _ => &[],
        };
        let set = url.to_lowercase();
        all.iter()
            .filter(|(name, _)| !set.contains(&format!("{}=", name.to_lowercase())))
            .copied()
            .collect()
    }
}

/// The column that [`Kind::page`] adds to count rows.
pub const ROW_NUMBER: &str = "RN__";

/// An address without what watches the driver: P6Spy and log4jdbc. Their
/// drivers write down every statement, and that is for the program only.
pub fn plain(url: &str) -> String {
    let url = url.trim();
    let Some(rest) = strip(url, "jdbc:") else {
        return url.to_owned();
    };
    let rest = ["p6spy:", "log4jdbc:"]
        .iter()
        .find_map(|w| strip(rest, w))
        .unwrap_or(rest);
    format!("jdbc:{}", strip(rest, "jdbc:").unwrap_or(rest))
}

fn strip<'t>(text: &'t str, prefix: &str) -> Option<&'t str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &text[prefix.len()..])
}

/// Takes the name of the user and the password out of an address, as far as it
/// has them, so that it can be shown and stored.
pub fn without_login(url: &str) -> (String, Option<String>, Option<String>) {
    let url = plain(url);
    let kind = Kind::of(&url);
    if kind == Kind::Oracle {
        // `jdbc:oracle:thin:scott/tiger@//host:1521/service`
        let found = url.split_once('@').and_then(|(head, rest)| {
            let (scheme, login) = head.rsplit_once(':')?;
            let (user, password) = login.split_once('/')?;
            let user = Some(user.to_owned()).filter(|u| !u.is_empty());
            Some((format!("{scheme}:@{rest}"), user, Some(password.to_owned())))
        });
        return found.unwrap_or((url, None, None));
    }
    let Some(start) = url.find(['?', ';']) else {
        return (url, None, None);
    };
    let (head, options) = url.split_at(start);
    let is_query = options.starts_with('?');
    let (mut user, mut password) = (None, None);
    let separator = if is_query { '&' } else { ';' };
    let rest: Vec<&str> = options[1..]
        .split(separator)
        .filter(|option| {
            let Some((name, value)) = option.split_once('=') else {
                return true;
            };
            let value = || {
                if is_query {
                    percent_decoded(value)
                } else {
                    value.to_owned()
                }
            };
            match name.trim().to_lowercase().as_str() {
                "user" | "username" => user = Some(value()),
                "password" => password = Some(value()),
                _ => return true,
            }
            false
        })
        .collect();
    if user.is_none() && password.is_none() {
        return (url, None, None);
    }
    let rest = rest.join(&separator.to_string());
    let lead = if rest.is_empty() { "" } else { &options[..1] };
    (format!("{head}{lead}{rest}"), user, password)
}

/// `%40` is `@` in the options of an address.
fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let code = (bytes[i] == b'%')
            .then(|| text.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        out.push(code.unwrap_or(bytes[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// The parts of a JDBC address.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export, rename = "DatabaseAddress")]
pub struct Address {
    pub kind: Kind,
    /// Also several hosts with their ports, if there are several.
    pub host: String,
    pub port: Option<u16>,
    /// The name of the database, or the path of its file.
    pub database: String,
    /// What follows, with the `?` or `;` it starts with.
    pub options: String,
}

impl Address {
    /// Takes an address apart. One that is written in a way of its own, such as
    /// a description for Oracle, only has a kind.
    pub fn parse(url: &str) -> Self {
        let url = plain(url);
        let kind = Kind::of(&url);
        let whole = Address {
            kind,
            ..Address::default()
        };
        let Some(rest) = url.get(5..) else { return whole };
        match kind {
            Kind::Oracle => Self::oracle(rest).unwrap_or(whole),
            Kind::Sqlite => {
                let (path, options) = cut(&rest["sqlite:".len()..], &['?']);
                Address {
                    database: path.to_owned(),
                    options: options.to_owned(),
                    ..whole
                }
            }
            Kind::H2 | Kind::Hsqldb | Kind::Derby if !has_server(rest) => {
                let (_, path) = rest.split_once(':').unwrap_or(("", rest));
                let (path, options) = cut(path, &[';']);
                Address {
                    database: path.to_owned(),
                    options: options.to_owned(),
                    ..whole
                }
            }
            _ => Self::with_host(rest, kind).unwrap_or(whole),
        }
    }

    /// `…://host:port/database?options`, and the way SQL Server writes it.
    fn with_host(rest: &str, kind: Kind) -> Option<Self> {
        let (_, rest) = rest.split_once("//")?;
        let (authority, tail) = cut(rest, &['/', '?', ';']);
        let (database, options) = match tail.strip_prefix('/') {
            Some(tail) => cut(tail, &['?', ';']),
            None => ("", tail),
        };
        let mut address = Address {
            kind,
            database: database.to_owned(),
            options: options.to_owned(),
            ..Address::default()
        };
        address.set_authority(authority);
        // These name the database among the options.
        let key = match kind {
            Kind::SqlServer => "databaseName",
            Kind::Dameng => "schema",
            _ => return Some(address),
        };
        if address.database.is_empty()
            && let Some((name, options)) = take(&address.options, key)
        {
            address.database = name;
            address.options = options;
        }
        Some(address)
    }

    fn oracle(rest: &str) -> Option<Self> {
        let (_, rest) = rest.split_once('@')?;
        if rest.starts_with('(') || rest.is_empty() {
            return None;
        }
        let rest = rest.strip_prefix("//").unwrap_or(rest);
        let (place, options) = cut(rest, &['?']);
        let mut address = Address {
            kind: Kind::Oracle,
            options: options.to_owned(),
            ..Address::default()
        };
        // `host:port/service`, or `host:port:sid` as it was written before.
        let (authority, database) = match place.split_once('/') {
            Some(both) => both,
            None => place.rsplit_once(':').filter(|(a, _)| a.contains(':'))?,
        };
        address.database = database.to_owned();
        address.set_authority(authority);
        Some(address)
    }

    fn set_authority(&mut self, authority: &str) {
        // Some addresses have the name of the user in front.
        let authority = authority.rsplit_once('@').map_or(authority, |(_, a)| a);
        let is_single = !authority.contains(',');
        match authority.rsplit_once(':') {
            Some((host, port)) if is_single && !host.ends_with(':') => {
                self.host = host.to_owned();
                self.port = port.parse().ok();
            }
            _ => self.host = authority.to_owned(),
        }
    }

    /// Puts the parts together again.
    pub fn url(&self) -> String {
        let Address {
            kind,
            host,
            port,
            database,
            options,
        } = self;
        let host = if host.is_empty() { "localhost" } else { host };
        let at = match port.or_else(|| kind.port()) {
            Some(port) if !host.contains(',') => format!("{host}:{port}"),
            _ => host.to_owned(),
        };
        let scheme = kind.facts().schemes.first().copied().unwrap_or_default();
        match kind {
            Kind::Other => String::new(),
            Kind::Oracle => format!("jdbc:oracle:thin:@//{at}/{database}{options}"),
            Kind::SqlServer if database.is_empty() => format!("jdbc:sqlserver://{at}{options}"),
            Kind::SqlServer => format!("jdbc:sqlserver://{at};databaseName={database}{options}"),
            Kind::Dameng if database.is_empty() => format!("jdbc:dm://{at}{options}"),
            Kind::Dameng => {
                let more = options.trim_start_matches('?');
                let join = if more.is_empty() { "" } else { "&" };
                format!("jdbc:dm://{at}?schema={database}{join}{more}")
            }
            Kind::Sqlite | Kind::H2 | Kind::Hsqldb | Kind::Derby if self.host.is_empty() => {
                format!("jdbc:{scheme}{database}{options}")
            }
            Kind::H2 => format!("jdbc:h2:tcp://{at}/{database}{options}"),
            Kind::Hsqldb => format!("jdbc:hsqldb:hsql://{at}/{database}{options}"),
            _ => format!("jdbc:{scheme}//{at}/{database}{options}"),
        }
    }

    /// Whether the data only exist in the memory of one program.
    pub fn is_in_memory(&self) -> bool {
        let path = self.database.to_lowercase();
        match self.kind {
            Kind::H2 | Kind::Hsqldb => self.host.is_empty() && path.starts_with("mem:"),
            Kind::Derby => path.starts_with("memory:"),
            Kind::Sqlite => path.is_empty() || path.contains(":memory:"),
            _ => false,
        }
    }

    /// Where it is, in short: `localhost:3306`, or a file.
    pub fn place(&self) -> String {
        match self.port {
            Some(port) if !self.host.is_empty() => format!("{}:{port}", self.host),
            _ if self.host.is_empty() => self.database.clone(),
            _ => self.host.clone(),
        }
    }
}

/// Whether an address of H2, HSQLDB or Derby leads to a server and not to a file.
fn has_server(rest: &str) -> bool {
    let rest = rest.to_lowercase();
    ["h2:tcp:", "h2:ssl:", "hsqldb:hsql", "hsqldb:http", "derby://"]
        .iter()
        .any(|s| rest.starts_with(s))
}

/// What comes before the first of these characters, and the rest from there on.
fn cut<'t>(text: &'t str, ends: &[char]) -> (&'t str, &'t str) {
    text.split_at(text.find(ends).unwrap_or(text.len()))
}

/// Takes an option such as `;databaseName=shop` out of a list of them.
fn take(options: &str, key: &str) -> Option<(String, String)> {
    let separator = if options.starts_with(';') { ';' } else { '&' };
    let lead = options.get(..1)?;
    let mut value = None;
    let rest: Vec<&str> = options[1..]
        .split(separator)
        .filter(|option| {
            let Some((name, text)) = option.split_once('=') else {
                return !option.is_empty();
            };
            let is_it = name.trim().eq_ignore_ascii_case(key)
                || key == "databaseName" && name.trim().eq_ignore_ascii_case("database");
            if is_it {
                value = Some(text.trim().to_owned());
            }
            !is_it
        })
        .collect();
    let rest = rest.join(&separator.to_string());
    let rest = if rest.is_empty() {
        rest
    } else {
        format!("{lead}{rest}")
    };
    Some((value?, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_come_apart_and_together_again() {
        let parts = |url: &str| {
            let a = Address::parse(url);
            assert_eq!(a.url(), plain(url), "{a:?}");
            (a.kind, a.host, a.port, a.database, a.options)
        };
        let is = |kind, host: &str, port, database: &str, options: &str| {
            (
                kind,
                host.to_owned(),
                port,
                database.to_owned(),
                options.to_owned(),
            )
        };
        assert_eq!(
            parts("jdbc:mysql://localhost:3306/shop?useSSL=false&a=b"),
            is(Kind::Mysql, "localhost", Some(3306), "shop", "?useSSL=false&a=b")
        );
        assert_eq!(
            parts("jdbc:p6spy:mysql://db:3307/shop").1,
            "db",
            "what watches the driver is left out"
        );
        assert_eq!(
            parts("jdbc:postgresql://10.0.0.8:5432/erp?currentSchema=app").3,
            "erp"
        );
        assert_eq!(
            parts("jdbc:sqlserver://h:1433;databaseName=erp;encrypt=false"),
            is(Kind::SqlServer, "h", Some(1433), "erp", ";encrypt=false")
        );
        assert_eq!(
            parts("jdbc:dm://h:5236?schema=APP&clobAsString=1"),
            is(Kind::Dameng, "h", Some(5236), "APP", "?clobAsString=1")
        );
        assert_eq!(
            parts("jdbc:oracle:thin:@//h:1521/orcl"),
            is(Kind::Oracle, "h", Some(1521), "orcl", "")
        );
        assert_eq!(
            parts("jdbc:sqlite:data/shop.db"),
            is(Kind::Sqlite, "", None, "data/shop.db", "")
        );
        assert_eq!(
            parts("jdbc:h2:file:./data/shop;MODE=MySQL"),
            is(Kind::H2, "", None, "file:./data/shop", ";MODE=MySQL")
        );
        assert_eq!(parts("jdbc:h2:tcp://localhost:9092/~/test").3, "~/test");
        assert_eq!(parts("jdbc:mysql://a:3306,b:3306/shop").1, "a:3306,b:3306");
        assert_eq!(parts("jdbc:kingbase8://h:54321/test").0, Kind::Kingbase);
    }

    #[test]
    fn other_ways_to_write_an_address_are_understood() {
        let old = Address::parse("jdbc:oracle:thin:@h:1521:orcl");
        assert_eq!((old.port, old.database.as_str()), (Some(1521), "orcl"));
        let long = Address::parse("jdbc:oracle:thin:@(DESCRIPTION=(ADDRESS=(HOST=a)))");
        assert_eq!((long.kind, long.host.as_str()), (Kind::Oracle, ""));
        let port = Address::parse("jdbc:mysql://h/shop");
        assert_eq!((port.port, port.place()), (None, "h".to_owned()));
        assert_eq!(
            Address::parse("jdbc:dm://h:5236/APP?x=1").url(),
            "jdbc:dm://h:5236?schema=APP&x=1"
        );
        assert_eq!(Kind::of("jdbc:taos://h/x"), Kind::Other);
        assert_eq!(Kind::of("JDBC:MySQL://h/x"), Kind::Mysql);
        assert!(Address::parse("jdbc:h2:mem:shop;DB_CLOSE_DELAY=-1").is_in_memory());
        assert!(!Address::parse("jdbc:h2:./shop").is_in_memory());
        assert!(Address::parse("jdbc:sqlite::memory:").is_in_memory());
    }

    #[test]
    fn logins_are_taken_out_of_addresses() {
        let parts = |url: &str| {
            let (url, user, password) = without_login(url);
            (url, user.unwrap_or("-".into()), password.unwrap_or("-".into()))
        };
        let is =
            |url: &str, user: &str, password: &str| (url.to_owned(), user.to_owned(), password.to_owned());
        assert_eq!(
            parts("jdbc:mysql://h/shop?useSSL=false&user=root&password=a%40b&x=1"),
            is("jdbc:mysql://h/shop?useSSL=false&x=1", "root", "a@b")
        );
        assert_eq!(
            parts("jdbc:postgresql://h/shop?user=app"),
            is("jdbc:postgresql://h/shop", "app", "-")
        );
        assert_eq!(
            parts("jdbc:sqlserver://h:1433;databaseName=erp;user=sa;password=x%40;encrypt=false"),
            is(
                "jdbc:sqlserver://h:1433;databaseName=erp;encrypt=false",
                "sa",
                "x%40"
            )
        );
        assert_eq!(
            parts("jdbc:oracle:thin:scott/tiger@//h:1521/orcl"),
            is("jdbc:oracle:thin:@//h:1521/orcl", "scott", "tiger")
        );
        assert_eq!(
            parts("jdbc:oracle:thin:@h:1521:orcl"),
            is("jdbc:oracle:thin:@h:1521:orcl", "-", "-")
        );
        assert_eq!(
            parts("jdbc:mysql://h/shop?useSSL=false"),
            is("jdbc:mysql://h/shop?useSSL=false", "-", "-")
        );
    }

    #[test]
    fn names_get_quotes_where_they_need_them() {
        assert_eq!(Kind::Mysql.path("shop", "order"), "shop.`order`");
        assert_eq!(Kind::Mysql.name_of("t_order"), "t_order");
        assert_eq!(Kind::Postgres.name_of("createdAt"), "\"createdAt\"");
        assert_eq!(Kind::Oracle.name_of("USERS"), "USERS");
        assert_eq!(Kind::Oracle.name_of("users"), "\"users\"");
        assert_eq!(Kind::SqlServer.name_of("a b"), "[a b]");
        assert_eq!(Kind::Mysql.name_of("用户"), "`用户`");
        assert_eq!(Kind::Sqlite.path("", "2nd"), "\"2nd\"");
    }

    #[test]
    fn pages_are_asked_for_in_the_way_of_each_database() {
        let page = |kind: Kind, offset| kind.page("SELECT * FROM t", false, 10, offset);
        assert_eq!(page(Kind::Mysql, 0), "SELECT * FROM t LIMIT 10");
        assert_eq!(page(Kind::Postgres, 20), "SELECT * FROM t LIMIT 10 OFFSET 20");
        assert!(
            page(Kind::SqlServer, 0)
                .ends_with("ORDER BY (SELECT NULL) OFFSET 0 ROWS FETCH NEXT 10 ROWS ONLY")
        );
        assert!(page(Kind::Oracle, 0).ends_with("WHERE ROWNUM <= 10"));
        assert!(page(Kind::Oracle, 20).contains("ROWNUM <= 30"));
        assert!(Kind::Oracle.counts_rows(20) && !Kind::Oracle.counts_rows(0));
    }

    #[test]
    fn the_address_has_the_last_word_on_options() {
        let names = |url: &str| -> Vec<&str> {
            Kind::of(url)
                .properties(url)
                .into_iter()
                .map(|(name, _)| name)
                .collect()
        };
        assert!(names("jdbc:mysql://h/x").contains(&"tinyInt1isBit"));
        assert!(!names("jdbc:mysql://h/x?tinyint1isBit=true").contains(&"tinyInt1isBit"));
    }

    #[test]
    fn every_kind_can_be_told_from_its_address() {
        for kind in ALL {
            let url = Address {
                kind,
                host: "h".to_owned(),
                database: "x".to_owned(),
                ..Address::default()
            }
            .url();
            assert_eq!(Kind::of(&url), kind, "{url}");
            assert!(kind.download().is_none_or(|a| !a.version.is_empty()));
        }
    }
}
