//! Evaluation of parsed formulas against the workbook's cells.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use openxml_schema::sml;

use crate::cell_ref::{CellRange, CellRef, MAX_COL, MAX_ROW};
use crate::date::DateSystem;
use crate::value::CellValue;
use crate::workbook::DefinedName;
use crate::worksheet::Worksheet;

use super::parse::{Area, Expr, parse};
use super::value::{DIV0, Grid, NUM, V, err, intersect, to_number, to_text};
use super::{Eval, Unsupported, functions};

/// Largest number of cells a reference may cover.
const MAX_AREA: u64 = 2_000_000;

/// Where a formula is evaluated.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pos {
    pub sheet: usize,
    pub at: CellRef,
}

pub(super) struct Ctx<'w> {
    pub views: HashMap<usize, Worksheet<'w>>,
    /// Worksheet names and their indices.
    pub sheets: Vec<(String, usize)>,
    pub names: Vec<DefinedName>,
    pub date_system: DateSystem,
    memo: HashMap<(usize, CellRef), Eval<V>>,
    visiting: HashSet<(usize, CellRef)>,
    /// Above zero while arguments are evaluated as arrays (`SUMPRODUCT`,
    /// array formulas): operators then work element by element.
    pub array_mode: u32,
    /// Nesting of defined names being expanded.
    name_depth: u32,
    /// Last used row and column of each sheet (for whole rows and columns).
    used: HashMap<usize, (u32, u32)>,
}

impl<'w> Ctx<'w> {
    pub fn new(date_system: DateSystem) -> Self {
        Ctx {
            views: HashMap::new(),
            sheets: Vec::new(),
            names: Vec::new(),
            date_system,
            memo: HashMap::new(),
            visiting: HashSet::new(),
            array_mode: 0,
            name_depth: 0,
            used: HashMap::new(),
        }
    }

    pub fn add_sheet(&mut self, index: usize, view: Worksheet<'w>) {
        self.sheets.push((view.name().to_owned(), index));
        self.views.insert(index, view);
    }

