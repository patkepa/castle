mod archive;
mod calculation;
mod library;
mod write;

use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use roxmltree::{Document, Node, ParsingOptions};

pub use calculation::CalculationError;
pub use library::{ManagedSheet, SheetLibrary, SpreadsheetDocument};

pub const MAX_PREVIEW_ROWS: usize = 500;
pub const MAX_PREVIEW_COLUMNS: usize = 64;
const MAX_ARCHIVE_BYTES: usize = 50 * 1024 * 1024;
const MAX_REPEAT: usize = 1_048_576;
const TABLE: &str = "urn:oasis:names:tc:opendocument:xmlns:table:1.0";
const OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SheetCellKind {
    Text,
    Number,
    Currency,
    Percentage,
    Date,
    Time,
    Boolean,
    Formula,
    Error,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SheetCell {
    pub value: String,
    pub kind: SheetCellKind,
    pub formula: Option<String>,
    pub numeric_value: Option<f64>,
    pub currency: Option<String>,
    pub percentage: bool,
    pub typed_value: Option<String>,
    pub calculation_error: Option<CalculationError>,
    formula_from_input: bool,
}

type Cell = Option<Arc<SheetCell>>;
type Row = Arc<[Cell]>;

#[derive(Clone, Debug, PartialEq)]
pub struct Spreadsheet {
    pub name: String,
    pub rows: Vec<Row>,
    pub row_count: usize,
    pub column_count: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SpreadsheetWorkbook {
    pub sheets: Vec<Spreadsheet>,
}

impl SpreadsheetWorkbook {
    pub fn from_ods(bytes: &[u8]) -> Result<Self> {
        ensure!(
            bytes.len() <= MAX_ARCHIVE_BYTES,
            "This spreadsheet exceeds the 50 MiB preview limit."
        );
        Self::from_content_xml(&archive::content_xml(bytes)?)
    }

    fn from_content_xml(content: &str) -> Result<Self> {
        let document = Document::parse_with_options(
            content,
            ParsingOptions {
                nodes_limit: 2_000_000,
                allow_dtd: false,
            },
        )
        .context("Invalid OpenDocument XML.")?;
        let spreadsheet = document
            .descendants()
            .find(|node| node.has_tag_name((OFFICE, "spreadsheet")))
            .context("The ODS file does not contain a spreadsheet.")?;
        let mut budget = archive::MAX_XML_BYTES;
        let sheets = spreadsheet
            .descendants()
            .filter(|table| table.has_tag_name((TABLE, "table")))
            .enumerate()
            .map(|(index, table)| parse_sheet(table, index, &mut budget))
            .collect::<Result<Vec<_>>>()?;
        ensure!(
            !sheets.is_empty(),
            "The ODS file does not contain any sheets."
        );
        let mut workbook = Self { sheets };
        workbook.recalculate();
        Ok(workbook)
    }
}

impl SheetCell {
    pub fn input(&self) -> &str {
        self.formula.as_deref().unwrap_or(&self.value)
    }

    fn from_input(input: &str) -> Option<Self> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return None;
        }
        let formula =
            (trimmed.starts_with('=') || trimmed.starts_with("of:=")).then(|| trimmed.to_owned());
        let numeric_value = trimmed
            .replace(',', ".")
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite());
        let (kind, value) = if formula.is_some() {
            (SheetCellKind::Formula, String::new())
        } else if trimmed.eq_ignore_ascii_case("true") || trimmed.eq_ignore_ascii_case("false") {
            (SheetCellKind::Boolean, trimmed.to_ascii_uppercase())
        } else if numeric_value.is_some() {
            (SheetCellKind::Number, trimmed.to_owned())
        } else {
            (SheetCellKind::Text, input.to_owned())
        };
        Some(Self {
            value,
            kind,
            formula,
            numeric_value,
            currency: None,
            percentage: false,
            typed_value: None,
            calculation_error: None,
            formula_from_input: kind == SheetCellKind::Formula,
        })
    }
}

