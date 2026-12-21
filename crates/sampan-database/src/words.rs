//! The words of SQL: those that cannot be names, and those to choose from
//! while one types.

use crate::kind::Kind;
use std::collections::HashSet;
use std::sync::LazyLock;

type Words = LazyLock<HashSet<&'static str>>;

// Words that need quotes when they are the name of a table or column.

static MYSQL: Words = LazyLock::new(|| {
    "ACCESSIBLE ADD ALL ALTER ANALYZE AND AS ASC ASENSITIVE BEFORE BETWEEN BIGINT BINARY BLOB BOTH BY CALL \
     CASCADE CASE CHANGE CHAR CHARACTER CHECK COLLATE COLUMN CONDITION CONSTRAINT CONTINUE CONVERT CREATE \
     CROSS CUBE CUME_DIST CURRENT_DATE CURRENT_TIME CURRENT_TIMESTAMP CURRENT_USER CURSOR DATABASE DATABASES \
     DAY_HOUR DAY_MICROSECOND DAY_MINUTE DAY_SECOND DEC DECIMAL DECLARE DEFAULT DELAYED DELETE DENSE_RANK \
     DESC DESCRIBE DETERMINISTIC DISTINCT DISTINCTROW DIV DOUBLE DROP DUAL EACH ELSE ELSEIF EMPTY ENCLOSED \
     ESCAPED EXCEPT EXISTS EXIT EXPLAIN FALSE FETCH FIRST_VALUE FLOAT FLOAT4 FLOAT8 FOR FORCE FOREIGN FROM \
     FULLTEXT FUNCTION GENERATED GET GRANT GROUP GROUPING GROUPS HAVING HIGH_PRIORITY HOUR_MICROSECOND \
     HOUR_MINUTE HOUR_SECOND IF IGNORE IN INDEX INFILE INNER INOUT INSENSITIVE INSERT INT INT1 INT2 INT3 INT4 \
     INT8 INTEGER INTERSECT INTERVAL INTO IO_AFTER_GTIDS IO_BEFORE_GTIDS IS ITERATE JOIN JSON_TABLE KEY KEYS \
     KILL LAG LAST_VALUE LATERAL LEAD LEADING LEAVE LEFT LIKE LIMIT LINEAR LINES LOAD LOCALTIME \
     LOCALTIMESTAMP LOCK LONG LONGBLOB LONGTEXT LOOP LOW_PRIORITY MANUAL MASTER_BIND MATCH MAXVALUE \
     MEDIUMBLOB MEDIUMINT MEDIUMTEXT MIDDLEINT MINUTE_MICROSECOND MINUTE_SECOND MOD MODIFIES NATURAL NOT \
     NO_WRITE_TO_BINLOG NTH_VALUE NTILE NULL NUMERIC OF ON OPTIMIZE OPTIMIZER_COSTS OPTION OPTIONALLY OR \
     ORDER OUT OUTER OUTFILE OVER PARALLEL PARTITION PERCENT_RANK PRECISION PRIMARY PROCEDURE PURGE QUALIFY \
     RANGE RANK READ READS READ_WRITE REAL RECURSIVE REFERENCES REGEXP RELEASE RENAME REPEAT REPLACE REQUIRE \
     RESIGNAL RESTRICT RETURN REVOKE RIGHT RLIKE ROW ROWS ROW_NUMBER SCHEMA SCHEMAS SECOND_MICROSECOND SELECT \
     SENSITIVE SEPARATOR SET SHOW SIGNAL SMALLINT SPATIAL SPECIFIC SQL SQLEXCEPTION SQLSTATE SQLWARNING \
     SQL_BIG_RESULT SQL_CALC_FOUND_ROWS SQL_SMALL_RESULT SSL STARTING STORED STRAIGHT_JOIN SYSTEM TABLE \
     TABLESAMPLE TERMINATED THEN TINYBLOB TINYINT TINYTEXT TO TRAILING TRIGGER TRUE UNDO UNION UNIQUE UNLOCK \
     UNSIGNED UPDATE USAGE USE USING UTC_DATE UTC_TIME UTC_TIMESTAMP VALUES VARBINARY VARCHAR VARCHARACTER \
     VARYING VIRTUAL WHEN WHERE WHILE WINDOW WITH WRITE XOR YEAR_MONTH ZEROFILL"
        .split(' ')
        .collect()
});

