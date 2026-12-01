//! A formula evaluator that fills in the cached results of formulas.
//!
//! Excel recalculates formulas when it opens a file; other readers often
//! show the cached result stored next to each formula instead.
//! [`Workbook::calculate`] computes those results for a large subset of
//! Excel's language and leaves every other formula untouched:
//!
//! * numbers, strings, `TRUE`/`FALSE`, error literals, array constants
//!   (`{1,2;3,4}`);
//! * cell, area, whole-column and whole-row references, optionally
//!   sheet-qualified (`'My Sheet'!A1:B3`, `Sheet2!C:C`), and defined names;
//! * operators `+ - * / ^ & % = <> < <= > >=`, with Excel's implicit
//!   intersection when an area stands where one value is expected, and
//!   element-wise in array formulas and `SUMPRODUCT`;
//! * about 150 functions: logical (`IF`, `IFERROR`, `IFS`, `SWITCH`, `AND`,
//!   …), aggregates and statistics (`SUM`, `AVERAGE`, `COUNT`, `MEDIAN`,
//!   `STDEV`, `LARGE`, `PERCENTILE`, `RANK`, …), conditional aggregates
//!   (`SUMIF`, `COUNTIFS`, `AVERAGEIFS`, `MAXIFS`, …), `SUMPRODUCT`,
//!   `SUBTOTAL`, math and trigonometry, text (`LEFT`, `MID`, `FIND`,
//!   `SUBSTITUTE`, `TEXTJOIN`, `FIXED`, …), information (`ISNUMBER`, …),
//!   lookup and reference (`VLOOKUP`, `HLOOKUP`, `LOOKUP`, `INDEX`, `MATCH`,
//!   `CHOOSE`, `INDIRECT`, `OFFSET`, `ROW`, `ADDRESS`, …), dates (`DATE`,
//!   `YEAR`, `EOMONTH`, `WEEKDAY`, …), number bases (`HEX2DEC`, …) and
//!   financial functions (`PV`, `FV`, `PMT`, `NPER`, `NPV`).
//!
//! Formulas using anything else (volatile functions such as `TODAY` and
//! `RAND`, `TEXT` and other number formatting, structured and external
//! references, data tables) and formulas that depend on them are skipped,
//! as are circular references. The results are compared with the values
//! Excel stored in the workbooks of the test fixtures.
//!
//! ```
//! use openxml_xlsx::{Workbook, CellValue};
//!
//! let mut wb = Workbook::new();
//! {
//!     let mut s = wb.worksheet_mut("Sheet1")?;
//!     s.set_value("A1", 2.0)?;
//!     s.set_value("A2", 3.0)?;
//!     s.set_formula("A3", "SUM(A1:A2)*10")?;
//!     s.set_formula("A4", "IF(A3>40,\"big\",\"small\")")?;
//!     s.set_formula("A5", "VLOOKUP(3,A1:A2,1,FALSE)")?;
//! }
//! let report = wb.calculate()?;
//! assert_eq!(report.calculated, 3);
//! let s = wb.worksheet("Sheet1")?;
//! assert_eq!(s.cell("A3")?.result(), &CellValue::Number(50.0));
//! assert_eq!(s.cell("A4")?.result(), &CellValue::Text("big".into()));
//! assert_eq!(s.cell("A5")?.result(), &CellValue::Number(3.0));
//! # Ok::<(), openxml_core::Error>(())
//! ```

mod eval;
mod format;
mod functions;
mod parse;
mod value;

#[cfg(test)]
mod tests;

use std::collections::HashMap;

use openxml_core::Result;
use openxml_schema::sml;

use crate::cell_ref::CellRef;
use crate::value::{encode_xstring, format_number};
use crate::workbook::Workbook;

use eval::Ctx;
use value::V;

/// Outcome of [`Workbook::calculate`].
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct CalcReport {
    /// Formulas whose result was computed.
    pub calculated: usize,
    /// Formulas outside the supported subset (left unchanged).
    pub skipped: usize,
    /// Formula cells whose stored result changed.
    pub updated: usize,
}

/// The formula is outside the supported subset.
#[derive(Debug)]
struct Unsupported;

type Eval<T> = std::result::Result<T, Unsupported>;

impl Workbook {
    /// Computes the results of the formulas in the supported subset (see
    /// the [module documentation](crate::calc)) and stores them as the
    /// formulas' cached values. Formulas outside the subset keep their
    /// stored results; Excel still recalculates everything on open when
    /// asked to (`fullCalcOnLoad`).
    pub fn calculate(&mut self) -> Result<CalcReport> {
        let positions = self.worksheet_positions();
        let mut results: Vec<(usize, CellRef, V)> = Vec::new();
        let mut report = CalcReport::default();
        {
            let mut ctx = Ctx::new(self.date_system);
            ctx.names = self.defined_names();
            for &i in &positions {
                ctx.add_sheet(i, self.view(i)?);
            }
            for &i in &positions {
                let cells: Vec<CellRef> = ctx.views[&i]
                    .raw()
                    .sheet_data
                    .iter()
                    .flat_map(|d| d.row.iter())
                    .flat_map(|r| r.c.iter())
                    .filter(|c| c.f.is_some())
                    .filter_map(|c| CellRef::parse(c.r.as_deref()?).ok())
                    .collect();
                for at in cells {
                    match ctx.cell(i, at) {
                        Ok(v) => {
                            report.calculated += 1;
                            results.push((i, at, v));
                        }
                        Err(_) => report.skipped += 1,
                    }
                }
            }
        }
        let mut by_sheet: HashMap<usize, Vec<(CellRef, V)>> = HashMap::new();
        for (i, at, v) in results {
            by_sheet.entry(i).or_default().push((at, v));
        }
        for (i, cells) in by_sheet {
            let was_dirty = self.sheets[i].dirty;
            let mut changed = false;
            let mut ws = self.view_mut(i)?;
            for (at, v) in cells {
                let (t, text) = match v {
                    V::Num(n) => (None, format_number(n)),
                    V::Text(s) => (Some(sml::ST_CellType::Str), encode_xstring(&s).into_owned()),
                    V::Bool(b) => (Some(sml::ST_CellType::B), u8::from(b).to_string()),
                    V::Err(e) => (Some(sml::ST_CellType::E), e),
                    V::Empty | V::Grid(_) => (None, "0".to_owned()),
                };
                let cell = ws.cell_mut(at);
                if cell.t != t || cell.v.as_deref() != Some(text.as_str()) {
                    cell.t = t;
                    cell.v = Some(text);
                    changed = true;
                    report.updated += 1;
                }
            }
            if !changed {
                self.sheets[i].dirty = was_dirty;
            }
        }
        Ok(report)
    }
}