impl SpreadsheetWorkbook {
    pub fn set_cell(&mut self, tab: usize, row: usize, column: usize, input: &str) -> Result<bool> {
        self.set_cells(tab, &[(row, column, input)])
    }

    pub fn set_cells(&mut self, tab: usize, updates: &[(usize, usize, &str)]) -> Result<bool> {
        for &(row, column, input) in updates {
            ensure!(
                row < MAX_PREVIEW_ROWS
                    && column < MAX_PREVIEW_COLUMNS
                    && input.len() <= archive::MAX_XML_BYTES,
                "This edit exceeds the worksheet preview limits."
            );
        }
        let sheet = self
            .sheets
            .get_mut(tab)
            .context("Worksheet no longer exists.")?;
        let mut changed = false;
        for &(row, column, input) in updates {
            changed |= sheet.set_cell(row, column, input);
        }
        if changed {
            self.recalculate();
        }
        Ok(changed)
    }
}

impl Spreadsheet {
    fn set_cell(&mut self, row: usize, column: usize, input: &str) -> bool {
        let original = self
            .rows
            .get(row)
            .and_then(|row| row.get(column))
            .and_then(Option::as_deref);
        if original.map_or("", SheetCell::input) == input {
            return false;
        }
        let replacement = SheetCell::from_input(input);
        if original.is_none() && replacement.is_none() {
            return false;
        }
        if self.rows.len() <= row {
            self.rows.resize_with(row + 1, Row::default);
        }
        let cells = &mut self.rows[row];
        let value = replacement.map(Arc::new);
        if column < cells.len() {
            Arc::make_mut(cells)[column] = value;
        } else {
            let mut updated = cells.to_vec();
            updated.resize(column + 1, None);
            updated[column] = value;
            *cells = updated.into();
        }
        self.column_count = self.column_count.max(column + 1);
        self.row_count = self.row_count.max(row + 1);
        true
    }
}

fn parse_sheet(table: Node<'_, '_>, index: usize, budget: &mut usize) -> Result<Spreadsheet> {
    let name = table
        .attribute((TABLE, "name"))
        .filter(|name| !name.is_empty())
        .map_or_else(|| format!("Sheet {}", index + 1), str::to_owned);
    let mut sheet = Spreadsheet {
        name,
        rows: Vec::new(),
        row_count: 0,
        column_count: 0,
        truncated: false,
    };
    let mut row_index = 0usize;
    for row in table.descendants().filter(|row| {
        row.has_tag_name((TABLE, "table-row"))
            && row
                .ancestors()
                .find(|ancestor| ancestor.has_tag_name((TABLE, "table")))
                == Some(table)
    }) {
        let end = row_index.saturating_add(repeat(row, TABLE, "number-rows-repeated"));
        let (cells, columns) = parse_row(row, budget)?;
        if columns != 0 {
            sheet.row_count = end;
            sheet.column_count = sheet.column_count.max(columns);
            if row_index < MAX_PREVIEW_ROWS {
                let preview_end = end.min(MAX_PREVIEW_ROWS);
                consume(budget, (preview_end - sheet.rows.len()) * size_of::<Row>())?;
                sheet.rows.resize_with(row_index, Row::default);
                sheet.rows.resize(preview_end, cells.into());
            }
        }
        row_index = end;
    }
    sheet.truncated =
        sheet.row_count > MAX_PREVIEW_ROWS || sheet.column_count > MAX_PREVIEW_COLUMNS;
    Ok(sheet)
}