static POSTGRES: Words = LazyLock::new(|| {
    "ALL ANALYSE ANALYZE AND ANY ARRAY AS ASC ASYMMETRIC AUTHORIZATION BINARY BOTH CASE CAST CHECK COLLATE \
     COLLATION COLUMN CONCURRENTLY CONSTRAINT CREATE CROSS CURRENT_CATALOG CURRENT_DATE CURRENT_ROLE \
     CURRENT_SCHEMA CURRENT_TIME CURRENT_TIMESTAMP CURRENT_USER DEFAULT DEFERRABLE DESC DISTINCT DO ELSE END \
     EXCEPT FALSE FETCH FOR FOREIGN FREEZE FROM FULL GRANT GROUP HAVING ILIKE IN INITIALLY INNER INTERSECT \
     INTO IS ISNULL JOIN LATERAL LEADING LEFT LIKE LIMIT LOCALTIME LOCALTIMESTAMP NATURAL NOT NOTNULL NULL \
     OFFSET ON ONLY OR ORDER OUTER OVERLAPS PLACING PRIMARY REFERENCES RETURNING RIGHT SELECT SESSION_USER \
     SIMILAR SOME SYMMETRIC TABLE TABLESAMPLE THEN TO TRAILING TRUE UNION UNIQUE USER USING VARIADIC VERBOSE \
     WHEN WHERE WINDOW WITH"
        .split(' ')
        .collect()
});

/// What has grown out of PostgreSQL knows words of Oracle as well.
static FROM_POSTGRES: Words = LazyLock::new(|| {
    "BUCKETS COMPACT CONNECT LESS LEVEL MAXVALUE MINUS MODIFY PRIOR PROCEDURE REJECT ROWNUM START SYSDATE \
     WITHIN"
        .split(' ')
        .collect()
});

static ORACLE: Words = LazyLock::new(|| {
    "ACCESS ADD ALL ALTER AND ANY AS ASC AUDIT BETWEEN BY CHAR CHECK CLUSTER COLUMN COLUMN_VALUE COMMENT \
     COMPRESS CONNECT CREATE CURRENT DATE DECIMAL DEFAULT DELETE DESC DISTINCT DROP ELSE EXCLUSIVE EXISTS \
     FILE FLOAT FOR FROM GRANT GROUP HAVING IDENTIFIED IMMEDIATE IN INCREMENT INDEX INITIAL INSERT INTEGER \
     INTERSECT INTO IS LEVEL LIKE LOCK LONG MAXEXTENTS MINUS MLSLABEL MODE MODIFY NESTED_TABLE_ID NOAUDIT \
     NOCOMPRESS NOT NOWAIT NULL NUMBER OF OFFLINE ON ONLINE OPTION OR ORDER PCTFREE PRIOR PUBLIC RAW RENAME \
     RESOURCE REVOKE ROW ROWID ROWNUM ROWS SELECT SESSION SET SHARE SIZE SMALLINT START SUCCESSFUL SYNONYM \
     SYSDATE TABLE THEN TO TRIGGER UID UNION UNIQUE UPDATE USER VALIDATE VALUES VARCHAR VARCHAR2 VIEW \
     WHENEVER WHERE WITH"
        .split(' ')
        .collect()
});

