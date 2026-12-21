//! Writes rows down in the formats that other programs read.

use crate::edit::literal;
use crate::kind::Kind;
use crate::rows::{Cell, Field, Sense};
use crate::sql::is_number;
use serde::Deserialize;
use std::io::{self, Seek, Write};
use ts_rs::TS;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ExportFormat {
    Csv,
    /// With tabs in between, as spreadsheets take it from the clipboard.
    Tsv,
    Json,
    Markdown,
    /// `INSERT` statements.
    Insert,
    Xlsx,
}

impl ExportFormat {
    pub fn extension(self) -> &'static str {
        match self {
            ExportFormat::Csv => "csv",
            ExportFormat::Tsv => "tsv",
            ExportFormat::Json => "json",
            ExportFormat::Markdown => "md",
            ExportFormat::Insert => "sql",
            ExportFormat::Xlsx => "xlsx",
        }
    }
}

/// How it is written down.
#[derive(Debug, Clone)]
pub struct Style {
    pub format: ExportFormat,
    pub kind: Kind,
    /// The table that `INSERT` names.
    pub table: String,
    pub with_names: bool,
}

/// Takes rows one after the other, so that there can be any number of them.
pub struct Exporter<W: Write> {
    style: Style,
    fields: Vec<Field>,
    rows: u64,
    out: W,
}

impl<W: Write> Exporter<W> {
    /// Begins a text. Spreadsheets have a writer of their own.
    pub fn new(style: Style, fields: Vec<Field>, mut out: W) -> io::Result<Self> {
        let names: Vec<&str> = fields.iter().map(|f| f.label.as_str()).collect();
        match style.format {
            ExportFormat::Csv if style.with_names => writeln_csv(&mut out, &names, ',')?,
            ExportFormat::Tsv if style.with_names => writeln_tsv(&mut out, &names)?,
            ExportFormat::Json => out.write_all(b"[")?,
            ExportFormat::Markdown => {
                writeln_markdown(&mut out, &names)?;
                let rules: Vec<&str> = fields
                    .iter()
                    .map(|f| if f.sense == Sense::Number { "---:" } else { "---" })
                    .collect();
                writeln!(out, "| {} |", rules.join(" | "))?;
            }
            _ => {}
        }
        Ok(Exporter {
            style,
            fields,
            rows: 0,
            out,
        })
    }

    pub fn row(&mut self, cells: &[Cell]) -> io::Result<()> {
        let out = &mut self.out;
        match self.style.format {
            ExportFormat::Csv => {
                let texts: Vec<String> = cells.iter().map(plain).collect();
                writeln_csv(out, &texts, ',')?;
            }
            ExportFormat::Tsv => {
                let texts: Vec<String> = cells.iter().map(plain).collect();
                writeln_tsv(out, &texts)?;
            }
            ExportFormat::Json => {
                out.write_all(if self.rows == 0 { b"\n  {" } else { b",\n  {" })?;
                for (i, (field, cell)) in self.fields.iter().zip(cells).enumerate() {
                    let comma = if i == 0 { "" } else { ", " };
                    write!(out, "{comma}{}: {}", json(&field.label), json_value(field, cell))?;
                }
                out.write_all(b"}")?;
            }
            ExportFormat::Markdown => {
                let texts: Vec<String> = cells.iter().map(plain).collect();
                writeln_markdown(out, &texts)?;
            }
            ExportFormat::Insert => {
                let kind = self.style.kind;
                let names: Vec<String> = self.fields.iter().map(|f| kind.name_of(&f.label)).collect();
                let values: Vec<String> = self
                    .fields
                    .iter()
                    .zip(cells)
                    .map(|(field, cell)| sql_value(kind, field, cell))
                    .collect();
                writeln!(
                    out,
                    "INSERT INTO {} ({}) VALUES ({});",
                    self.style.table,
                    names.join(", "),
                    values.join(", ")
                )?;
            }
            ExportFormat::Xlsx => {}
        }
        self.rows += 1;
        Ok(())
    }