    pub fn sheet_index(&self, name: &str) -> Eval<usize> {
        self.sheets
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, i)| *i)
            .ok_or(Unsupported)
    }

    /// The formula of a cell, if it has one.
    pub fn formula_of(&self, sheet: usize, at: CellRef) -> Option<String> {
        match self.views.get(&sheet)?.cell(at).ok()? {
            CellValue::Formula { formula, .. } => Some(formula),
            _ => None,
        }
    }

    /// Whether row `row` of a sheet is hidden.
    pub fn row_hidden(&self, sheet: usize, row: u32) -> bool {
        self.views.get(&sheet).is_some_and(|v| {
            v.raw()
                .sheet_data
                .iter()
                .flat_map(|d| d.row.iter())
                .any(|r| r.r == Some(row) && r.hidden == Some(true))
        })
    }

    fn used(&mut self, sheet: usize) -> (u32, u32) {
        if let Some(u) = self.used.get(&sheet) {
            return *u;
        }
        let mut u = (1, 1);
        if let Some(view) = self.views.get(&sheet) {
            for row in view.raw().sheet_data.iter().flat_map(|d| d.row.iter()) {
                for c in &row.c {
                    if let Some(r) = c.r.as_deref().and_then(|r| CellRef::parse(r).ok()) {
                        u.0 = u.0.max(r.row());
                        u.1 = u.1.max(r.col());
                    }
                }
            }
        }
        self.used.insert(sheet, u);
        u
    }

    /// The value of a cell (a formula's result).
    pub fn cell(&mut self, sheet: usize, at: CellRef) -> Eval<V> {
        if let Some(v) = self.memo.get(&(sheet, at)) {
            return match v {
                Ok(v) => Ok(v.clone()),
                Err(_) => Err(Unsupported),
            };
        }
        if !self.visiting.insert((sheet, at)) {
            return Err(Unsupported); // circular reference
        }
        let view = self.views.get(&sheet).ok_or(Unsupported)?;
        let value = view.cell(at).map_err(|_| Unsupported)?;
        let kind = view.find_cell(at).and_then(|c| c.f.as_deref()).and_then(|f| f.t);
        let result = match value {
            CellValue::Formula { .. } if kind == Some(sml::ST_CellFormulaType::DataTable) => Err(Unsupported),
            CellValue::Formula { formula, .. } => {
                let array = kind == Some(sml::ST_CellFormulaType::Array);
                let pos = Pos { sheet, at };
                // Each formula is evaluated on its own: an array formula in
                // array mode, any other one outside it.
                let saved = std::mem::replace(&mut self.array_mode, u32::from(array));
                let v = parse(&formula).and_then(|e| self.eval(pos, &e));
                self.array_mode = saved;
                // An array formula's cell shows the first element of the
                // result (the other cells of its range keep theirs); any
                // other formula intersects an area with its own cell.
                v.map(|v| {
                    match if array {
                        element(&v, 0, 0)
                    } else {
                        intersect(v, at)
                    } {
                        V::Empty => V::Num(0.0),
                        other => other,
                    }
                })
            }
            CellValue::Empty => Ok(V::Empty),
            CellValue::Number(n) => Ok(V::Num(n)),
            CellValue::Text(t) => Ok(V::Text(t)),
            CellValue::Bool(b) => Ok(V::Bool(b)),
            CellValue::Error(e) => Ok(V::Err(e)),
            CellValue::DateTime(d) => Ok(d.to_serial(self.date_system).map_or(err(NUM), V::Num)),
        };
        self.visiting.remove(&(sheet, at));
        let stored = match &result {
            Ok(v) => Ok(v.clone()),
            Err(_) => Err(Unsupported),
        };
        self.memo.insert((sheet, at), stored);
        result
    }

    /// The cells of a reference.
    pub fn area(&mut self, sheet: usize, area: Area) -> Eval<V> {
        let range = match area {
            Area::Cells(r) => r,
            Area::Cols(a, b) => {
                let (rows, _) = self.used(sheet);
                CellRange::new(
                    CellRef::new(1, a).map_err(|_| Unsupported)?,
                    CellRef::new(rows, b).map_err(|_| Unsupported)?,
                )
            }
            Area::Rows(a, b) => {
                let (_, cols) = self.used(sheet);
                CellRange::new(
                    CellRef::new(a, 1).map_err(|_| Unsupported)?,
                    CellRef::new(b, cols).map_err(|_| Unsupported)?,
                )
            }
        };
        if range.len() > MAX_AREA {
            return Err(Unsupported);
        }
        let (start, end) = (range.start(), range.end());
        let rows = (end.row() - start.row() + 1) as usize;
        let cols = (end.col() - start.col() + 1) as usize;
        let mut values = Vec::with_capacity(rows * cols);
        for r in start.row()..=end.row() {
            for c in start.col()..=end.col() {
                values.push(self.cell(sheet, CellRef::new(r, c).map_err(|_| Unsupported)?)?);
            }
        }
        Ok(V::Grid(Rc::new(Grid {
            rows,
            cols,
            values,
            origin: Some((sheet, start)),
        })))
    }

    /// A reference from its top-left cell and size, `#REF!` off the sheet.
    pub fn area_at(&mut self, sheet: usize, row: i64, col: i64, rows: i64, cols: i64) -> Eval<V> {
        let (r2, c2) = (row + rows - 1, col + cols - 1);
        if row < 1 || col < 1 || r2 > i64::from(MAX_ROW) || c2 > i64::from(MAX_COL) || rows < 1 || cols < 1 {
            return Ok(err(super::value::REF));
        }
        let a = CellRef::new(row as u32, col as u32).map_err(|_| Unsupported)?;
        let b = CellRef::new(r2 as u32, c2 as u32).map_err(|_| Unsupported)?;
        self.area(sheet, Area::Cells(CellRange::new(a, b)))
    }

    /// The value of a defined name at `pos`.
    pub fn name(&mut self, pos: Pos, name: &str) -> Eval<V> {
        let local = self
            .names
            .iter()
            .find(|n| n.local_sheet == Some(pos.sheet as u32) && n.name.eq_ignore_ascii_case(name));
        let found = local.or_else(|| {
            self.names
                .iter()
                .find(|n| n.local_sheet.is_none() && n.name.eq_ignore_ascii_case(name))
        });
        let Some(formula) = found.map(|n| n.formula.clone()) else {
            return Ok(err("#NAME?"));
        };
        if self.name_depth > 16 {
            return Err(Unsupported);
        }
        let expr = parse(&formula)?;
        self.name_depth += 1;
        let v = self.eval(pos, &expr);
        self.name_depth -= 1;
        v
    }

    /// Evaluates an expression; references stay grids.
    pub fn eval(&mut self, pos: Pos, e: &Expr) -> Eval<V> {
        Ok(match e {
            Expr::Val(v) => v.clone(),
            Expr::Missing => V::Empty,
            Expr::Ref(name, area) => {
                let sheet = match name {
                    Some(n) => self.sheet_index(n)?,
                    None => pos.sheet,
                };
                self.area(sheet, *area)?
            }
            Expr::Name(n) => self.name(pos, n)?,
            Expr::Neg(x) => {
                let v = self.eval(pos, x)?;
                self.map(pos, &[v], &|v| match to_number(&v[0]) {
                    Ok(n) => V::Num(-n),
                    Err(e) => V::Err(e),
                })
            }
            Expr::Percent(x) => {
                let v = self.eval(pos, x)?;
                self.map(pos, &[v], &|v| match to_number(&v[0]) {
                    Ok(n) => V::Num(n / 100.0),
                    Err(e) => V::Err(e),
                })
            }
            Expr::Bin(op, a, b) => {
                let a = self.eval(pos, a)?;
                let b = self.eval(pos, b)?;
                self.map(pos, &[a, b], &|v| binary(op, &v[0], &v[1]))
            }
            Expr::Call(name, args) => functions::call(self, pos, name, args)?,
        })
    }

    /// Applies a function of single values: element by element over grids
    /// in array mode, otherwise to the implicitly intersected values.
    pub fn map(&self, pos: Pos, values: &[V], f: &dyn Fn(&[V]) -> V) -> V {
        let is_array = |v: &V| matches!(v, V::Grid(g) if g.values.len() != 1);
        if self.array_mode > 0 && values.iter().any(is_array) {
            let dim = |v: &V| match v {
                V::Grid(g) => (g.rows, g.cols),
                _ => (1, 1),
            };
            let rows = values.iter().map(|v| dim(v).0).max().unwrap_or(1);
            let cols = values.iter().map(|v| dim(v).1).max().unwrap_or(1);
            let mut out = Vec::with_capacity(rows * cols);
            for r in 0..rows {
                for c in 0..cols {
                    let items: Vec<V> = values.iter().map(|v| element(v, r, c)).collect();
                    out.push(f(&items));
                }
            }
            return Grid::array(rows, cols, out);
        }
        let items: Vec<V> = values.iter().map(|v| intersect(v.clone(), pos.at)).collect();
        f(&items)
    }

    /// Evaluates `e` as an array argument.
    pub fn eval_array(&mut self, pos: Pos, e: &Expr) -> Eval<V> {
        self.array_mode += 1;
        let v = self.eval(pos, e);
        self.array_mode -= 1;
        v
    }
}