static SQL_SERVER: Words = LazyLock::new(|| {
    "ADD ALL ALTER AND ANY AS ASC AUTHORIZATION BACKUP BEGIN BETWEEN BREAK BROWSE BULK BY CASCADE CASE CHECK \
     CHECKPOINT CLOSE CLUSTERED COALESCE COLLATE COLUMN COMMIT COMPUTE CONSTRAINT CONTAINS CONTAINSTABLE \
     CONTINUE CONVERT CREATE CROSS CURRENT CURRENT_DATE CURRENT_TIME CURRENT_TIMESTAMP CURRENT_USER CURSOR \
     DATABASE DBCC DEALLOCATE DECLARE DEFAULT DELETE DENY DESC DISK DISTINCT DISTRIBUTED DOUBLE DROP DUMP \
     ELSE END ERRLVL ESCAPE EXCEPT EXEC EXECUTE EXISTS EXIT EXTERNAL FETCH FILE FILLFACTOR FOR FOREIGN \
     FREETEXT FREETEXTTABLE FROM FULL FUNCTION GOTO GRANT GROUP HAVING HOLDLOCK IDENTITY IDENTITYCOL \
     IDENTITY_INSERT IF IN INDEX INNER INSERT INTERSECT INTO IS JOIN KEY KILL LEFT LIKE LINENO LOAD MERGE \
     NATIONAL NOCHECK NONCLUSTERED NOT NULL NULLIF OF OFF OFFSETS ON OPEN OPTION OR ORDER OUTER OVER PERCENT \
     PIVOT PLAN PRECISION PRIMARY PRINT PROC PROCEDURE PUBLIC RAISERROR READ READTEXT RECONFIGURE REFERENCES \
     REPLICATION RESTORE RESTRICT RETURN REVERT REVOKE RIGHT ROLLBACK ROWCOUNT ROWGUIDCOL RULE SAVE SCHEMA \
     SELECT SESSION_USER SET SETUSER SHUTDOWN SOME STATISTICS SYSTEM_USER TABLE TABLESAMPLE TEXTSIZE THEN TO \
     TOP TRAN TRANSACTION TRIGGER TRUNCATE TSEQUAL UNION UNIQUE UNPIVOT UPDATE UPDATETEXT USE USER VALUES \
     VARYING VIEW WAITFOR WHEN WHERE WHILE WITH WRITETEXT"
        .split(' ')
        .collect()
});

static SQLITE: Words = LazyLock::new(|| {
    "ADD ALL ALTER AND AS AUTOINCREMENT BETWEEN CASE CHECK COLLATE COMMIT CONSTRAINT CREATE CROSS \
     CURRENT_DATE CURRENT_TIME CURRENT_TIMESTAMP DEFAULT DEFERRABLE DELETE DISTINCT DROP ELSE ESCAPE EXCEPT \
     EXISTS FOREIGN FROM FULL GROUP HAVING IF IN INDEX INNER INSERT INTERSECT INTO IS ISNULL JOIN LEFT LIMIT \
     NATURAL NOT NOTHING NOTNULL NULL ON OR ORDER OUTER PRIMARY REFERENCES RETURNING RIGHT SELECT SET TABLE \
     THEN TO TRANSACTION UNION UNIQUE UPDATE USING VALUES WHEN WHERE"
        .split(' ')
        .collect()
});