fn parse_row(row: Node<'_, '_>, budget: &mut usize) -> Result<(Vec<Cell>, usize)> {
    let mut cells = Vec::new();
    let mut column_index = 0usize;
    let mut column_count = 0;
    for element in row.children().filter(|node| {
        node.has_tag_name((TABLE, "table-cell")) || node.has_tag_name((TABLE, "covered-table-cell"))
    }) {
        let end = column_index.saturating_add(repeat(element, TABLE, "number-columns-repeated"));
        if let Some(cell) = parse_cell(element, budget)? {
            column_count = end;
            if column_index < MAX_PREVIEW_COLUMNS {
                let preview_end = end.min(MAX_PREVIEW_COLUMNS);
                consume(budget, (preview_end - cells.len()) * size_of::<Cell>())?;
                cells.resize(column_index, None);
                cells.resize(preview_end, Some(Arc::new(cell)));
            }
        }
        column_index = end;
    }
    Ok((cells, column_count))
}

fn parse_cell(node: Node<'_, '_>, budget: &mut usize) -> Result<Option<SheetCell>> {
    let value_type = node.attribute((OFFICE, "value-type")).unwrap_or_default();
    let formula = node.attribute((TABLE, "formula")).filter(|s| !s.is_empty());
    let mut value = String::new();
    for paragraph in node
        .descendants()
        .filter(|node| node.has_tag_name((TEXT, "p")))
    {
        let mut content = String::new();
        for part in paragraph.descendants().skip(1) {
            if let Some(text) = part.text().filter(|_| part.is_text()) {
                consume(budget, text.len())?;
                content.push_str(text);
            } else if part.has_tag_name((TEXT, "s")) {
                let spaces = repeat(part, TEXT, "c");
                consume(budget, spaces)?;
                content.extend(std::iter::repeat_n(' ', spaces));
            } else if part.has_tag_name((TEXT, "tab")) || part.has_tag_name((TEXT, "line-break")) {
                consume(budget, 1)?;
                content.push(if part.has_tag_name((TEXT, "tab")) {
                    '\t'
                } else {
                    '\n'
                });
            }
        }
        let content = content.trim();
        if !content.is_empty() {
            if !value.is_empty() {
                value.push('\n');
            }
            value.push_str(content);
        }
    }
    let raw_number = node.attribute((OFFICE, "value"));
    if value.is_empty() {
        let fallback = match value_type {
            "date" => node.attribute((OFFICE, "date-value")),
            "time" => node.attribute((OFFICE, "time-value")),
            "string" => node.attribute((OFFICE, "string-value")),
            "boolean" => match node.attribute((OFFICE, "boolean-value")) {
                Some("true") => Some("TRUE"),
                Some("false") => Some("FALSE"),
                _ => None,
            },
            _ => raw_number,
        };
        value.push_str(
            fallback
                .or(formula.map(|s| s.strip_prefix("of:").unwrap_or(s)))
                .unwrap_or_default(),
        );
    }
    if value.is_empty() && formula.is_none() {
        return Ok(None);
    }
    let kind = if formula.is_some() {
        SheetCellKind::Formula
    } else {
        match value_type {
            "float" => SheetCellKind::Number,
            "currency" => SheetCellKind::Currency,
            "percentage" => SheetCellKind::Percentage,
            "date" => SheetCellKind::Date,
            "time" => SheetCellKind::Time,
            "boolean" => SheetCellKind::Boolean,
            "error" => SheetCellKind::Error,
            _ => SheetCellKind::Text,
        }
    };
    Ok(Some(SheetCell {
        value,
        kind,
        formula: formula.map(str::to_owned),
        numeric_value: raw_number
            .and_then(|number| number.parse::<f64>().ok())
            .filter(|number| number.is_finite()),
        currency: node.attribute((OFFICE, "currency")).map(str::to_owned),
        percentage: value_type == "percentage",
        typed_value: match value_type {
            "date" => node.attribute((OFFICE, "date-value")).map(str::to_owned),
            "time" => node.attribute((OFFICE, "time-value")).map(str::to_owned),
            "boolean" => node.attribute((OFFICE, "boolean-value")).map(str::to_owned),
            _ => None,
        },
        calculation_error: None,
        formula_from_input: false,
    }))
}

fn consume(budget: &mut usize, bytes: usize) -> Result<()> {
    *budget = budget
        .checked_sub(bytes)
        .context("Expanded spreadsheet content exceeds the preview limit.")?;
    Ok(())
}

