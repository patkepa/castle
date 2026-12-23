use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, LazyLock},
};

use regex::Regex;

use super::{SheetCell, Spreadsheet, SpreadsheetWorkbook};

const MAX_NESTING: usize = 96;
const MAX_CELL_VISITS: usize = 4_000_000;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CalculationError {
    Cycle,
    DivideByZero,
    InvalidFormula,
    InvalidReference,
    InvalidNumber,
    UnknownFunction,
}

impl CalculationError {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cycle => "#CYCLE!",
            Self::DivideByZero => "#DIV/0!",
            Self::InvalidFormula => "#ERROR!",
            Self::InvalidReference => "#REF!",
            Self::InvalidNumber => "#NUM!",
            Self::UnknownFunction => "#NAME?",
        }
    }
}

use CalculationError::*;

type Number = Result<f64, CalculationError>;

#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
struct Address {
    sheet: usize,
    row: usize,
    column: usize,
}

impl Address {
    fn new(sheet: usize, row: usize, column: usize) -> Self {
        Self { sheet, row, column }
    }
}

struct Evaluation<'a> {
    sheets: &'a [Spreadsheet],
    results: HashMap<Address, Number>,
    pending: HashSet<Address>,
    visits: usize,
}

impl SpreadsheetWorkbook {
    pub fn recalculate(&mut self) {
        let mut evaluation = Evaluation {
            sheets: &self.sheets,
            results: HashMap::new(),
            pending: HashSet::new(),
            visits: 0,
        };
        for (tab, sheet) in self.sheets.iter().enumerate() {
            for (row, cells) in sheet.rows.iter().enumerate() {
                for (column, cell) in cells.iter().enumerate() {
                    if cell.as_ref().is_some_and(|cell| cell.formula.is_some()) {
                        let address = Address::new(tab, row + 1, column + 1);
                        let result = evaluation.value(address, 0);
                        evaluation.results.entry(address).or_insert(result);
                    }
                }
            }
        }
        let results = evaluation.results;
        for (address, result) in results {
            let row = &mut self.sheets[address.sheet].rows[address.row - 1];
            let column = address.column - 1;
            let Some(current) = &row[column] else {
                continue;
            };
            let (value, numeric, error) = match result {
                Ok(value) => (
                    display_number(value, current),
                    value.is_finite().then_some(value),
                    None,
                ),
                Err(error) if !current.formula_from_input && !current.value.is_empty() => {
                    (current.value.clone(), current.numeric_value, Some(error))
                }
                Err(error) => (error.label().into(), None, Some(error)),
            };
            if current.value != value
                || current.numeric_value != numeric
                || current.calculation_error != error
            {
                let cell = Arc::make_mut(
                    Arc::make_mut(row)[column]
                        .as_mut()
                        .expect("formula cell still exists"),
                );
                cell.value = value;
                cell.numeric_value = numeric;
                cell.calculation_error = error;
            }
        }
    }
}

impl Evaluation<'_> {
    fn value(&mut self, address: Address, depth: usize) -> Number {
        if let Some(result) = self.results.get(&address) {
            return *result;
        }
        if self.pending.contains(&address) {
            return Err(Cycle);
        }
        self.visits += 1;
        if depth >= MAX_NESTING || self.visits > MAX_CELL_VISITS {
            return Err(InvalidFormula);
        }
        let Some(cell) = address
            .row
            .checked_sub(1)
            .zip(address.column.checked_sub(1))
            .and_then(|(row, column)| {
                self.sheets
                    .get(address.sheet)?
                    .rows
                    .get(row)?
                    .get(column)?
                    .as_ref()
            })
        else {
            return Ok(0.);
        };
        let Some(formula) = &cell.formula else {
            return Ok(numeric_cell(cell));
        };
        if formula.len() > 65_536 {
            return Err(InvalidFormula);
        }
        self.pending.insert(address);
        let source = normalize(formula);
        let mut parser = Parser {
            remaining: &source,
            sheet: address.sheet,
            evaluation: self,
        };
        let result = parser.expression(depth).and_then(|value| {
            parser
                .remaining
                .trim()
                .is_empty()
                .then_some(value)
                .ok_or(InvalidFormula)
        });
        self.pending.remove(&address);
        self.results.insert(address, result);
        result
    }

    fn reference(&self, source: &str, default_sheet: usize) -> Option<Address> {
        let (sheet, label) = if let Some((sheet, label)) = source.rsplit_once('.') {
            let name = sheet
                .strip_prefix('\'')
                .and_then(|name| name.strip_suffix('\''))
                .unwrap_or(sheet);
            (
                self.sheets.iter().position(|sheet| sheet.name == name)?,
                label,
            )
        } else {
            (default_sheet, source)
        };
        let split = label.find(|character: char| character.is_ascii_digit())?;
        let (column, row) = label.split_at(split);
        if column.is_empty() || !column.bytes().all(|byte| byte.is_ascii_alphabetic()) {
            return None;
        }
        if !row.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        let row = row.parse::<usize>().unwrap_or(usize::MAX);
        let column = column.bytes().fold(0usize, |value, byte| {
            value
                .saturating_mul(26)
                .saturating_add((byte.to_ascii_uppercase() - b'A' + 1) as usize)
        });
        Some(Address::new(sheet, row, column))
    }
}