/// For all others. A quote too many does no harm.
static ANY: Words = LazyLock::new(|| {
    "ACCESS ACCESSIBLE ADD ALL ALTER ANALYSE ANALYZE AND ANY ARRAY AS ASC ASENSITIVE ASYMMETRIC AUDIT \
     AUTHORIZATION BACKUP BEFORE BEGIN BETWEEN BIGINT BINARY BLOB BOTH BREAK BROWSE BULK BY CALL CASCADE CASE \
     CAST CHANGE CHAR CHARACTER CHECK CHECKPOINT CLOSE CLUSTER CLUSTERED COLLATE COLLATION COLUMN COMMENT \
     COMMIT COMPRESS COMPUTE CONCURRENTLY CONDITION CONNECT CONSTRAINT CONTAINS CONTINUE CONVERT CREATE CROSS \
     CUBE CUME_DIST CURRENT CURRENT_DATE CURRENT_ROLE CURRENT_TIME CURRENT_TIMESTAMP CURRENT_USER CURSOR \
     DATABASE DATABASES DATE DAY_HOUR DEC DECIMAL DECLARE DEFAULT DEFERRABLE DELAYED DELETE DENSE_RANK DENY \
     DESC DESCRIBE DETERMINISTIC DISK DISTINCT DISTINCTROW DISTRIBUTED DIV DO DOUBLE DROP DUAL DUMP EACH ELSE \
     ELSEIF EMPTY ENCLOSED END ERRLVL ESCAPE ESCAPED EXCEPT EXCLUSIVE EXEC EXECUTE EXISTS EXIT EXPLAIN \
     EXTERNAL FALSE FETCH FILE FILLFACTOR FIRST_VALUE FLOAT FOR FORCE FOREIGN FREEZE FROM FULL FULLTEXT \
     FUNCTION GENERATED GET GOTO GRANT GROUP GROUPING GROUPS HAVING HIGH_PRIORITY HOLDLOCK IDENTIFIED \
     IDENTITY IF IGNORE ILIKE IMMEDIATE IN INCREMENT INDEX INFILE INITIAL INITIALLY INNER INOUT INSENSITIVE \
     INSERT INT INTEGER INTERSECT INTERVAL INTO IS ISNULL ITERATE JOIN JSON_TABLE KEY KEYS KILL LAG \
     LAST_VALUE LATERAL LEAD LEADING LEAVE LEFT LEVEL LIKE LIMIT LINEAR LINENO LINES LOAD LOCALTIME \
     LOCALTIMESTAMP LOCK LONG LONGBLOB LONGTEXT LOOP LOW_PRIORITY MATCH MAXEXTENTS MAXVALUE MEDIUMBLOB \
     MEDIUMINT MEDIUMTEXT MERGE MINUS MLSLABEL MOD MODE MODIFIES MODIFY NATIONAL NATURAL NOAUDIT NOCHECK \
     NOCOMPRESS NONCLUSTERED NOT NOTNULL NOWAIT NTH_VALUE NTILE NULL NULLIF NUMBER NUMERIC OF OFF OFFLINE \
     OFFSET OFFSETS ON ONLINE ONLY OPEN OPTIMIZE OPTION OPTIONALLY OR ORDER OUT OUTER OUTFILE OVER OVERLAPS \
     PARTITION PCTFREE PERCENT PERCENT_RANK PIVOT PLACING PLAN PRECISION PRIMARY PRINT PRIOR PRIVILEGES \
     PROCEDURE PUBLIC PURGE RAISERROR RANGE RANK RAW READ READS READ_WRITE REAL RECONFIGURE RECURSIVE \
     REFERENCES REGEXP RELEASE RENAME REPEAT REPLACE REPLICATION REQUIRE RESIGNAL RESOURCE RESTORE RESTRICT \
     RETURN RETURNING REVERT REVOKE RIGHT RLIKE ROLLBACK ROW ROWCOUNT ROWGUIDCOL ROWID ROWNUM ROWS ROW_NUMBER \
     RULE SAVE SCHEMA SCHEMAS SELECT SENSITIVE SEPARATOR SESSION SESSION_USER SET SETUSER SHARE SHOW SHUTDOWN \
     SIGNAL SIMILAR SIZE SMALLINT SOME SPATIAL SPECIFIC SQL SQLEXCEPTION SQLSTATE SQLWARNING SSL START \
     STARTING STATISTICS STORED STRAIGHT_JOIN SUCCESSFUL SYMMETRIC SYNONYM SYSDATE SYSTEM SYSTEM_USER TABLE \
     TABLESAMPLE TERMINATED TEXTSIZE THEN TINYBLOB TINYINT TINYTEXT TO TOP TRAILING TRAN TRANSACTION TRIGGER \
     TRUE TRUNCATE TSEQUAL UID UNDO UNION UNIQUE UNLOCK UNPIVOT UNSIGNED UPDATE UPDATETEXT USAGE USE USER \
     USING UTC_DATE UTC_TIME UTC_TIMESTAMP VALIDATE VALUES VARBINARY VARCHAR VARCHAR2 VARCHARACTER VARIADIC \
     VARYING VERBOSE VIEW VIRTUAL WAITFOR WHEN WHENEVER WHERE WHILE WINDOW WITH WITHIN WRITE WRITETEXT XOR \
     YEAR_MONTH ZEROFILL"
        .split(' ')
        .collect()
});