fn repeat(node: Node<'_, '_>, ns: &str, attribute: &str) -> usize {
    node.attribute((ns, attribute))
        .and_then(|value| value.parse::<i64>().ok())
        .unwrap_or(1)
        .clamp(1, MAX_REPEAT as i64) as usize
}

pub fn spreadsheet_column_label(mut column: usize) -> String {
    let mut label = Vec::new();
    loop {
        label.push(b'A' + (column % 26) as u8);
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    label.reverse();
    String::from_utf8(label).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::{fs, io::Write};

    use flate2::{Compression, write::DeflateEncoder};

    use super::*;

    const FIXTURE: &str = r#"<office:document-content
      xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
      xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
      xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0">
      <office:body><office:spreadsheet>
        <table:table table:name="Budget &amp; Plan">
          <table:table-header-rows><table:table-row>
            <table:table-cell><text:p>Line<text:s text:c="2"/>Item</text:p></table:table-cell>
            <table:table-cell office:value-type="percentage" office:value="0.5"
                table:formula="of:=1/2"><text:p>50%</text:p></table:table-cell>
          </table:table-row></table:table-header-rows>
          <table:table-row table:number-rows-repeated="550">
            <table:table-cell table:number-columns-repeated="2"/>
            <table:table-cell table:number-columns-repeated="70"
                office:value-type="boolean" office:boolean-value="true"/>
          </table:table-row>
          <table:table-row table:number-rows-repeated="1048576"><table:table-cell/></table:table-row>
        </table:table>
        <table:table table:name="Dates">
          <table:table-row><table:table-cell office:value-type="date" office:date-value="2026-12-01"/></table:table-row>
        </table:table>
      </office:spreadsheet></office:body>
    </office:document-content>"#;

    fn archive_for(xml: &str, deflate: bool) -> Vec<u8> {
        fn set_u16(bytes: &mut [u8], offset: usize, value: u16) {
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        fn set_u32(bytes: &mut [u8], offset: usize, value: u32) {
            bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
        }
        let name = b"content.xml";
        let method = if deflate { 8 } else { 0 };
        let content = if deflate {
            let mut encoder = DeflateEncoder::new(Vec::new(), Compression::fast());
            encoder.write_all(xml.as_bytes()).unwrap();
            encoder.finish().unwrap()
        } else {
            xml.as_bytes().to_vec()
        };
        let mut bytes = vec![0; 30];
        bytes[..4].copy_from_slice(b"PK\x03\x04");
        set_u16(&mut bytes, 8, method);
        set_u16(&mut bytes, 26, name.len() as u16);
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&content);
        let offset = bytes.len() as u32;
        let mut central = [0; 46];
        central[..4].copy_from_slice(b"PK\x01\x02");
        set_u16(&mut central, 10, method);
        set_u32(&mut central, 16, crc32fast::hash(xml.as_bytes()));
        set_u32(&mut central, 20, content.len() as u32);
        set_u32(&mut central, 24, xml.len() as u32);
        set_u16(&mut central, 28, name.len() as u16);
        bytes.extend_from_slice(&central);
        bytes.extend_from_slice(name);
        let mut footer = [0; 22];
        footer[..4].copy_from_slice(b"PK\x05\x06");
        set_u16(&mut footer, 8, 1);
        set_u16(&mut footer, 10, 1);
        set_u32(&mut footer, 12, 46 + name.len() as u32);
        set_u32(&mut footer, 16, offset);
        bytes.extend_from_slice(&footer);
        bytes
    }

    #[test]
    fn reads_stored_and_compressed_workbooks_with_bounded_repeats() {
        for deflate in [false, true] {
            let workbook = SpreadsheetWorkbook::from_ods(&archive_for(FIXTURE, deflate)).unwrap();
            let sheet = &workbook.sheets[0];
            assert_eq!(sheet.name, "Budget & Plan");
            assert_eq!((sheet.row_count, sheet.column_count), (551, 72));
            assert!(sheet.truncated);
            assert_eq!(sheet.rows.len(), MAX_PREVIEW_ROWS);
            assert_eq!(sheet.rows[1].len(), MAX_PREVIEW_COLUMNS);
            assert!(Arc::ptr_eq(&sheet.rows[1], &sheet.rows[499]));
            assert!(sheet.rows[1][0].is_none());
            assert_eq!(sheet.rows[1][2].as_ref().unwrap().value, "TRUE");
            assert_eq!(sheet.rows[0][0].as_ref().unwrap().value, "Line  Item");
            let formula = sheet.rows[0][1].as_ref().unwrap();
            assert_eq!(formula.formula.as_deref(), Some("of:=1/2"));
            assert_eq!(formula.numeric_value, Some(0.5));
            assert!(formula.percentage);
            assert_eq!(
                workbook.sheets[1].rows[0][0].as_ref().unwrap().value,
                "2026-12-01"
            );
        }
    }

    #[test]
    fn rejects_corrupted_archive_and_invalid_xml() {
        let mut archive = archive_for(FIXTURE, false);
        archive[41] ^= 0x10;
        assert!(
            SpreadsheetWorkbook::from_ods(&archive)
                .unwrap_err()
                .to_string()
                .contains("damaged")
        );
        assert!(SpreadsheetWorkbook::from_ods(&archive_for("<not-closed>", true)).is_err());
        assert!(SpreadsheetWorkbook::from_ods(b"invalid archive").is_err());
    }

    #[test]
    fn managed_and_local_reads_share_the_ods_format_and_reject_bad_paths() {
        let root = tempfile::tempdir().unwrap();
        let library = SheetLibrary::new(root.path());
        assert!(library.list().unwrap().is_empty());
        let folder = root.path().join("sheets/Planning");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("Budget.ODS");
        fs::write(&path, archive_for(FIXTURE, true)).unwrap();
        fs::write(folder.join(".hidden.ods"), []).unwrap();
        fs::write(folder.join("ignore.txt"), []).unwrap();
        let catalog = library.list().unwrap();
        assert_eq!(catalog.len(), 1);
        assert_eq!(catalog[0].relative_path, "Planning/Budget.ODS");
        let managed = library.read(&catalog[0].relative_path).unwrap();
        let local = SpreadsheetDocument::open_local(&path).unwrap();
        assert_eq!(managed.revision, local.revision);
        assert_eq!(managed.workbook, local.workbook);
        assert!(library.read("../Planning/Budget.ODS").is_err());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&folder, root.path().join("sheets/linked")).unwrap();
            assert!(library.read("linked/Budget.ODS").is_err());
            assert_eq!(library.list().unwrap().len(), 1);
        }
    }

    #[test]
    fn edited_workbooks_roundtrip_formulas_and_typed_values() {
        let mut workbook = SpreadsheetWorkbook::from_content_xml(FIXTURE).unwrap();
        assert!(workbook.to_ods().is_err());
        workbook.sheets.remove(0);
        assert!(workbook.set_cell(0, 0, 1, "<budget & travel>").unwrap());
        assert!(workbook.set_cell(0, 1, 0, "4,5").unwrap());
        assert!(workbook.set_cell(0, 1, 1, "=A2*2").unwrap());
        assert!(workbook.set_cell(0, 2, 0, "false").unwrap());
        assert!(!workbook.set_cell(0, 2, 0, "FALSE").unwrap());
        assert!(workbook.set_cell(0, 0, 2, "erase me").unwrap());
        assert!(workbook.set_cell(0, 0, 2, "").unwrap());
        let bytes = workbook.to_ods().unwrap();
        let reread = SpreadsheetWorkbook::from_ods(&bytes).unwrap();
        let rows = &reread.sheets[0].rows;
        let date = rows[0][0].as_ref().unwrap();
        assert_eq!(date.kind, SheetCellKind::Date);
        assert_eq!(date.typed_value.as_deref(), Some("2026-12-01"));
        assert_eq!(rows[0][1].as_ref().unwrap().value, "<budget & travel>");
        assert_eq!(rows[1][0].as_ref().unwrap().numeric_value, Some(4.5));
        assert_eq!(rows[1][1].as_ref().unwrap().input(), "of:=A2*2");
        assert_eq!(rows[2][0].as_ref().unwrap().value, "FALSE");
        assert!(rows[0].get(2).is_none());
    }

    #[test]
    fn managed_saves_check_revisions_and_local_exports_preserve_the_original() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("sheets")).unwrap();
        let source = root.path().join("sheets/Report.ods");
        let archive = archive_for(FIXTURE, true);
        fs::write(&source, &archive).unwrap();
        let library = SheetLibrary::new(root.path());
        let document = library.read("Report.ods").unwrap();

        let copy = root.path().join("Export.ods");
        document.export(&copy, false, None).unwrap();
        assert_eq!(fs::read(&copy).unwrap(), archive);
        let mut edited = document.workbook.clone();
        edited.sheets.remove(0);
        edited.set_cell(0, 0, 1, "Paid").unwrap();
        let saved = library
            .save("Report.ods", &document.revision, &edited)
            .unwrap();
        let after_save = fs::read(&source).unwrap();
        assert_ne!(saved.revision, document.revision);
        assert_eq!(library.read("Report.ods").unwrap().workbook, saved.workbook);
        assert!(
            library
                .save("Report.ods", &document.revision, &edited)
                .is_err()
        );
        assert!(
            document
                .export(&source, false, Some(&document.revision))
                .is_err()
        );
        assert_eq!(fs::read(&source).unwrap(), after_save);
    }

    #[test]
    fn batch_updates_validate_before_mutating_and_recalculate_as_a_group() {
        let mut workbook = SpreadsheetWorkbook::from_content_xml(FIXTURE).unwrap();
        let original = workbook.clone();
        let out_of_bounds = [(0, 0, "31"), (MAX_PREVIEW_ROWS, 1, "invalid")];
        assert!(workbook.set_cells(1, &out_of_bounds).is_err());
        assert_eq!(workbook, original);

        assert!(
            workbook
                .set_cells(1, &[(0, 1, "=A1*2"), (0, 0, "21")])
                .unwrap()
        );
        assert_eq!(
            workbook.sheets[1].rows[0][1].as_deref().unwrap().value,
            "42"
        );
        assert!(
            !workbook
                .set_cells(1, &[(0, 0, "21"), (0, 1, "=A1*2")])
                .unwrap()
        );
    }

    #[test]
    fn edited_truncated_preview_exports_without_overwriting_the_source() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("Source.ods");
        let preview = folder.path().join("Preview.ods");
        let archive = archive_for(FIXTURE, true);
        fs::write(&path, &archive).unwrap();
        let mut document = SpreadsheetDocument::open_local(&path).unwrap();
        assert!(document.workbook.is_truncated());
        document.workbook.set_cell(0, 0, 0, "Edited").unwrap();
        assert!(
            document
                .export(&path, true, Some(&document.revision))
                .is_err()
        );
        assert_eq!(fs::read(path).unwrap(), archive);
        let saved = document.export(&preview, true, None).unwrap();
        assert!(!saved.workbook.is_truncated());
        assert_eq!(saved.workbook.sheets[0].row_count, MAX_PREVIEW_ROWS);
        assert_eq!(
            saved.workbook.sheets[0].rows[0][0]
                .as_deref()
                .unwrap()
                .value,
            "Edited"
        );
    }

    #[test]
    fn column_labels_continue_beyond_z() {
        assert_eq!(spreadsheet_column_label(0), "A");
        assert_eq!(spreadsheet_column_label(25), "Z");
        assert_eq!(spreadsheet_column_label(26), "AA");
        assert_eq!(spreadsheet_column_label(701), "ZZ");
        assert_eq!(spreadsheet_column_label(702), "AAA");
    }
}