static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]+)\]").unwrap());
static LOCAL_REF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)(^|[^A-Z0-9_'.])\.([A-Z]+[0-9]+)").unwrap());
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:e[+-]?[0-9]+)?").unwrap());
static IDENTIFIER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:'[^']+'|[A-Za-z_][A-Za-z0-9_]*)(?:\.[A-Za-z_][A-Za-z0-9_]*)?").unwrap()
});

fn normalize(formula: &str) -> String {
    let source = formula.trim();
    let source = if source
        .get(..3)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("of:"))
    {
        &source[3..]
    } else {
        source
    };
    let source = source.strip_prefix('=').unwrap_or(source);
    let source = BRACKETS
        .replace_all(source, "$1")
        .replace('$', "")
        .replace(';', ",");
    LOCAL_REF.replace_all(&source, "$1$2").into_owned()
}

struct Parser<'s, 'e, 'w> {
    remaining: &'s str,
    sheet: usize,
    evaluation: &'e mut Evaluation<'w>,
}

impl<'s> Parser<'s, '_, '_> {
    fn expression(&mut self, depth: usize) -> Number {
        if depth >= MAX_NESTING {
            return Err(InvalidFormula);
        }
        let mut value = self.term(depth)?;
        loop {
            if self.consume("+") {
                value += self.term(depth)?;
            } else if self.consume("-") {
                value -= self.term(depth)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn term(&mut self, depth: usize) -> Number {
        let mut value = self.power(depth)?;
        loop {
            if self.consume("*") {
                value *= self.power(depth)?;
            } else if self.consume("/") {
                value /= nonzero(self.power(depth)?)?;
            } else if self.consume("%") {
                value %= nonzero(self.power(depth)?)?;
            } else {
                return Ok(value);
            }
        }
    }

    fn power(&mut self, depth: usize) -> Number {
        let first = self.unary(depth)?;
        if !self.consume("^") {
            return Ok(first);
        }
        let mut powers = vec![first];
        loop {
            powers.push(self.unary(depth)?);
            if !self.consume("^") {
                break;
            }
        }
        let last = powers.pop().unwrap_or_default();
        Ok(powers
            .into_iter()
            .rev()
            .fold(last, |exponent, base| base.powf(exponent)))
    }

    fn unary(&mut self, depth: usize) -> Number {
        let mut negative = false;
        loop {
            if self.consume("-") {
                negative = !negative;
            } else if !self.consume("+") {
                break;
            }
        }
        self.primary(depth)
            .map(|value| if negative { -value } else { value })
    }

    fn primary(&mut self, depth: usize) -> Number {
        if self.consume("(") {
            let value = self.expression(depth + 1)?;
            self.expect(")")?;
            return Ok(value);
        }
        if let Some(number) = self.read(&NUMBER) {
            return number.parse().map_err(|_| InvalidNumber);
        }
        let identifier = self.read(&IDENTIFIER).ok_or(InvalidFormula)?;
        if self.consume("(") {
            return self.function(identifier, depth + 1);
        }
        let reference = self
            .evaluation
            .reference(identifier, self.sheet)
            .ok_or(InvalidReference)?;
        self.evaluation.value(reference, depth + 1)
    }

    fn function(&mut self, name: &str, depth: usize) -> Number {
        if depth >= MAX_NESTING {
            return Err(InvalidFormula);
        }
        let mut arguments = Arguments::default();
        if !self.consume(")") {
            loop {
                self.argument(depth, &mut arguments)?;
                if !self.consume(",") {
                    break;
                }
            }
            self.expect(")")?;
        }
        arguments.calculate(name)
    }

    fn argument(
        &mut self,
        depth: usize,
        arguments: &mut Arguments,
    ) -> Result<(), CalculationError> {
        let saved = self.remaining;
        if let Some(start) = self.read(&IDENTIFIER)
            && self.consume(":")
        {
            let end = self.read(&IDENTIFIER).ok_or(InvalidReference)?;
            let start = self
                .evaluation
                .reference(start, self.sheet)
                .ok_or(InvalidReference)?;
            let end = self
                .evaluation
                .reference(end, start.sheet)
                .ok_or(InvalidReference)?;
            return self.range(start, end, depth, arguments);
        }
        self.remaining = saved;
        arguments.push(self.expression(depth)?);
        Ok(())
    }

    fn range(
        &mut self,
        a: Address,
        b: Address,
        depth: usize,
        arguments: &mut Arguments,
    ) -> Result<(), CalculationError> {
        if a.sheet != b.sheet {
            return Err(InvalidReference);
        }
        let (top, bottom) = (a.row.min(b.row), a.row.max(b.row));
        let (left, right) = (a.column.min(b.column), a.column.max(b.column));
        let width = right.saturating_sub(left).saturating_add(1);
        let end = bottom.min(self.evaluation.sheets[a.sheet].rows.len());
        let mut row = top;
        if row == 0 {
            arguments.zeros(width);
            row = 1;
        }
        for index in row..=end {
            let row_length = self.evaluation.sheets[a.sheet].rows[index - 1].len();
            let last = right.min(row_length);
            for column in left..=last {
                arguments.push(
                    self.evaluation
                        .value(Address::new(a.sheet, index, column), depth + 1)?,
                );
            }
            let visited = if left <= last { last - left + 1 } else { 0 };
            arguments.zeros(width - visited);
        }
        let blank_start = row.max(end.saturating_add(1));
        if blank_start <= bottom {
            arguments.zeros(width.saturating_mul(bottom - blank_start + 1));
        }
        Ok(())
    }

    fn consume(&mut self, token: &str) -> bool {
        self.remaining = self.remaining.trim_start();
        if let Some(rest) = self.remaining.strip_prefix(token) {
            self.remaining = rest;
            true
        } else {
            false
        }
    }

    fn expect(&mut self, token: &str) -> Result<(), CalculationError> {
        self.consume(token).then_some(()).ok_or(InvalidFormula)
    }

    fn read(&mut self, pattern: &Regex) -> Option<&'s str> {
        self.remaining = self.remaining.trim_start();
        let token = pattern.find(self.remaining)?.as_str();
        self.remaining = &self.remaining[token.len()..];
        Some(token)
    }
}

#[derive(Default)]
struct Arguments {
    first: [f64; 2],
    count: usize,
    sum: f64,
    min: f64,
    max: f64,
}

impl Arguments {
    fn push(&mut self, value: f64) {
        if let Some(first) = self.first.get_mut(self.count) {
            *first = value;
        }
        if self.count == 0 {
            self.min = value;
            self.max = value;
        } else {
            self.min = if self.min.is_nan() || value.is_nan() {
                f64::NAN
            } else {
                self.min.min(value)
            };
            self.max = if self.max.is_nan() || value.is_nan() {
                f64::NAN
            } else {
                self.max.max(value)
            };
        }
        self.count = self.count.saturating_add(1);
        self.sum += value;
    }

    fn zeros(&mut self, count: usize) {
        if count > 0 {
            self.push(0.);
            self.count = self.count.saturating_add(count - 1);
        }
    }

    fn calculate(self, name: &str) -> Number {
        let [first, second] = self.first;
        match name.to_ascii_uppercase().as_str() {
            "SUM" => Ok(self.sum),
            "AVERAGE" => Ok(if self.count == 0 {
                0.
            } else {
                self.sum / self.count as f64
            }),
            "MIN" => Ok(self.min),
            "MAX" => Ok(self.max),
            "COUNT" => Ok(self.count as f64),
            "ABS" if self.count == 1 => finite(first.abs()),
            "SQRT" if self.count == 1 => finite(first.sqrt()),
            "POWER" if self.count == 2 => finite(first.powf(second)),
            "MOD" if self.count == 2 => finite(first % nonzero(second)?),
            "ROUND" if (1..=2).contains(&self.count) => {
                let factor = 10_f64.powf(second);
                let scaled = (first + f64::EPSILON) * factor;
                let floor = scaled.floor();
                let rounded = if scaled - floor >= 0.5 {
                    floor + 1.
                } else {
                    floor
                };
                Ok(rounded / factor)
            }
            "ABS" | "SQRT" | "POWER" | "MOD" | "ROUND" => Err(InvalidFormula),
            _ => Err(UnknownFunction),
        }
    }
}

fn finite(number: f64) -> Number {
    number.is_finite().then_some(number).ok_or(InvalidNumber)
}

fn nonzero(number: f64) -> Number {
    (number != 0.).then_some(number).ok_or(DivideByZero)
}

fn numeric_cell(cell: &SheetCell) -> f64 {
    cell.numeric_value.unwrap_or_else(|| {
        let value: String = cell
            .value
            .chars()
            .filter(|ch| ch.is_ascii_digit() || "eE+.-".contains(*ch))
            .collect();
        value
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite())
            .unwrap_or_default()
    })
}

fn display_number(value: f64, cell: &SheetCell) -> String {
    if let Some(currency) = &cell.currency {
        let symbol = match currency.as_str() {
            "USD" => "$",
            "EUR" => "€",
            "GBP" => "£",
            "JPY" => "¥",
            "CNY" => "CN¥",
            "CAD" => "CA$",
            "AUD" => "A$",
            "NZD" => "NZ$",
            "HKD" => "HK$",
            "KRW" => "₩",
            "TWD" => "NT$",
            "INR" => "₹",
            "PHP" => "₱",
            "BRL" => "R$",
            "ILS" => "₪",
            _ => currency,
        };
        let separator = if symbol == currency { "\u{a0}" } else { "" };
        let sign = if value.is_sign_negative() { "-" } else { "" };
        return format!(
            "{sign}{symbol}{separator}{}",
            grouped(value.abs(), 2, false)
        );
    }
    if cell.percentage {
        return format!("{}%", grouped(value * 100., 2, true));
    }
    if value == 0. {
        return "0".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    if value.abs() >= 1e21 {
        let text = format!("{value:e}");
        return text.replace("e", "e+");
    }
    if value.fract() == 0. {
        return value.to_string();
    }
    let display = format!("{value:.12}");
    let Ok(rounded) = display.parse::<f64>() else {
        return display;
    };
    if rounded == 0. {
        "0".into()
    } else if rounded.abs() < 1e-6 {
        format!("{rounded:e}")
    } else {
        rounded.to_string()
    }
}

fn grouped(value: f64, decimals: usize, trim: bool) -> String {
    if !value.is_finite() {
        return match value {
            f64::INFINITY => "∞".into(),
            f64::NEG_INFINITY => "-∞".into(),
            _ => "NaN".into(),
        };
    }
    // Intl's en-US formatting rounds midpoint values away from zero.
    let scale = 10_f64.powi(decimals as i32);
    let scaled = value.abs() * scale;
    let rounded = if scaled.is_finite() {
        scaled.round() / scale
    } else {
        value.abs()
    };
    let number = format!("{rounded:.decimals$}");
    let number = if trim {
        number.trim_end_matches('0').trim_end_matches('.')
    } else {
        number.as_str()
    };
    let (whole, fraction) = number.split_once('.').unwrap_or((number, ""));
    let mut formatted = String::new();
    if value.is_sign_negative() {
        formatted.push('-');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index != 0 && (whole.len() - index).is_multiple_of(3) {
            formatted.push(',');
        }
        formatted.push(digit);
    }
    if !fraction.is_empty() {
        formatted.push('.');
        formatted.push_str(fraction);
    }
    formatted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheets::{OFFICE, TABLE, TEXT};

    fn workbook(tabs: &[&str]) -> SpreadsheetWorkbook {
        SpreadsheetWorkbook {
            sheets: tabs
                .iter()
                .map(|name| Spreadsheet {
                    name: (*name).into(),
                    rows: Vec::new(),
                    row_count: 0,
                    column_count: 0,
                    truncated: false,
                })
                .collect(),
        }
    }

    fn result(workbook: &SpreadsheetWorkbook, tab: usize, row: usize, column: usize) -> &SheetCell {
        workbook.sheets[tab].rows[row][column].as_deref().unwrap()
    }

    #[test]
    fn calculates_editor_formulas_and_propagates_changes() {
        let mut book = workbook(&["Summary"]);
        for (row, column, input) in [
            (0, 0, "10"),
            (0, 1, "5"),
            (1, 0, "2"),
            (1, 1, "3"),
            (0, 2, "=A1+B1*2"),
            (0, 3, "=SUM(A1:C1)"),
            (1, 2, "=AVERAGE(A1:B2)"),
            (1, 3, "=ROUND(POWER(B1,2)/3,2)"),
        ] {
            book.set_cell(0, row, column, input).unwrap();
        }
        assert_eq!(result(&book, 0, 0, 2).value, "20");
        assert_eq!(result(&book, 0, 0, 3).value, "35");
        assert_eq!(result(&book, 0, 1, 2).value, "5");
        assert_eq!(result(&book, 0, 1, 3).value, "8.33");
        book.set_cell(0, 0, 0, "6").unwrap();
        assert_eq!(result(&book, 0, 0, 3).value, "27");
        assert_eq!(result(&book, 0, 1, 2).numeric_value, Some(4.));
    }

    #[test]
    fn handles_openformula_references_and_bounded_sparse_ranges() {
        let mut book = workbook(&["Summary", "Sales 2026"]);
        book.set_cell(1, 0, 0, "3").unwrap();
        book.set_cell(1, 1, 0, "2").unwrap();
        for (row, input, display) in [
            (0, "of:=SUM(['Sales 2026'.$A$1:.$A$2];ABS(-4))", "9"),
            (1, "=SQRT(9)+MOD(5,2)+2^3^2", "516"),
            (2, "=MIN(2,3)+MAX(5,-9)", "7"),
            (3, "=COUNT(A1000:A1048576)", "1047577"),
            (4, "=SUM(.A1:.A2)", "525"),
            (5, "=1/10000000000", "1e-10"),
        ] {
            book.set_cell(0, row, 0, input).unwrap();
            assert_eq!(result(&book, 0, row, 0).value, display, "{input}");
        }
    }

    #[test]
    fn reports_errors_recovers_after_edits_and_bounds_formula_depth() {
        let mut book = workbook(&["Errors"]);
        for (row, input, error) in [
            (0, "=B1", None),
            (1, "=1/0", Some(DivideByZero)),
            (2, "=SQRT(-2)", Some(InvalidNumber)),
            (3, "=UNKNOWN(1)", Some(UnknownFunction)),
            (4, "=SUM(Missing!A1)", Some(InvalidReference)),
            (5, "=A2+5", Some(DivideByZero)),
            (6, "=SUM(1,)", Some(InvalidFormula)),
        ] {
            book.set_cell(0, row, 0, input).unwrap();
            assert_eq!(result(&book, 0, row, 0).calculation_error, error, "{input}");
        }
        book.set_cell(0, 0, 1, "=A1").unwrap();
        assert_eq!(result(&book, 0, 0, 0).value, "#CYCLE!");
        assert_eq!(result(&book, 0, 0, 1).value, "#CYCLE!");
        book.set_cell(0, 0, 1, "9").unwrap();
        assert_eq!(result(&book, 0, 0, 0).value, "9");
        let nested = format!("={}1{}", "(".repeat(120), ")".repeat(120));
        book.set_cell(0, 7, 0, &nested).unwrap();
        assert_eq!(
            result(&book, 0, 7, 0).calculation_error,
            Some(InvalidFormula)
        );
    }

    #[test]
    fn preserves_unsupported_cached_results_and_formats_calculated_cells() {
        let xml = format!(
            r#"<office:document-content xmlns:office="{OFFICE}" xmlns:table="{TABLE}" xmlns:text="{TEXT}">
            <office:body><office:spreadsheet><table:table table:name="Results"><table:table-row>
            <table:table-cell table:formula="of:=UNKNOWN()" office:value-type="float" office:value="42"><text:p>42</text:p></table:table-cell>
            <table:table-cell table:formula="of:=1/8" office:value-type="percentage" office:value="0"/>
            <table:table-cell table:formula="of:=-1200/2" office:value-type="currency" office:currency="EUR" office:value="0"/>
            </table:table-row></table:table></office:spreadsheet></office:body></office:document-content>"#
        );
        let book = SpreadsheetWorkbook::from_content_xml(&xml).unwrap();
        assert_eq!(result(&book, 0, 0, 0).value, "42");
        assert_eq!(
            result(&book, 0, 0, 0).calculation_error,
            Some(UnknownFunction)
        );
        assert_eq!(result(&book, 0, 0, 1).value, "12.5%");
        assert_eq!(result(&book, 0, 0, 2).value, "-€600.00");
        let reopened = SpreadsheetWorkbook::from_ods(&book.to_ods().unwrap()).unwrap();
        assert_eq!(reopened, book);
    }
}
