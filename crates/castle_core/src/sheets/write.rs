use std::fmt::Write as _;

use anyhow::{Result, ensure};

use super::{OFFICE, SheetCell, SheetCellKind, SpreadsheetWorkbook, TABLE, TEXT, archive};

const MIME_TYPE: &str = "application/vnd.oasis.opendocument.spreadsheet";
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.3"><manifest:file-entry manifest:full-path="/" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/><manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/></manifest:manifest>"#;

impl SpreadsheetWorkbook {
    pub fn is_truncated(&self) -> bool {
        self.sheets.iter().any(|sheet| sheet.truncated)
    }

    pub fn to_ods(&self) -> Result<Vec<u8>> {
        ensure!(
            !self.is_truncated(),
            "This workbook exceeds the editable preview limits."
        );
        self.write_ods(false)
    }

    pub(super) fn write_ods(&self, preview: bool) -> Result<Vec<u8>> {
        ensure!(
            !self.sheets.is_empty(),
            "A workbook must contain a worksheet."
        );
        let mut content = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="{OFFICE}" xmlns:table="{TABLE}" xmlns:text="{TEXT}" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.3"><office:body><office:spreadsheet>"#,
        );
        for sheet in &self.sheets {
            let (rows, columns) = if preview {
                (
                    sheet.row_count.min(super::MAX_PREVIEW_ROWS),
                    sheet.column_count.min(super::MAX_PREVIEW_COLUMNS),
                )
            } else {
                (sheet.row_count, sheet.column_count)
            };
            ensure!(
                rows <= super::MAX_PREVIEW_ROWS
                    && columns <= super::MAX_PREVIEW_COLUMNS
                    && sheet.rows.len() <= rows
                    && sheet.rows.iter().all(|row| row.len() <= columns),
                "A worksheet exceeds the editable preview limits."
            );
            content.push_str("<table:table table:name=\"");
            escape(&mut content, &sheet.name)?;
            content.push_str("\">");
            for index in 0..rows {
                content.push_str("<table:table-row>");
                let row = sheet.rows.get(index);
                for column in 0..columns {
                    let cell = row
                        .and_then(|row| row.get(column))
                        .and_then(Option::as_deref);
                    if let Some(cell) = cell {
                        serialize_cell(&mut content, cell)?;
                    } else {
                        content.push_str("<table:table-cell/>");
                    }
                    ensure!(
                        content.len() <= archive::MAX_XML_BYTES,
                        "The workbook exceeds the ODS content limit."
                    );
                }
                content.push_str("</table:table-row>");
                ensure!(
                    content.len() <= archive::MAX_XML_BYTES,
                    "The workbook exceeds the ODS content limit."
                );
            }
            content.push_str("</table:table>");
        }
        content.push_str("</office:spreadsheet></office:body></office:document-content>");
        ensure!(
            content.len() <= archive::MAX_XML_BYTES,
            "The workbook exceeds the ODS content limit."
        );
        Ok(archive::store(&[
            ("mimetype", MIME_TYPE.as_bytes()),
            ("content.xml", content.as_bytes()),
            ("META-INF/manifest.xml", MANIFEST.as_bytes()),
        ]))
    }
}

fn serialize_cell(xml: &mut String, cell: &SheetCell) -> Result<()> {
    xml.push_str("<table:table-cell");
    if let Some(formula) = &cell.formula {
        xml.push_str(" table:formula=\"");
        if formula
            .get(..3)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("of:"))
        {
            xml.push_str("of:");
            escape(xml, &formula[3..])?;
        } else {
            xml.push_str("of:=");
            escape(xml, formula.trim_start_matches('='))?;
        }
        xml.push('"');
    }
    let numeric = cell.numeric_value.filter(|value| value.is_finite());
    match cell.kind {
        SheetCellKind::Boolean => {
            let value = cell
                .typed_value
                .as_deref()
                .unwrap_or(&cell.value)
                .eq_ignore_ascii_case("true");
            let _ = write!(
                xml,
                " office:value-type=\"boolean\" office:boolean-value=\"{value}\""
            );
        }
        SheetCellKind::Date | SheetCellKind::Time => {
            let kind = if cell.kind == SheetCellKind::Date {
                "date"
            } else {
                "time"
            };
            let _ = write!(xml, " office:value-type=\"{kind}\" office:{kind}-value=\"");
            escape(xml, cell.typed_value.as_deref().unwrap_or(&cell.value))?;
            xml.push('"');
        }
        _ if numeric.is_some() => {
            let label = if cell.percentage {
                "percentage"
            } else if cell.kind == SheetCellKind::Currency || cell.currency.is_some() {
                "currency"
            } else {
                "float"
            };
            let _ = write!(
                xml,
                " office:value-type=\"{label}\" office:value=\"{}\"",
                numeric.unwrap_or_default()
            );
            if let Some(currency) = &cell.currency {
                xml.push_str(" office:currency=\"");
                escape(xml, currency)?;
                xml.push('"');
            }
        }
        _ => {
            xml.push_str(" office:value-type=\"");
            xml.push_str(if cell.kind == SheetCellKind::Error {
                "error"
            } else {
                "string"
            });
            xml.push('"');
        }
    }
    xml.push_str("><text:p>");
    for (index, line) in cell.value.split('\n').enumerate() {
        if index != 0 {
            xml.push_str("<text:line-break/>");
        }
        for (index, part) in line.split('\t').enumerate() {
            if index != 0 {
                xml.push_str("<text:tab/>");
            }
            escape(xml, part)?;
        }
    }
    xml.push_str("</text:p></table:table-cell>");
    Ok(())
}

fn escape(xml: &mut String, text: &str) -> Result<()> {
    for character in text.chars() {
        match character {
            '&' => xml.push_str("&amp;"),
            '<' => xml.push_str("&lt;"),
            '>' => xml.push_str("&gt;"),
            '"' => xml.push_str("&quot;"),
            '\'' => xml.push_str("&apos;"),
            '\t' => xml.push_str("&#x9;"),
            '\n' => xml.push_str("&#xA;"),
            '\r' => xml.push_str("&#xD;"),
            character if character < ' ' || matches!(character, '\u{FFFE}' | '\u{FFFF}') => {
                anyhow::bail!("A cell contains a character unsupported by OpenDocument XML.")
            }
            character => xml.push(character),
        }
    }
    Ok(())
}