pub fn is_reserved(kind: Kind, word: &str) -> bool {
    let word = word.to_ascii_uppercase();
    let words = match kind {
        k if k.is_mysql() => &MYSQL,
        Kind::Postgres => &POSTGRES,
        k if k.is_postgres() && FROM_POSTGRES.contains(word.as_str()) => return true,
        k if k.is_postgres() => &POSTGRES,
        Kind::Oracle => &ORACLE,
        Kind::SqlServer => &SQL_SERVER,
        Kind::Sqlite => &SQLITE,
        _ => &ANY,
    };
    words.contains(word.as_str())
}

/// Words that hold a statement together. Other than most reserved words, which
/// many databases accept as names, they are never a table or a column.
static JOINTS: Words = LazyLock::new(|| {
    "ALL ALTER AND ANY APPLY AS ASC BETWEEN BY CASCADE CASE CHECK COLLATE CONNECT CONSTRAINT CREATE CROSS \
     DEFAULT DELETE DESC DESCRIBE DISTINCT DIV DROP ELSE ESCAPE EXCEPT EXISTS EXPLAIN FETCH FOR FORCE FOREIGN \
     FROM FULL GROUP HAVING IF IGNORE ILIKE IN INDEX INNER INSERT INTERSECT INTERVAL INTO IS JOIN LATERAL \
     LEFT LIKE LIMIT MERGE MINUS MOD NATURAL NOT OFFSET ON ONLY OR ORDER OUTER OVER PARTITION PIVOT PRIMARY \
     PRIOR RECURSIVE REFERENCES REGEXP REPLACE RETURNING RIGHT RLIKE SELECT SET SHOW SOME START STRAIGHT_JOIN \
     TABLE TABLESAMPLE THEN TOP TRUNCATE UNION UNIQUE UNPIVOT UPDATE USE USING VALUES VIEW WHEN WHERE WINDOW \
     WITH XOR"
        .split(' ')
        .collect()
});

pub fn is_joint(word: &str) -> bool {
    JOINTS.contains(word.to_ascii_uppercase().as_str())
}

/// What is the same in `created_at` and `createdAt`.
pub fn letters(name: &str) -> String {
    parts(name).concat()
}

/// The words of a name, in small letters. `createdAt` has two as well.
pub fn parts(name: &str) -> Vec<String> {
    let has_small = name.contains(char::is_lowercase);
    let mut parts = vec![String::new()];
    let mut was_small = false;
    for c in name.chars() {
        let is_part = c.is_alphanumeric();
        if !is_part || has_small && was_small && c.is_uppercase() {
            parts.push(String::new());
        }
        if is_part && let Some(last) = parts.last_mut() {
            last.extend(c.to_lowercase());
        }
        was_small = c.is_lowercase() || c.is_ascii_digit();
    }
    parts.retain(|p| !p.is_empty());
    parts
}

/// What one of several is called: `orderId` for `orderIds`, and for `idList`.
pub fn one_of(name: &str) -> String {
    let name = name.rsplit('.').next().unwrap_or(name);
    let without = |end: &str| {
        name.strip_suffix(end)
            .filter(|n| n.chars().count() > 1)
            .map(str::to_owned)
    };
    without("List")
        .or_else(|| without("Set"))
        .or_else(|| without("Array"))
        .or_else(|| without("ies").map(|n| n + "y"))
        .or_else(|| without("sses").map(|n| n + "ss"))
        .or_else(|| without("uses").map(|n| n + "us"))
        .or_else(|| without("s").filter(|n| !n.ends_with('s')))
        .unwrap_or_else(|| "item".to_owned())
}

