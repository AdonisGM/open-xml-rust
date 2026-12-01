//! Pivot tables (ECMA-376 Part 1 §18.10): what a pivot table summarizes
//! and how, and the edits that keep its cache consistent (pointing it at
//! another source range, refreshing on open).
//!
//! A pivot table shows a summary computed from its cache; the cache keeps
//! a copy of the source data. Excel refreshes the cache when asked to
//! (`refreshOnLoad`), so changing the source marks it that way.
//!
//! ```
//! use openxml_xlsx::{PivotAxisField, PivotFunction, PivotSource, Workbook};
//! # let path = openxml_testkit::fixture("poi/ExcelPivotTableSample.xlsx");
//!
//! let mut wb = Workbook::open(path)?;
//! let pivots = wb.pivot_tables()?;
//! let p = &pivots[0];
//! assert_eq!(p.source, PivotSource::Range { sheet: Some("Tabelle1".into()), range: "A1:C4".into() });
//! assert_eq!(p.row_fields, [PivotAxisField::Field("Field1".into())]);
//! assert_eq!(p.data_fields[0].function, PivotFunction::Sum);
//! wb.set_pivot_source(&p.sheet, &p.name, "Tabelle1!A1:C3")?;
//! assert!(wb.pivot_tables()?[0].refresh_on_load);
//! # Ok::<(), openxml_core::Error>(())
//! ```

use openxml_core::part::{read_part, write_part};
use openxml_core::{Error, Result};
use openxml_opc::PartName;
use openxml_opc::known::{content_types as ct, rel_types};
use openxml_schema::sml;

use crate::cell_ref::{CellRange, CellRef};
use crate::value::CellValue;
use crate::workbook::Workbook;

/// Where a pivot table's data comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PivotSource {
    /// A range of a worksheet (`sheet` is `None` for the pivot table's own sheet).
    Range {
        /// Sheet of the range.
        sheet: Option<String>,
        /// The range, e.g. `A1:C10`.
        range: String,
    },
    /// A defined name or a table.
    Named(String),
    /// An external data connection (a database, OLAP cube, …).
    External,
    /// Several consolidated ranges.
    Consolidation,
    /// A scenario or a source this crate does not describe.
    Other,
}

/// A field on the row, column or filter (page) axis.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PivotAxisField {
    /// A field of the source data.
    Field(String),
    /// The position of the values when there are several data fields.
    Values,
}

/// How a data field summarizes its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PivotFunction {
    /// Sum (the default).
    Sum,
    /// Number of values.
    Count,
    /// Average.
    Average,
    /// Largest value.
    Max,
    /// Smallest value.
    Min,
    /// Product.
    Product,
    /// Number of numeric values.
    CountNumbers,
    /// Standard deviation of a sample.
    StdDev,
    /// Standard deviation of a population.
    StdDevP,
    /// Variance of a sample.
    Var,
    /// Variance of a population.
    VarP,
}

/// A summarized field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PivotDataField {
    /// The caption shown (`Sum of Sales`).
    pub name: Option<String>,
    /// The source field.
    pub field: String,
    /// How its values are summarized.
    pub function: PivotFunction,
}

/// A pivot table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PivotTable {
    /// Its name (unique on its sheet).
    pub name: String,
    /// The sheet it is on.
    pub sheet: String,
    /// The pivot table part.
    pub part: PartName,
    /// The cache definition part.
    pub cache_part: PartName,
    /// Where the table is drawn.
    pub location: Option<CellRange>,
    /// Where its data comes from.
    pub source: PivotSource,
    /// The source fields, in order.
    pub fields: Vec<String>,
    /// Fields on rows, outermost first.
    pub row_fields: Vec<PivotAxisField>,
    /// Fields on columns, outermost first.
    pub column_fields: Vec<PivotAxisField>,
    /// Fields used as filters (page fields).
    pub page_fields: Vec<PivotAxisField>,
    /// Summarized fields.
    pub data_fields: Vec<PivotDataField>,
    /// Whether Excel refreshes the cache when the workbook opens.
    pub refresh_on_load: bool,
}

fn function(f: Option<sml::ST_DataConsolidateFunction>) -> PivotFunction {
    use sml::ST_DataConsolidateFunction as F;
    match f.unwrap_or(F::Sum) {
        F::Sum => PivotFunction::Sum,
        F::Count => PivotFunction::Count,
        F::Average => PivotFunction::Average,
        F::Max => PivotFunction::Max,
        F::Min => PivotFunction::Min,
        F::Product => PivotFunction::Product,
        F::CountNums => PivotFunction::CountNumbers,
        F::StdDev => PivotFunction::StdDev,
        F::StdDevp => PivotFunction::StdDevP,
        F::Var => PivotFunction::Var,
        F::Varp => PivotFunction::VarP,
    }
}

