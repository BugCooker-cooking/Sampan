// The colours of SQL. Each database has words of its own, and its own way to
// write names and comments.

import type { Language } from "@codemirror/language";
import { Compartment } from "@codemirror/state";
import type { DatabaseKind } from "../bindings/DatabaseKind";

/** Holds the dialect of an editor, which changes with the database. */
export const dialect = new Compartment();

type Family = "MySQL" | "MariaSQL" | "PostgreSQL" | "MSSQL" | "SQLite" | "PLSQL" | "any";

const families: Partial<Record<DatabaseKind, Family>> = {
  mysql: "MySQL", oceanBase: "MySQL", mariadb: "MariaSQL", postgres: "PostgreSQL", kingbase: "PostgreSQL", openGauss: "PostgreSQL",
  sqlServer: "MSSQL", sqlite: "SQLite", oracle: "PLSQL", dameng: "PLSQL",
};

const known = new Map<string, Language>();

/** MyBatis writes `#{id}` where `#` begins a comment elsewhere. */
export const hasPlaces = (text: string) => text.includes("#{");

export async function sqlColours(kind: DatabaseKind, withPlaces = false): Promise<Language> {
  const family = families[kind] ?? "any";
  const key = `${family} ${withPlaces}`;
  const found = known.get(key);
  if (found) return found;
  const all = await import("@codemirror/lang-sql");
  // Nobody knows which database it is for, so all ways to quote a name will do.
  const base = family === "any" ? all.SQLDialect.define({ identifierQuotes: '`"', hashComments: true }) : all[family];
  // Without the suggestions that would come along.
  const { language } = withPlaces && base.spec.hashComments ? all.SQLDialect.define({ ...base.spec, hashComments: false }) : base;
  known.set(key, language);
  return language;
}

/** Takes apart the SQL that is written into something else. */
export const sqlParser = async (kind: DatabaseKind) => (await sqlColours(kind, true)).parser;