    pub fn finish(mut self) -> io::Result<W> {
        if self.style.format == ExportFormat::Json {
            let end: &[u8] = if self.rows == 0 { b"]\n" } else { b"\n]\n" };
            self.out.write_all(end)?;
        }
        self.out.flush()?;
        Ok(self.out)
    }
}

/// Rows as one text.
pub fn write(style: Style, fields: Vec<Field>, rows: &[Vec<Cell>]) -> String {
    let written = Exporter::new(style, fields, Vec::new()).and_then(|mut e| {
        rows.iter().try_for_each(|row| e.row(row))?;
        e.finish()
    });
    // A list of bytes takes everything.
    String::from_utf8_lossy(&written.unwrap_or_default()).into_owned()
}

fn plain(cell: &Cell) -> String {
    match cell {
        Cell::Nothing | Cell::Bad { .. } => String::new(),
        Cell::Text(text) | Cell::Cut { text, .. } => text.clone(),
        Cell::Binary { hex, .. } => format!("0x{hex}"),
    }
}

fn sql_value(kind: Kind, field: &Field, cell: &Cell) -> String {
    match cell {
        Cell::Binary { hex, .. } if kind.is_postgres() => format!("'\\x{hex}'"),
        Cell::Binary { hex, .. } if kind == Kind::SqlServer => format!("0x{hex}"),
        Cell::Binary { hex, .. } if kind.is_oracle() => format!("HEXTORAW('{hex}')"),
        Cell::Binary { hex, .. } => format!("X'{hex}'"),
        _ => literal(kind, field.sense, cell.text()),
    }
}

fn writeln_csv(out: &mut impl Write, texts: &[impl AsRef<str>], separator: char) -> io::Result<()> {
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            write!(out, "{separator}")?;
        }
        let text = text.as_ref();
        let needs_quotes = text.contains([separator, '"', '\n', '\r']) || text.trim() != text;
        if needs_quotes {
            write!(out, "\"{}\"", text.replace('"', "\"\""))?;
        } else {
            out.write_all(text.as_bytes())?;
        }
    }
    out.write_all(b"\r\n")
}

/// Quotes are as Excel writes them to the clipboard.
fn writeln_tsv(out: &mut impl Write, texts: &[impl AsRef<str>]) -> io::Result<()> {
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            out.write_all(b"\t")?;
        }
        let text = text.as_ref();
        if text.contains(['\t', '\n', '\r', '"']) {
            write!(out, "\"{}\"", text.replace('"', "\"\""))?;
        } else {
            out.write_all(text.as_bytes())?;
        }
    }
    out.write_all(b"\n")
}

fn writeln_markdown(out: &mut impl Write, texts: &[impl AsRef<str>]) -> io::Result<()> {
    let texts: Vec<String> = texts
        .iter()
        .map(|t| {
            let text = t.as_ref().replace('\\', "\\\\").replace('|', "\\|");
            text.replace("\r\n", "<br>").replace(['\n', '\r'], "<br>")
        })
        .collect();
    writeln!(out, "| {} |", texts.join(" | "))
}

