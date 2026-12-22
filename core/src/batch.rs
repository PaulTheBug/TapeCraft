//! Printing several labels in one go: copies, numbered series and lists.
//!
//! A series is a table of values. Each row makes one label, on which `{1}`
//! stands for the first column, `{2}` for the second and so on.

use crate::label::Label;
use serde::{Deserialize, Serialize};

/// Most labels one job may print, copies included.
pub const MAX_LABELS: usize = 200;
/// Placeholder for the first (and often only) value of a row.
pub const PLACEHOLDER: &str = "{1}";

/// The values of one label. Empty for a label that is printed as it is.
pub type Row = Vec<String>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Source {
    /// The label as designed, without placeholders.
    Single,
    /// `from` to `to`, as typed; leading zeros in `from` set the width.
    Numbers { from: String, to: String },
    /// One label per line of CSV (or plain) text.
    List { text: String, header: bool },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Batch {
    pub copies: usize,
    pub source: Source,
}

impl Default for Batch {
    fn default() -> Self {
        Self { copies: 1, source: Source::Single }
    }
}

impl Batch {
    /// The values for each distinct label, or why this batch cannot be printed.
    pub fn rows(&self, label: &Label) -> Result<Vec<Row>, String> {
        let rows = match &self.source {
            Source::Single => vec![Row::new()],
            Source::Numbers { from, to } => numbers(from, to)?,
            Source::List { text, header } => list(text, *header)?,
        };
        let total = rows.len().saturating_mul(self.copies.max(1));
        if total > MAX_LABELS {
            return Err(format!("That makes {total} labels; at most {MAX_LABELS} can be printed at once."));
        }
        if self.source != Source::Single {
            let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
            let used: Vec<usize> = texts(label).iter().flat_map(|t| pieces(t)).filter_map(|(_, column)| column).collect();
            if used.is_empty() {
                return Err(format!("Put {PLACEHOLDER} into the text where the values should go."));
            }
            if let Some(missing) = used.iter().find(|&&c| c > columns) {
                return Err(format!("The label uses {{{missing}}}, but the values only have {columns} column(s)."));
            }
        }
        for (i, row) in rows.iter().enumerate() {
            fill(label, row).check().map_err(|e| numbered(i, rows.len(), e))?;
        }
        Ok(rows)
    }

    /// Something about the printed labels the user should know, but may accept.
    pub fn warning(&self, label: &Label, rows: &[Row]) -> Option<String> {
        rows.iter().enumerate().find_map(|(i, row)| fill(label, row).warning().map(|w| numbered(i, rows.len(), w)))
    }
}

/// Says which label of a series a message is about.
pub fn numbered(index: usize, count: usize, message: String) -> String {
    if count > 1 { format!("Label {}: {message}", index + 1) } else { message }
}

/// The label with its placeholders replaced by the values of `row`.
pub fn fill(label: &Label, row: &[String]) -> Label {
    let mut filled = label.clone();
    if row.is_empty() {
        return filled;
    }
    for text in [&mut filled.line1, &mut filled.line2, &mut filled.barcode] {
        // One pass over the original text, so braces inside a value stay as they are.
        *text = pieces(text)
            .into_iter()
            .map(|(piece, column)| match column {
                Some(c) => row.get(c - 1).map_or("", String::as_str),
                None => piece,
            })
            .collect();
    }
    filled
}

/// The texts of a label that are actually printed.
fn texts(label: &Label) -> Vec<&str> {
    if label.mode.is_code() {
        vec![&label.barcode]
    } else if label.two_lines {
        vec![&label.line1, &label.line2]
    } else {
        vec![&label.line1]
    }
}

/// Splits text into literal pieces (`None`) and placeholders (`Some(column)`, from 1).
fn pieces(text: &str) -> Vec<(&str, Option<usize>)> {
    let mut out = Vec::new();
    let (mut literal, mut at) = (0, 0);
    while let Some(open) = text[at..].find('{').map(|i| at + i) {
        at = open + 1;
        let digits = text[at..].bytes().take_while(u8::is_ascii_digit).count();
        let end = at + digits;
        if let (true, Ok(column @ 1..)) = (text[end..].starts_with('}'), text[at..end].parse()) {
            out.push((&text[literal..open], None));
            out.push((&text[open..=end], Some(column)));
            at = end + 1;
            literal = at;
        }
    }
    out.push((&text[literal..], None));
    out
}

fn numbers(from: &str, to: &str) -> Result<Vec<Row>, String> {
    let parse = |s: &str| s.trim().parse::<u32>().map_err(|_| "Enter whole numbers for the first and last label.".to_string());
    let (first, last) = (parse(from)?, parse(to)?);
    if first > last {
        return Err("The first number must not be greater than the last.".into());
    }
    if (last - first) as usize >= MAX_LABELS {
        return Err(format!("At most {MAX_LABELS} labels can be printed at once."));
    }
    let width = from.trim().len();
    Ok((first..=last).map(|n| vec![format!("{n:0width$}")]).collect())
}

fn list(text: &str, header: bool) -> Result<Vec<Row>, String> {
    let text = text.trim_start_matches('\u{feff}');
    // Spreadsheets separate by comma, semicolon or tab, depending on the locale.
    let first_line = text.lines().find(|l| !l.trim().is_empty()).unwrap_or_default();
    let mut delimiter = (b',', 0);
    for candidate in *b";\t," {
        let count = unquoted(first_line, candidate);
        if count > delimiter.1 {
            delimiter = (candidate, count);
        }
    }
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(header)
        .flexible(true)
        .delimiter(delimiter.0)
        .trim(csv::Trim::All)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in reader.records() {
        let row: Row = record.map_err(|e| format!("The list could not be read: {e}"))?.iter().map(single_line).collect();
        if row.iter().any(|v| !v.is_empty()) {
            rows.push(row);
        }
    }
    if rows.is_empty() {
        return Err("Enter one value per line, or open a CSV file.".into());
    }
    Ok(rows)
}

fn unquoted(line: &str, delimiter: u8) -> usize {
    let mut quoted = false;
    line.bytes()
        .filter(|&b| {
            quoted ^= b == b'"';
            b == delimiter && !quoted
        })
        .count()
}

/// A quoted CSV value may span lines, a line on the label cannot.
fn single_line(value: &str) -> String {
    value.split(['\r', '\n']).filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::label::Mode;

    fn label(line1: &str) -> Label {
        Label { line1: line1.into(), ..Label::default() }
    }

    fn printed(label: &Label, source: Source) -> Vec<String> {
        let batch = Batch { copies: 1, source };
        batch.rows(label).unwrap().iter().map(|row| fill(label, row).line1).collect()
    }

    fn csv(text: &str, header: bool) -> Source {
        Source::List { text: text.into(), header }
    }

    #[test]
    fn numbers_count_up_and_keep_leading_zeros() {
        let numbers = |from: &str, to: &str| Source::Numbers { from: from.into(), to: to.into() };
        assert_eq!(printed(&label("Cable {1}"), numbers("9", "11")), ["Cable 9", "Cable 10", "Cable 11"]);
        assert_eq!(printed(&label("{1}"), numbers("08", "10")), ["08", "09", "10"]);
        for (from, to) in [("3", "1"), ("", "4"), ("a", "4"), ("0", "4294967295")] {
            assert!(Batch { copies: 1, source: numbers(from, to) }.rows(&label("{1}")).is_err());
        }
    }

    #[test]
    fn lists_read_common_csv_dialects() {
        let l = label("{2}: {1}");
        assert_eq!(printed(&l, csv("\u{feff}Name;Room\r\nMeier, Anna;12\r\n\r\nOtt;7", true)), ["12: Meier, Anna", "7: Ott"]);
        assert_eq!(printed(&l, csv("\"a;b\",1\nc", false)), ["1: a;b", ": c"]);
        assert_eq!(printed(&label("{1}"), csv("Salt\nPepper\n", false)), ["Salt", "Pepper"]);
    }

    #[test]
    fn values_are_not_expanded_again() {
        assert_eq!(printed(&label("{1} {0} {x} {"), csv("{2},b", false)), ["{2} {0} {x} {"]);
    }

    #[test]
    fn single_labels_keep_braces() {
        assert_eq!(printed(&label("{1}"), Source::Single), ["{1}"]);
    }

    #[test]
    fn mistakes_are_caught_before_printing() {
        let rows = |l: &Label, copies, source| Batch { copies, source }.rows(l);
        assert!(rows(&label("Cable"), 1, csv("a\nb", false)).unwrap_err().contains("{1}"));
        assert!(rows(&label("{3}"), 1, csv("a,b", false)).unwrap_err().contains("{3}"));
        assert!(rows(&label("{1}"), 1, csv(" \n", false)).is_err());
        assert!(rows(&label("{1}"), 101, csv("a\nb", false)).is_err());
        assert_eq!(rows(&label("x"), MAX_LABELS, Source::Single).unwrap().len(), 1);

        let qr = Label { mode: Mode::Qr, barcode: "{1}".into(), ..Label::default() };
        assert!(rows(&qr, 1, csv(&format!("ok\n{}", "x".repeat(60)), false)).unwrap_err().starts_with("Label 2:"));
        let code = Label { mode: Mode::Barcode, ..qr };
        let batch = Batch { copies: 1, source: csv("ok\nMüller", false) };
        let rows = batch.rows(&code).unwrap();
        assert!(batch.warning(&code, &rows).unwrap().starts_with("Label 2:"));
    }
}