/// Splits `Sheet!A1:C3` (with optional quotes) into its sheet and range.
fn split_reference(s: &str) -> Result<(Option<String>, CellRange)> {
    let (sheet, range) = match s.rfind('!') {
        Some(i) => {
            let sheet = &s[..i];
            let sheet = sheet
                .strip_prefix('\'')
                .and_then(|x| x.strip_suffix('\''))
                .map_or_else(|| sheet.to_owned(), |x| x.replace("''", "'"));
            (Some(sheet), &s[i + 1..])
        }
        None => (None, s),
    };
    let range = CellRange::parse(&range.replace('$', ""))
        .map_err(|_| Error::InvalidArgument(format!("{s:?} is not a range")))?;
    Ok((sheet, range))
}

impl Workbook {
    /// Pivot table parts of worksheet `i` with their sheet name.
    fn pivot_parts(&self, i: usize) -> Vec<PartName> {
        let Some(sheet) = self.sheets[i].part.as_ref() else {
            return Vec::new();
        };
        self.package
            .related_parts(Some(sheet), rel_types::PIVOT_TABLE)
            .into_iter()
            .filter(|p| self.package.contains(p))
            .collect()
    }

    fn read_pivot(&self, sheet: &str, part: &PartName) -> Result<PivotTable> {
        let def = read_part(&self.package, part, &sml::elements::PIVOT_TABLE_DEFINITION)?;
        let cache_part = self
            .package
            .related_part(Some(part), rel_types::PIVOT_CACHE_DEFINITION)
            .filter(|p| self.package.contains(p))
            .ok_or_else(|| Error::MissingPart(format!("pivot cache of {part}")))?;
        let cache = read_part(&self.package, &cache_part, &sml::elements::PIVOT_CACHE_DEFINITION)?;
        let fields: Vec<String> = cache
            .cache_fields
            .iter()
            .flat_map(|f| f.cache_field.iter())
            .map(|f| f.name.clone().unwrap_or_default())
            .collect();
        let field = |x: i64| -> PivotAxisField {
            if x < 0 {
                PivotAxisField::Values
            } else {
                PivotAxisField::Field(fields.get(x as usize).cloned().unwrap_or_default())
            }
        };
        let source = match cache.cache_source.as_deref() {
            Some(s) => match (s.type_, &s.choice) {
                (
                    Some(sml::ST_SourceType::Worksheet),
                    Some(sml::CT_CacheSource_Choice::WorksheetSource(w)),
                ) => match (&w.ref_, &w.name) {
                    (Some(r), _) => PivotSource::Range {
                        sheet: w.sheet.clone(),
                        range: r.clone(),
                    },
                    (None, Some(n)) => PivotSource::Named(n.clone()),
                    _ => PivotSource::Other,
                },
                (Some(sml::ST_SourceType::External), _) => PivotSource::External,
                (Some(sml::ST_SourceType::Consolidation), _) => PivotSource::Consolidation,
                _ => PivotSource::Other,
            },
            None => PivotSource::Other,
        };
        Ok(PivotTable {
            name: def.name.clone().unwrap_or_default(),
            sheet: sheet.to_owned(),
            part: part.clone(),
            cache_part,
            location: def
                .location
                .as_ref()
                .and_then(|l| l.ref_.as_deref())
                .and_then(|r| CellRange::parse(r).ok()),
            source,
            row_fields: def
                .row_fields
                .iter()
                .flat_map(|f| f.field.iter())
                .map(|f| field(i64::from(f.x.unwrap_or(0))))
                .collect(),
            column_fields: def
                .col_fields
                .iter()
                .flat_map(|f| f.field.iter())
                .map(|f| field(i64::from(f.x.unwrap_or(0))))
                .collect(),
            page_fields: def
                .page_fields
                .iter()
                .flat_map(|f| f.page_field.iter())
                .map(|f| field(i64::from(f.fld.unwrap_or(0))))
                .collect(),
            data_fields: def
                .data_fields
                .iter()
                .flat_map(|f| f.data_field.iter())
                .map(|d| PivotDataField {
                    name: d.name.clone(),
                    field: fields
                        .get(d.fld.unwrap_or(0) as usize)
                        .cloned()
                        .unwrap_or_default(),
                    function: function(d.subtotal),
                })
                .collect(),
            fields,
            refresh_on_load: cache.refresh_on_load.unwrap_or(false),
        })
    }

    /// The pivot tables of the workbook, sheet by sheet.
    pub fn pivot_tables(&self) -> Result<Vec<PivotTable>> {
        let mut out = Vec::new();
        for i in self.worksheet_positions() {
            let name = self.sheets[i].name.clone();
            for part in self.pivot_parts(i) {
                out.push(self.read_pivot(&name, &part)?);
            }
        }
        Ok(out)
    }