fn json(text: &str) -> String {
    let mut out = String::from('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_value(field: &Field, cell: &Cell) -> String {
    let Some(text) = cell.text() else {
        return match cell {
            Cell::Binary { .. } => json(&plain(cell)),
            _ => "null".to_owned(),
        };
    };
    // Long numbers lose digits in most programs that read this.
    let digits = text.bytes().filter(u8::is_ascii_digit).count();
    match field.sense {
        Sense::Number if is_number(text) && digits <= 15 => text.to_owned(),
        Sense::Flag if text == "true" || text == "false" => text.to_owned(),
        // It is JSON already, unless it is cut.
        Sense::Json if matches!(cell, Cell::Text(_)) && !text.trim().is_empty() => text.trim().to_owned(),
        _ => json(text),
    }
}

// ---- spreadsheets ----------------------------------------------------------

/// A sheet has no more rows than this.
pub const MAX_SHEET_ROWS: u64 = 1_048_576;
const MAX_SHEET_TEXT: usize = 32_767;

/// Writes a spreadsheet, as small as one can be.
pub struct Sheet<W: Write + Seek> {
    zip: ZipWriter<W>,
    senses: Vec<Sense>,
    rows: u64,
}

impl<W: Write + Seek> Sheet<W> {
    pub fn new(fields: &[Field], out: W) -> io::Result<Self> {
        const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
        const MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
        const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
        const PACKAGE: &str = "http://schemas.openxmlformats.org/package/2006";
        const SPREADSHEET: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml";
        let files = [
            (
                "[Content_Types].xml",
                format!(
                    "<Types xmlns=\"{PACKAGE}/content-types\">\
                     <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                     <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                     <Override PartName=\"/xl/workbook.xml\" ContentType=\"{SPREADSHEET}.sheet.main+xml\"/>\
                     <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{SPREADSHEET}.worksheet+xml\"/>\
                     <Override PartName=\"/xl/styles.xml\" ContentType=\"{SPREADSHEET}.styles+xml\"/></Types>"
                ),
            ),
            (
                "_rels/.rels",
                format!(
                    "<Relationships xmlns=\"{PACKAGE}/relationships\">\
                     <Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
                ),
            ),
            (
                "xl/workbook.xml",
                format!(
                    "<workbook xmlns=\"{MAIN}\" xmlns:r=\"{OFFICE}\"><sheets>\
                     <sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    "<Relationships xmlns=\"{PACKAGE}/relationships\">\
                     <Relationship Id=\"rId1\" Type=\"{OFFICE}/worksheet\" Target=\"worksheets/sheet1.xml\"/>\
                     <Relationship Id=\"rId2\" Type=\"{OFFICE}/styles\" Target=\"styles.xml\"/></Relationships>"
                ),
            ),
            (
                "xl/styles.xml",
                format!(
                    "<styleSheet xmlns=\"{MAIN}\"><fonts count=\"2\"><font><sz val=\"11\"/></font>\
                     <font><b/><sz val=\"11\"/></font></fonts>\
                     <fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill>\
                     <fill><patternFill patternType=\"gray125\"/></fill></fills>\
                     <borders count=\"1\"><border/></borders><cellStyleXfs count=\"1\"><xf/></cellStyleXfs>\
                     <cellXfs count=\"2\"><xf xfId=\"0\"/><xf xfId=\"0\" fontId=\"1\" applyFont=\"1\"/></cellXfs></styleSheet>"
                ),
            ),
        ];
        let mut zip = ZipWriter::new(out);
        let options = SimpleFileOptions::default();
        for (name, text) in files {
            zip.start_file(name, options)?;
            zip.write_all(HEAD.as_bytes())?;
            zip.write_all(text.as_bytes())?;
        }
        zip.start_file("xl/worksheets/sheet1.xml", options.large_file(true))?;
        // The names stay in sight.
        write!(
            zip,
            "{HEAD}<worksheet xmlns=\"{MAIN}\"><sheetViews><sheetView workbookViewId=\"0\">\
             <pane ySplit=\"1\" topLeftCell=\"A2\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews><sheetData><row>"
        )?;
        for field in fields {
            write!(
                zip,
                "<c s=\"1\" t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                xml(&field.label)
            )?;
        }
        zip.write_all(b"</row>")?;
        Ok(Sheet {
            zip,
            senses: fields.iter().map(|f| f.sense).collect(),
            rows: 1,
        })
    }

    /// Adds a row, and says whether there is room for another one.
    pub fn row(&mut self, cells: &[Cell]) -> io::Result<bool> {
        self.zip.write_all(b"<row>")?;
        for (cell, sense) in cells.iter().zip(&self.senses) {
            let text = plain(cell);
            let digits = text.bytes().filter(u8::is_ascii_digit).count();
            if matches!(cell, Cell::Nothing | Cell::Bad { .. }) {
                self.zip.write_all(b"<c/>")?;
            } else if *sense == Sense::Number && is_number(&text) && digits <= 15 {
                write!(self.zip, "<c><v>{text}</v></c>")?;
            } else {
                let end = text
                    .char_indices()
                    .nth(MAX_SHEET_TEXT)
                    .map_or(text.len(), |(i, _)| i);
                write!(
                    self.zip,
                    "<c t=\"inlineStr\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    xml(&text[..end])
                )?;
            }
        }
        self.zip.write_all(b"</row>")?;
        self.rows += 1;
        Ok(self.rows < MAX_SHEET_ROWS)
    }

    pub fn finish(mut self) -> io::Result<W> {
        self.zip.write_all(b"</sheetData></worksheet>")?;
        Ok(self.zip.finish()?)
    }
}

fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            // XML has no way to write these.
            '\0'..='\u{8}' | '\u{b}' | '\u{c}' | '\u{e}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Read};

    fn fields() -> Vec<Field> {
        let field = |label: &str, sense| Field {
            label: label.to_owned(),
            sense,
            ..Field::default()
        };
        vec![
            field("id", Sense::Number),
            field("name", Sense::Text),
            field("data", Sense::Json),
            field("raw", Sense::Binary),
        ]
    }

    fn rows() -> Vec<Vec<Cell>> {
        let text = |t: &str| Cell::Text(t.to_owned());
        vec![
            vec![
                text("1"),
                text("a, \"b\"\n<c> | d"),
                text("{\"x\": 1}"),
                Cell::Binary {
                    hex: "00FF".to_owned(),
                    size: 2,
                },
            ],
            vec![
                text("12345678901234567890"),
                text("O'Neil"),
                Cell::Nothing,
                Cell::Nothing,
            ],
        ]
    }

    fn written(format: ExportFormat) -> String {
        let style = Style {
            format,
            kind: Kind::Mysql,
            table: "shop.t_user".to_owned(),
            with_names: true,
        };
        write(style, fields(), &rows())
    }

    #[test]
    fn rows_are_written_so_that_others_can_read_them() {
        assert_eq!(
            written(ExportFormat::Csv),
            "id,name,data,raw\r\n1,\"a, \"\"b\"\"\n<c> | d\",\"{\"\"x\"\": 1}\",0x00FF\r\n12345678901234567890,O'Neil,,\r\n"
        );
        assert!(written(ExportFormat::Tsv).starts_with("id\tname\tdata\traw\n1\t\"a, \"\"b"));
        assert_eq!(
            written(ExportFormat::Json),
            "[\n  {\"id\": 1, \"name\": \"a, \\\"b\\\"\\n<c> | d\", \"data\": {\"x\": 1}, \"raw\": \"0x00FF\"},\n  \
             {\"id\": \"12345678901234567890\", \"name\": \"O'Neil\", \"data\": null, \"raw\": null}\n]\n"
        );
        let parsed: serde_json::Value = serde_json::from_str(&written(ExportFormat::Json)).unwrap();
        assert_eq!(parsed[0]["data"]["x"], 1);
        assert_eq!(
            written(ExportFormat::Insert).lines().last().unwrap(),
            "INSERT INTO shop.t_user (id, name, data, raw) VALUES (12345678901234567890, 'O''Neil', NULL, NULL);"
        );
        assert!(written(ExportFormat::Insert).contains("X'00FF'"));
        assert_eq!(
            written(ExportFormat::Markdown).lines().nth(2).unwrap(),
            "| 1 | a, \"b\"<br><c> \\| d | {\"x\": 1} | 0x00FF |"
        );
        let nothing = write(
            Style {
                format: ExportFormat::Json,
                kind: Kind::Mysql,
                table: String::new(),
                with_names: true,
            },
            fields(),
            &[],
        );
        assert_eq!(nothing, "[]\n");
    }

    #[test]
    fn a_spreadsheet_has_everything_it_needs() {
        let mut sheet = Sheet::new(&fields(), Cursor::new(Vec::new())).unwrap();
        for row in rows() {
            assert!(sheet.row(&row).unwrap());
        }
        let bytes = sheet.finish().unwrap().into_inner();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(zip.len(), 6);
        let mut text = String::new();
        zip.by_name("xl/worksheets/sheet1.xml")
            .unwrap()
            .read_to_string(&mut text)
            .unwrap();
        assert!(text.contains("<c><v>1</v></c>"));
        assert!(text.contains("&lt;c&gt; | d"));
        assert!(
            text.contains(">12345678901234567890</t>"),
            "long numbers would lose digits"
        );
        assert!(text.ends_with("</row></sheetData></worksheet>"));
    }
}