/// What a statement can begin with.
pub const STARTS: &str = "SELECT, INSERT INTO, UPDATE, DELETE FROM, WITH, CREATE TABLE, CREATE INDEX, CREATE UNIQUE INDEX, \
     CREATE VIEW, ALTER TABLE, DROP TABLE, TRUNCATE TABLE, EXPLAIN, BEGIN, COMMIT, ROLLBACK";

/// More of these, for some databases only.
pub fn starts(kind: Kind) -> &'static str {
    match kind {
        k if k.is_mysql() => {
            "SHOW TABLES, SHOW CREATE TABLE, SHOW PROCESSLIST, SHOW VARIABLES LIKE, SHOW INDEX FROM, \
             DESCRIBE, USE, REPLACE INTO, INSERT IGNORE INTO, CALL"
        }
        k if k.is_postgres() => "COMMENT ON TABLE, COMMENT ON COLUMN, ANALYZE, VACUUM, CALL",
        k if k.is_oracle() => "MERGE INTO, COMMENT ON TABLE, COMMENT ON COLUMN, CALL",
        Kind::SqlServer => "MERGE INTO, EXEC, DECLARE",
        Kind::Sqlite => "PRAGMA, INSERT OR REPLACE INTO, INSERT OR IGNORE INTO, VACUUM",
        _ => "MERGE INTO, CALL",
    }
}

/// What can come further on.
pub const GOES_ON: &str = "SELECT, DISTINCT, FROM, WHERE, AND, OR, NOT, IN, EXISTS, BETWEEN, LIKE, IS NULL, IS NOT NULL, \
     NULL, JOIN, INNER JOIN, LEFT JOIN, RIGHT JOIN, CROSS JOIN, ON, USING, AS, GROUP BY, HAVING, \
     ORDER BY, ASC, DESC, UNION, UNION ALL, CASE, WHEN, THEN, ELSE, END, VALUES, SET, INTO, OVER, \
     PARTITION BY, PRIMARY KEY, FOREIGN KEY, REFERENCES, NOT NULL, DEFAULT, UNIQUE, INDEX, \
     CONSTRAINT, TRUE, FALSE";

/// Whether a word can be a part of a condition. Others begin or end statements.
pub fn fits_condition(word: &str) -> bool {
    const FITS: &str = "SELECT, DISTINCT, FROM, WHERE, AND, OR, NOT, IN, EXISTS, BETWEEN, LIKE, ILIKE, REGEXP, \
         RLIKE, GLOB, IS, IS NULL, IS NOT NULL, NULL, CASE, WHEN, THEN, ELSE, END, TRUE, FALSE, INTERVAL, \
         COLLATE, ESCAPE, ANY, ALL";
    FITS.split(", ").any(|w| w.eq_ignore_ascii_case(word))
}

/// More words, for some databases only.
pub fn more(kind: Kind) -> &'static str {
    match kind {
        k if k.is_mysql() => {
            "LIMIT, OFFSET, AUTO_INCREMENT, COMMENT, ON DUPLICATE KEY UPDATE, REGEXP, INTERVAL, FORCE \
             INDEX, FOR UPDATE, ADD COLUMN, MODIFY COLUMN, DROP COLUMN, AFTER"
        }
        k if k.is_postgres() => {
            "LIMIT, OFFSET, ILIKE, RETURNING, ON CONFLICT, DO NOTHING, DO UPDATE SET, INTERVAL, FOR \
             UPDATE, LATERAL, ADD COLUMN, DROP COLUMN, FULL JOIN"
        }
        Kind::Oracle => {
            "ROWNUM, CONNECT BY, START WITH, PRIOR, MINUS, FETCH FIRST, ROWS ONLY, FULL JOIN, FOR UPDATE"
        }
        Kind::Dameng => "LIMIT, OFFSET, ROWNUM, CONNECT BY, START WITH, PRIOR, MINUS, FULL JOIN, FOR UPDATE",
        Kind::SqlServer => {
            "TOP, OFFSET, FETCH NEXT, ROWS ONLY, OUTPUT, CROSS APPLY, OUTER APPLY, FULL JOIN, EXCEPT, \
             INTERSECT"
        }
        Kind::Sqlite => {
            "LIMIT, OFFSET, AUTOINCREMENT, ON CONFLICT, DO NOTHING, DO UPDATE SET, RETURNING, GLOB, ADD \
             COLUMN"
        }
        _ => "LIMIT, OFFSET, FULL JOIN, FOR UPDATE",
    }
}