/// Element `(r, c)` of a value broadcast to a larger array.
pub(super) fn element(v: &V, r: usize, c: usize) -> V {
    match v {
        V::Grid(g) if g.values.len() == 1 => g.values[0].clone(),
        V::Grid(g) if g.rows == 1 => g.values.get(c).cloned().unwrap_or_else(|| err(super::value::NA)),
        V::Grid(g) if g.cols == 1 => g.values.get(r).cloned().unwrap_or_else(|| err(super::value::NA)),
        V::Grid(g) if r < g.rows && c < g.cols => g.get(r, c).clone(),
        V::Grid(_) => err(super::value::NA),
        other => other.clone(),
    }
}

/// A binary operator on single values.
pub(super) fn binary(op: &str, a: &V, b: &V) -> V {
    match op {
        "&" => match (to_text(a), to_text(b)) {
            (Ok(x), Ok(y)) => V::Text(x + &y),
            (Err(e), _) | (_, Err(e)) => V::Err(e),
        },
        "=" | "<>" | "<" | "<=" | ">" | ">=" => {
            if let V::Err(e) = a {
                return V::Err(e.clone());
            }
            if let V::Err(e) = b {
                return V::Err(e.clone());
            }
            let o = super::value::compare(a, b);
            use std::cmp::Ordering::*;
            V::Bool(match op {
                "=" => o == Equal,
                "<>" => o != Equal,
                "<" => o == Less,
                "<=" => o != Greater,
                ">" => o == Greater,
                _ => o != Less,
            })
        }
        _ => {
            let (x, y) = match (to_number(a), to_number(b)) {
                (Ok(x), Ok(y)) => (x, y),
                (Err(e), _) | (_, Err(e)) => return V::Err(e),
            };
            let r = match op {
                "+" => x + y,
                "-" => x - y,
                "*" => x * y,
                "/" if y == 0.0 => return err(DIV0),
                "/" => x / y,
                _ if x == 0.0 && y == 0.0 => return err(NUM),
                _ if x == 0.0 && y < 0.0 => return err(DIV0),
                _ => x.powf(y),
            };
            if r.is_finite() { V::Num(r) } else { err(NUM) }
        }
    }
}