    fn find_pivot(&self, sheet: &str, name: &str) -> Result<PivotTable> {
        let i = self.worksheet_index(sheet)?;
        let sheet_name = self.sheets[i].name.clone();
        for part in self.pivot_parts(i) {
            let p = self.read_pivot(&sheet_name, &part)?;
            if p.name.eq_ignore_ascii_case(name) {
                return Ok(p);
            }
        }
        Err(Error::NotFound(format!("pivot table {name} on {sheet}")))
    }

    fn edit_cache(
        &mut self,
        cache: &PartName,
        f: impl FnOnce(&mut sml::CT_PivotCacheDefinition),
    ) -> Result<()> {
        let mut def = read_part(&self.package, cache, &sml::elements::PIVOT_CACHE_DEFINITION)?;
        f(&mut def);
        let content_type = self
            .package
            .part(cache)
            .map_or(ct::SML_PIVOT_CACHE_DEFINITION, |p| p.content_type())
            .to_owned();
        write_part(
            &mut self.package,
            cache,
            &content_type,
            &sml::elements::PIVOT_CACHE_DEFINITION,
            &def,
        )
    }

    /// Asks Excel to refresh a pivot table's cache when the workbook
    /// opens (the cache is shared by the pivot tables built on it).
    pub fn set_pivot_refresh_on_load(&mut self, sheet: &str, name: &str, refresh: bool) -> Result<()> {
        let p = self.find_pivot(sheet, name)?;
        self.edit_cache(&p.cache_part, |c| c.refresh_on_load = refresh.then_some(true))
    }

    /// Points a pivot table at another range of a worksheet
    /// (`Sheet1!A1:C20`, or a range of its own sheet), for example after
    /// rows were added to the data. The range's first row must hold the
    /// same field names as before, in the same order. The cache is marked
    /// to be refreshed when Excel opens the workbook.
    pub fn set_pivot_source(&mut self, sheet: &str, name: &str, source: &str) -> Result<()> {
        let p = self.find_pivot(sheet, name)?;
        if !matches!(p.source, PivotSource::Range { .. } | PivotSource::Named(_)) {
            return Err(Error::InvalidArgument(format!(
                "pivot table {name} does not read a worksheet"
            )));
        }
        let (source_sheet, range) = split_reference(source)?;
        let data_sheet = source_sheet.clone().unwrap_or_else(|| p.sheet.clone());
        let view = self.worksheet(&data_sheet)?;
        let (start, end) = (range.start(), range.end());
        if end.row() <= start.row() {
            return Err(Error::InvalidArgument(
                "a pivot table source needs a header row and data".into(),
            ));
        }
        let mut headers = Vec::new();
        for col in start.col()..=end.col() {
            let at = CellRef::new(start.row(), col)?;
            headers.push(match view.cell(at)?.result() {
                CellValue::Text(t) => t.trim().to_owned(),
                CellValue::Empty => String::new(),
                other => other.to_string(),
            });
        }
        let same = headers.len() == p.fields.len()
            && headers
                .iter()
                .zip(&p.fields)
                .all(|(a, b)| a.eq_ignore_ascii_case(b.trim()));
        if !same {
            return Err(Error::InvalidArgument(format!(
                "the source's header row {headers:?} does not match the pivot table's fields {:?}",
                p.fields
            )));
        }
        let range_text = range.to_string();
        self.edit_cache(&p.cache_part, |c| {
            let source = c.cache_source.get_or_insert_with(Box::default);
            source.type_ = Some(sml::ST_SourceType::Worksheet);
            source.choice = Some(sml::CT_CacheSource_Choice::WorksheetSource(Box::new(
                sml::CT_WorksheetSource {
                    ref_: Some(range_text),
                    sheet: source_sheet,
                    ..Default::default()
                },
            )));
            c.refresh_on_load = Some(true);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn references_are_split() {
        let (s, r) = split_reference("'My ''Data'''!$A$1:$C$3").unwrap();
        assert_eq!(s.as_deref(), Some("My 'Data'"));
        assert_eq!(r.to_string(), "A1:C3");
        let (s, r) = split_reference("B2:D9").unwrap();
        assert_eq!((s, r.to_string()), (None, "B2:D9".into()));
        assert!(split_reference("Sheet1!nope").is_err());
    }

    #[test]
    fn functions_map_from_the_schema() {
        use sml::ST_DataConsolidateFunction as F;
        assert_eq!(function(None), PivotFunction::Sum);
        for (f, p) in [
            (F::Count, PivotFunction::Count),
            (F::Average, PivotFunction::Average),
            (F::Max, PivotFunction::Max),
            (F::Min, PivotFunction::Min),
            (F::Product, PivotFunction::Product),
            (F::CountNums, PivotFunction::CountNumbers),
            (F::StdDev, PivotFunction::StdDev),
            (F::StdDevp, PivotFunction::StdDevP),
            (F::Var, PivotFunction::Var),
            (F::Varp, PivotFunction::VarP),
        ] {
            assert_eq!(function(Some(f)), p);
        }
    }
}