/// Functions with what goes into them. Those without anything have `()`, and
/// those that are written without parentheses have none.
const FUNCTIONS: &[&str] = &[
    "COUNT(*)",
    "SUM(expr)",
    "AVG(expr)",
    "MIN(expr)",
    "MAX(expr)",
    "COALESCE(value, …)",
    "NULLIF(a, b)",
    "CAST(expr AS type)",
    "CONCAT(a, b, …)",
    "UPPER(text)",
    "LOWER(text)",
    "TRIM(text)",
    "REPLACE(text, from, to)",
    "ROUND(number, digits)",
    "ABS(number)",
    "ROW_NUMBER()",
    "RANK()",
    "DENSE_RANK()",
    "LAG(expr, offset)",
    "LEAD(expr, offset)",
];

pub fn functions(kind: Kind) -> impl Iterator<Item = &'static str> {
    let more: &[&str] = match kind {
        k if k.is_mysql() => &[
            "IFNULL(value, other)",
            "IF(condition, then, else)",
            "NOW()",
            "CURDATE()",
            "DATE(time)",
            "DATE_FORMAT(time, format)",
            "STR_TO_DATE(text, format)",
            "DATE_ADD(time, INTERVAL n unit)",
            "DATE_SUB(time, INTERVAL n unit)",
            "DATEDIFF(a, b)",
            "TIMESTAMPDIFF(unit, a, b)",
            "UNIX_TIMESTAMP(time)",
            "FROM_UNIXTIME(seconds)",
            "YEAR(time)",
            "MONTH(time)",
            "DAY(time)",
            "GROUP_CONCAT(expr)",
            "CONCAT_WS(separator, a, b, …)",
            "SUBSTRING(text, from, length)",
            "SUBSTRING_INDEX(text, separator, count)",
            "LEFT(text, length)",
            "RIGHT(text, length)",
            "LPAD(text, length, pad)",
            "LENGTH(text)",
            "CHAR_LENGTH(text)",
            "LOCATE(part, text)",
            "FIND_IN_SET(text, list)",
            "CEIL(number)",
            "FLOOR(number)",
            "MOD(a, b)",
            "RAND()",
            "GREATEST(a, b, …)",
            "LEAST(a, b, …)",
            "UUID()",
            "MD5(text)",
            "JSON_EXTRACT(json, path)",
            "JSON_UNQUOTE(json)",
            "JSON_CONTAINS(json, value, path)",
            "JSON_OBJECT(key, value, …)",
            "JSON_ARRAYAGG(expr)",
            "ANY_VALUE(expr)",
            "LAST_INSERT_ID()",
            "DATABASE()",
            "VERSION()",
        ],
        k if k.is_postgres() => &[
            "NOW()",
            "CURRENT_DATE",
            "CURRENT_TIMESTAMP",
            "DATE_TRUNC(unit, time)",
            "EXTRACT(unit FROM time)",
            "AGE(a, b)",
            "TO_CHAR(value, format)",
            "TO_DATE(text, format)",
            "TO_TIMESTAMP(text, format)",
            "TO_NUMBER(text, format)",
            "STRING_AGG(expr, separator)",
            "ARRAY_AGG(expr)",
            "JSONB_AGG(expr)",
            "JSONB_BUILD_OBJECT(key, value, …)",
            "JSONB_EXTRACT_PATH_TEXT(json, key)",
            "SUBSTRING(text, from, length)",
            "SPLIT_PART(text, separator, n)",
            "POSITION(part IN text)",
            "REGEXP_REPLACE(text, pattern, to)",
            "LENGTH(text)",
            "LPAD(text, length, pad)",
            "CEIL(number)",
            "FLOOR(number)",
            "GREATEST(a, b, …)",
            "LEAST(a, b, …)",
            "RANDOM()",
            "GENERATE_SERIES(from, to)",
            "GEN_RANDOM_UUID()",
            "MD5(text)",
            "VERSION()",
        ],
        k if k.is_oracle() => &[
            "NVL(value, other)",
            "NVL2(value, then, else)",
            "DECODE(value, case, result, …)",
            "SYSDATE",
            "SYSTIMESTAMP",
            "TO_CHAR(value, format)",
            "TO_DATE(text, format)",
            "TO_TIMESTAMP(text, format)",
            "TO_NUMBER(text)",
            "TRUNC(value, unit)",
            "ADD_MONTHS(time, n)",
            "MONTHS_BETWEEN(a, b)",
            "LAST_DAY(time)",
            "LISTAGG(expr, separator)",
            "SUBSTR(text, from, length)",
            "INSTR(text, part)",
            "LENGTH(text)",
            "LPAD(text, length, pad)",
            "REGEXP_REPLACE(text, pattern, to)",
            "REGEXP_LIKE(text, pattern)",
            "CEIL(number)",
            "FLOOR(number)",
            "MOD(a, b)",
            "GREATEST(a, b, …)",
            "LEAST(a, b, …)",
            "SYS_GUID()",
        ],
        Kind::SqlServer => &[
            "ISNULL(value, other)",
            "IIF(condition, then, else)",
            "GETDATE()",
            "DATEADD(unit, n, time)",
            "DATEDIFF(unit, a, b)",
            "DATEPART(unit, time)",
            "FORMAT(value, format)",
            "CONVERT(type, expr, style)",
            "LEN(text)",
            "SUBSTRING(text, from, length)",
            "CHARINDEX(part, text)",
            "STUFF(text, from, length, to)",
            "STRING_AGG(expr, separator)",
            "LEFT(text, length)",
            "RIGHT(text, length)",
            "CEILING(number)",
            "FLOOR(number)",
            "NEWID()",
            "SCOPE_IDENTITY()",
        ],
        Kind::Sqlite => &[
            "IFNULL(value, other)",
            "IIF(condition, then, else)",
            "DATE(time, modifier)",
            "DATETIME(time, modifier)",
            "STRFTIME(format, time)",
            "JULIANDAY(time)",
            "GROUP_CONCAT(expr, separator)",
            "SUBSTR(text, from, length)",
            "INSTR(text, part)",
            "LENGTH(text)",
            "PRINTF(format, …)",
            "RANDOM()",
            "TYPEOF(value)",
            "JSON_EXTRACT(json, path)",
            "LAST_INSERT_ROWID()",
            "CHANGES()",
        ],
        _ => &[
            "CURRENT_DATE",
            "CURRENT_TIMESTAMP",
            "SUBSTRING(text, from, length)",
            "LENGTH(text)",
            "FLOOR(number)",
            "MOD(a, b)",
        ],
    };
    FUNCTIONS.iter().chain(more).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_have_a_name_for_one() {
        let names = [
            "ids",
            "orderIds",
            "query.idList",
            "categories",
            "statuses",
            "classes",
            "list",
            "codes",
            "s",
        ];
        let one = names.map(one_of);
        assert_eq!(
            one,
            [
                "id", "orderId", "id", "category", "status", "class", "item", "code", "item"
            ]
        );
    }

    #[test]
    fn each_database_has_words_of_its_own() {
        assert!(is_joint("where") && !is_joint("level"));
        assert!(is_reserved(Kind::Mysql, "order") && !is_reserved(Kind::Mysql, "level"));
        assert!(!is_reserved(Kind::Postgres, "public") && is_reserved(Kind::Postgres, "user"));
        assert!(is_reserved(Kind::Oracle, "level") && is_reserved(Kind::Dameng, "comment"));
        assert!(is_reserved(Kind::Kingbase, "rownum") && is_reserved(Kind::Kingbase, "select"));
    }
}
