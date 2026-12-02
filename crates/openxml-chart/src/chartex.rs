//! Office 2016 charts ("chartex", [MS-ODRAWXML] §2.24): waterfall, box and
//! whisker, sunburst and treemap.
//!
//! A [`ChartEx`] becomes the generated `cx:chartSpace` type
//! ([`ChartEx::to_chart_space`]) and is added to a package with
//! [`insert_chart_ex`]. Office shows these charts only through markup
//! compatibility: the host wraps [`chart_ex_graphic_data`] in an
//! `mc:Choice` that requires [`CHART_EX_REQUIRES`], next to a fallback for
//! other consumers. [`read_chart_ex`] reads the data back.
//!
//! Only the layouts with an Office-authored sample are written; histogram,
//! Pareto, funnel and region map charts are read (as their layout name) but
//! not produced.
//!
//! ```
//! use openxml_chart::{ChartEx, ChartExKind, Series, read_chart_ex};
//!
//! let chart = ChartEx::new(ChartExKind::Waterfall)
//!     .title("Cash flow")
//!     .categories(["Start", "Sales", "Costs", "End"])
//!     .series(Series::new("Cash", [100.0, 40.0, -30.0, 110.0]))
//!     .subtotals([0, 3]);
//! let info = read_chart_ex(chart.to_xml()?.as_bytes())?;
//! assert_eq!(info.kind, Some(ChartExKind::Waterfall));
//! assert_eq!(info.title.as_deref(), Some("Cash flow"));
//! assert_eq!(info.subtotals, [0, 3]);
//! assert_eq!(info.series[0].values[2], Some(-30.0));
//! # Ok::<(), openxml_core::Error>(())
//! ```

use openxml_core::id::new_guid;
use openxml_core::{Error, Result};
use openxml_opc::known::{ms_content_types, ms_rel_types, rel_types};
use openxml_opc::{Package, PartName};
use openxml_schema::cx::{self, ST_NumericDimensionType, ST_SeriesLayout, ST_StringDimensionType};
use openxml_schema::{dml, sml};
use openxml_xml::{Ns, RawElement};

use crate::build::{DATA_SHEET, column_name};
use crate::package::{ChartData, InsertedChart, XLSX_CONTENT_TYPE};
use crate::spec::{LegendPosition, Series};
use crate::workbook::{number_cell, text_cell, workbook_with_sheet};

/// `uri` of `a:graphicData` holding a chartex reference (the `cx` namespace).
pub const CHART_EX_URI: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

/// The prefix and namespace Office names in `mc:Choice/@Requires` around
/// these charts: a version marker without a schema, which Office 2016 and
/// later understand (as in Office's own files).
pub const CHART_EX_REQUIRES: (&str, &str) = (
    "cx1",
    "http://schemas.microsoft.com/office/drawing/2015/9/8/chartex",
);

/// Kind of Office 2016 chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ChartExKind {
    /// Running total with increases, decreases and subtotal columns.
    Waterfall,
    /// Distribution of each series: quartiles, mean and outliers.
    BoxWhisker,
    /// Hierarchy as concentric rings.
    Sunburst,
    /// Hierarchy as nested rectangles.
    Treemap,
}

impl ChartExKind {
    fn layout(self) -> ST_SeriesLayout {
        match self {
            ChartExKind::Waterfall => ST_SeriesLayout::Waterfall,
            ChartExKind::BoxWhisker => ST_SeriesLayout::BoxWhisker,
            ChartExKind::Sunburst => ST_SeriesLayout::Sunburst,
            ChartExKind::Treemap => ST_SeriesLayout::Treemap,
        }
    }

    fn from_layout(layout: ST_SeriesLayout) -> Option<Self> {
        Some(match layout {
            ST_SeriesLayout::Waterfall => ChartExKind::Waterfall,
            ST_SeriesLayout::BoxWhisker => ChartExKind::BoxWhisker,
            ST_SeriesLayout::Sunburst => ChartExKind::Sunburst,
            ST_SeriesLayout::Treemap => ChartExKind::Treemap,
            _ => return None,
        })
    }

    /// Whether the categories form a hierarchy and values are sizes.
    fn is_hierarchical(self) -> bool {
        matches!(self, ChartExKind::Sunburst | ChartExKind::Treemap)
    }
}

/// An Office 2016 chart: kind, data and presentation options.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartEx {
    /// Chart kind.
    pub kind: ChartExKind,
    /// Title shown above the chart.
    pub title: Option<String>,
    /// Category of each point as a path from the outermost level to the
    /// leaf: one label for waterfall and box and whisker charts, one or more
    /// (the same number for every point) for sunburst and treemap charts.
    pub categories: Vec<Vec<String>>,
    /// Data series: one for waterfall, sunburst and treemap charts, one or
    /// more for box and whisker charts. Colours are not used.
    pub series: Vec<Series>,
    /// Points of a waterfall chart drawn as totals (0-based).
    pub subtotals: Vec<usize>,
    /// Legend position; `None` hides the legend.
    pub legend: Option<LegendPosition>,
    /// Data labels: values (waterfall, box and whisker) or category names
    /// (sunburst, treemap), as Office shows them by default.
    pub data_labels: bool,
}

impl ChartEx {
    /// An empty chart of `kind` with Office's default data labels.
    pub fn new(kind: ChartExKind) -> Self {
        ChartEx {
            kind,
            title: None,
            categories: Vec::new(),
            series: Vec::new(),
            subtotals: Vec::new(),
            legend: None,
            data_labels: kind != ChartExKind::BoxWhisker,
        }
    }

    /// Sets the title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Sets one category label per point.
    pub fn categories<S: Into<String>>(mut self, labels: impl IntoIterator<Item = S>) -> Self {
        self.categories = labels.into_iter().map(|l| vec![l.into()]).collect();
        self
    }

    /// Sets the category path of each point, outermost level first (for
    /// sunburst and treemap charts).
    pub fn category_paths<P, S>(mut self, paths: impl IntoIterator<Item = P>) -> Self
    where
        P: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.categories = paths
            .into_iter()
            .map(|p| p.into_iter().map(Into::into).collect())
            .collect();
        self
    }

    /// Adds a series.
    pub fn series(mut self, series: Series) -> Self {
        self.series.push(series);
        self
    }

    /// Sets the points of a waterfall chart drawn as totals.
    pub fn subtotals(mut self, points: impl IntoIterator<Item = usize>) -> Self {
        self.subtotals = points.into_iter().collect();
        self
    }

    /// Sets or hides the legend.
    pub fn legend(mut self, position: Option<LegendPosition>) -> Self {
        self.legend = position;
        self
    }

    /// Shows or hides the data labels.
    pub fn data_labels(mut self, show: bool) -> Self {
        self.data_labels = show;
        self
    }

    /// Number of points (the longest series, or the categories).
    pub fn point_count(&self) -> usize {
        self.series
            .iter()
            .map(|s| s.values.len())
            .chain([self.categories.len()])
            .max()
            .unwrap_or(0)
    }

    /// Number of category levels (0 without categories).
    fn depth(&self) -> usize {
        self.categories.first().map_or(0, Vec::len)
    }

    /// Checks the chart against what its kind requires.
    pub fn validate(&self) -> Result<()> {
        let bad = |m: &str| Err(Error::InvalidArgument(format!("{:?} chart: {m}", self.kind)));
        if self.series.is_empty() {
            return bad("no series");
        }
        if self.kind != ChartExKind::BoxWhisker && self.series.len() != 1 {
            return bad("exactly one series is supported");
        }
        let points = self.point_count();
        if points == 0 {
            return bad("no points");
        }
        if self.series.iter().any(|s| s.values.len() != points) {
            return bad("every series needs one value per point");
        }
        let depth = self.depth();
        if !self.categories.is_empty() && self.categories.len() != points {
            return bad("one category per point is needed");
        }
        if self.categories.iter().any(|c| c.len() != depth || c.is_empty()) {
            return bad("every category path needs the same, non-zero number of levels");
        }
        if self.kind.is_hierarchical() {
            if self.categories.is_empty() {
                return bad("categories are required");
            }
            if self
                .series
                .iter()
                .flat_map(|s| &s.values)
                .any(|v| v.is_finite() && *v < 0.0 || v.is_infinite())
            {
                return bad("sizes must not be negative");
            }
        } else if depth > 1 {
            return bad("categories have a single level");
        }
        if self
            .series
            .iter()
            .flat_map(|s| &s.values)
            .any(|v| v.is_infinite())
        {
            return bad("values must be finite (NaN marks a missing point)");
        }
        if self.kind != ChartExKind::Waterfall && !self.subtotals.is_empty() {
            return bad("only waterfall charts have subtotals");
        }
        if self.subtotals.iter().any(|&i| i >= points) {
            return bad("a subtotal is not a point of the chart");
        }
        Ok(())
    }

    /// The generated `cx:chartSpace` of the chart. `workbook_rel` is the
    /// relationship id of the embedded workbook, if any; series reference
    /// its cells in either case, as Office writes them.
    pub fn to_chart_space(&self, workbook_rel: Option<&str>) -> Result<cx::CT_ChartSpace> {
        self.validate()?;
        let points = self.point_count();
        let depth = self.depth();
        let last_row = points as u32 + 1;
        let first_series_col = depth as u32 + 1;
        let range = |c1: u32, c2: u32| {
            format!(
                "{DATA_SHEET}!${}$2:${}${last_row}",
                column_name(c1),
                column_name(c2)
            )
        };
        let formula = |f: String| {
            Box::new(cx::CT_Formula {
                value: f,
                ..Default::default()
            })
        };
        let category_dim = (depth > 0).then(|| {
            let mut choice = vec![cx::CT_StringDimension_Choice::F(formula(range(1, depth as u32)))];
            // Levels are listed from the leaf outwards.
            for level in (0..depth).rev() {
                choice.push(cx::CT_StringDimension_Choice::Lvl(Box::new(cx::CT_StringLevel {
                    pt_count: Some(points as u32),
                    pt: self
                        .categories
                        .iter()
                        .enumerate()
                        .map(|(i, path)| cx::CT_StringValue {
                            value: path[level].clone(),
                            idx: Some(i as u32),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                })));
            }
            cx::CT_StringDimension {
                type_: Some(ST_StringDimensionType::Cat),
                choice,
                ..Default::default()
            }
        });
        let value_type = if self.kind.is_hierarchical() {
            ST_NumericDimensionType::Size
        } else {
            ST_NumericDimensionType::Val
        };
        let mut data = Vec::new();
        let mut series = Vec::new();
        for (i, s) in self.series.iter().enumerate() {
            let col = first_series_col + i as u32;
            let mut choice = Vec::new();
            if let Some(dim) = &category_dim {
                choice.push(cx::CT_Data_Choice::StrDim(Box::new(dim.clone())));
            }
            choice.push(cx::CT_Data_Choice::NumDim(Box::new(cx::CT_NumericDimension {
                type_: Some(value_type),
                choice: vec![
                    cx::CT_NumericDimension_Choice::F(formula(range(col, col))),
                    cx::CT_NumericDimension_Choice::Lvl(Box::new(cx::CT_NumericLevel {
                        pt_count: Some(points as u32),
                        format_code: Some("General".into()),
                        pt: s
                            .values
                            .iter()
                            .enumerate()
                            .filter(|(_, v)| v.is_finite())
                            .map(|(p, v)| cx::CT_NumericValue {
                                value: *v,
                                idx: Some(p as u32),
                                ..Default::default()
                            })
                            .collect(),
                        ..Default::default()
                    })),
                ],
                ..Default::default()
            })));
            data.push(cx::CT_Data {
                id: Some(i as u32),
                choice,
                ..Default::default()
            });
            series.push(self.series_element(i, s, col));
        }
        let axes = match self.kind {
            ChartExKind::Waterfall | ChartExKind::BoxWhisker => {
                let gap = if self.kind == ChartExKind::Waterfall {
                    0.5
                } else {
                    1.0
                };
                vec![
                    cx::CT_Axis {
                        id: Some(0),
                        choice: Some(cx::CT_Axis_Choice::CatScaling(Box::new(
                            cx::CT_CategoryAxisScaling {
                                gap_width: Some(cx::ST_GapWidthRatio::Member1(gap)),
                                ..Default::default()
                            },
                        ))),
                        tick_labels: Some(Box::default()),
                        ..Default::default()
                    },
                    cx::CT_Axis {
                        id: Some(1),
                        choice: Some(cx::CT_Axis_Choice::ValScaling(Box::default())),
                        major_gridlines: Some(Box::default()),
                        tick_labels: Some(Box::default()),
                        ..Default::default()
                    },
                ]
            }
            ChartExKind::Sunburst | ChartExKind::Treemap => Vec::new(),
        };
        let title = self.title.as_ref().map(|t| {
            Box::new(cx::CT_ChartTitle {
                pos: Some(cx::ST_SidePos::T),
                align: Some(cx::ST_PosAlign::Ctr),
                overlay: Some(false),
                tx: Some(Box::new(cx::CT_Text {
                    choice: Some(cx::CT_Text_Choice::TxData(Box::new(cx::CT_TextData {
                        choice: vec![cx::CT_TextData_Choice::V(t.clone())],
                        ..Default::default()
                    }))),
                    ..Default::default()
                })),
                ..Default::default()
            })
        });
        let legend = self.legend.map(|pos| {
            let (pos, align) = match pos {
                LegendPosition::Right => (cx::ST_SidePos::R, cx::ST_PosAlign::Ctr),
                LegendPosition::Left => (cx::ST_SidePos::L, cx::ST_PosAlign::Ctr),
                LegendPosition::Top => (cx::ST_SidePos::T, cx::ST_PosAlign::Ctr),
                LegendPosition::Bottom => (cx::ST_SidePos::B, cx::ST_PosAlign::Ctr),
                LegendPosition::TopRight => (cx::ST_SidePos::R, cx::ST_PosAlign::Min),
            };
            Box::new(cx::CT_Legend {
                pos: Some(pos),
                align: Some(align),
                overlay: Some(false),
                ..Default::default()
            })
        });
        Ok(cx::CT_ChartSpace {
            chart_data: Some(Box::new(cx::CT_ChartData {
                external_data: workbook_rel.map(|id| {
                    Box::new(cx::CT_ExternalData {
                        r_id: Some(id.to_owned()),
                        auto_update: Some(false),
                        ..Default::default()
                    })
                }),
                data,
                ..Default::default()
            })),
            choice: Some(cx::CT_ChartSpace_Choice::Chart(Box::new(cx::CT_Chart {
                title,
                plot_area: Some(Box::new(cx::CT_PlotArea {
                    plot_area_region: Some(Box::new(cx::CT_PlotAreaRegion {
                        series,
                        ..Default::default()
                    })),
                    axis: axes,
                    ..Default::default()
                })),
                legend,
                ..Default::default()
            }))),
            ..Default::default()
        })
    }

    fn series_element(&self, index: usize, s: &Series, col: u32) -> cx::CT_Series {
        let data_labels = self.data_labels.then(|| {
            let (pos, category_name, value) = match self.kind {
                ChartExKind::Waterfall => (cx::ST_DataLabelPos::OutEnd, false, true),
                ChartExKind::BoxWhisker => (cx::ST_DataLabelPos::R, false, true),
                ChartExKind::Sunburst => (cx::ST_DataLabelPos::Ctr, true, false),
                ChartExKind::Treemap => (cx::ST_DataLabelPos::InEnd, true, false),
            };
            Box::new(cx::CT_DataLabels {
                pos: Some(pos),
                visibility: Some(Box::new(cx::CT_DataLabelVisibilities {
                    series_name: Some(false),
                    category_name: Some(category_name),
                    value_attr: Some(value),
                    ..Default::default()
                })),
                ..Default::default()
            })
        });
        let layout_pr = match self.kind {
            ChartExKind::Waterfall => (!self.subtotals.is_empty()).then(|| cx::CT_SeriesLayoutProperties {
                subtotals: Some(Box::new(cx::CT_Subtotals {
                    idx: self
                        .subtotals
                        .iter()
                        .map(|&i| cx::CT_SubtotalIndex {
                            val: Some(i as u32),
                            ..Default::default()
                        })
                        .collect(),
                    ..Default::default()
                })),
                ..Default::default()
            }),
            ChartExKind::BoxWhisker => Some(cx::CT_SeriesLayoutProperties {
                visibility: Some(Box::new(cx::CT_SeriesElementVisibilities {
                    mean_line: Some(false),
                    mean_marker: Some(true),
                    nonoutliers: Some(false),
                    outliers: Some(true),
                    ..Default::default()
                })),
                statistics: Some(Box::new(cx::CT_Statistics {
                    quartile_method: Some(cx::ST_QuartileMethod::Exclusive),
                    ..Default::default()
                })),
                ..Default::default()
            }),
            ChartExKind::Treemap => Some(cx::CT_SeriesLayoutProperties {
                parent_label_layout: Some(Box::new(cx::CT_ParentLabelLayout {
                    val: Some(cx::ST_ParentLabelLayout::Overlapping),
                    ..Default::default()
                })),
                ..Default::default()
            }),
            ChartExKind::Sunburst => None,
        };
        cx::CT_Series {
            layout_id: Some(self.kind.layout()),
            unique_id: Some(new_guid()),
            tx: Some(Box::new(cx::CT_Text {
                choice: Some(cx::CT_Text_Choice::TxData(Box::new(cx::CT_TextData {
                    choice: vec![
                        cx::CT_TextData_Choice::F(Box::new(cx::CT_Formula {
                            value: format!("{DATA_SHEET}!${}$1", column_name(col)),
                            ..Default::default()
                        })),
                        cx::CT_TextData_Choice::V(s.name.clone()),
                    ],
                    ..Default::default()
                }))),
                ..Default::default()
            })),
            data_labels,
            data_id: Some(Box::new(cx::CT_DataId {
                val: Some(index as u32),
                ..Default::default()
            })),
            layout_pr: layout_pr.map(Box::new),
            ..Default::default()
        }
    }

    /// The chart part XML.
    pub fn to_xml(&self) -> Result<String> {
        let bytes = cx::elements::CHART_SPACE.to_bytes(&self.to_chart_space(None)?);
        String::from_utf8(bytes).map_err(|e| Error::InvalidDocument(e.to_string()))
    }

    /// The data grid of the embedded workbook: the category levels in the
    /// first columns (outermost first), then one column per series, under a
    /// header row with the series names.
    pub fn data_sheet(&self) -> sml::CT_Worksheet {
        let points = self.point_count();
        let depth = self.depth() as u32;
        let at = |col: u32, row: u32| format!("{}{row}", column_name(col));
        let mut rows: Vec<sml::CT_Row> = (1..=points as u32 + 1)
            .map(|r| sml::CT_Row {
                r: Some(r),
                ..Default::default()
            })
            .collect();
        for (i, s) in self.series.iter().enumerate() {
            rows[0].c.push(text_cell(&at(depth + 1 + i as u32, 1), &s.name));
        }
        for (p, row) in rows.iter_mut().skip(1).enumerate() {
            let r = p as u32 + 2;
            if let Some(path) = self.categories.get(p) {
                for (level, label) in path.iter().enumerate() {
                    row.c.push(text_cell(&at(level as u32 + 1, r), label));
                }
            }
            for (i, s) in self.series.iter().enumerate() {
                if let Some(v) = s.values.get(p) {
                    row.c.extend(number_cell(&at(depth + 1 + i as u32, r), *v));
                }
            }
        }
        sml::CT_Worksheet {
            sheet_data: Some(Box::new(sml::CT_SheetData {
                row: rows,
                ..Default::default()
            })),
            ..Default::default()
        }
    }
}

/// Adds `chart` as a new chartex part under `host_dir` (e.g. `/word`,
/// `/ppt`) and relates it from `source` (the part whose drawing shows it).
pub fn insert_chart_ex(
    pkg: &mut Package,
    source: &PartName,
    host_dir: &str,
    chart: &ChartEx,
    data: ChartData,
) -> Result<InsertedChart> {
    if !pkg.contains(source) {
        return Err(Error::MissingPart(source.to_string()));
    }
    chart.validate()?;
    let dir = host_dir.trim_end_matches('/');
    let part = pkg.next_part_name(&format!("{dir}/charts/chartEx{{}}.xml"))?;
    pkg.add_part(part.clone(), ms_content_types::CHART_EX, Vec::new())?;
    let workbook = match data {
        ChartData::EmbeddedWorkbook => {
            let wb = pkg.next_part_name(&format!("{dir}/embeddings/Microsoft_Excel_Worksheet{{}}.xlsx"))?;
            pkg.add_part(
                wb.clone(),
                XLSX_CONTENT_TYPE,
                workbook_with_sheet(&chart.data_sheet()),
            )?;
            let id = pkg.add_relationship(Some(&part), rel_types::PACKAGE, &wb)?;
            Some((wb, id))
        }
        ChartData::InChart => None,
    };
    let space = chart.to_chart_space(workbook.as_ref().map(|(_, id)| id.as_str()))?;
    pkg.set_part_data(&part, cx::elements::CHART_SPACE.to_bytes(&space))?;
    let rel_id = pkg.add_relationship(Some(source), ms_rel_types::CHART_EX, &part)?;
    Ok(InsertedChart {
        part,
        rel_id,
        workbook: workbook.map(|(wb, _)| wb),
    })
}

/// `a:graphicData` showing the chartex part related with `rel_id`.
pub fn chart_ex_graphic_data(rel_id: &str) -> dml::CT_GraphicalObjectData {
    let reference = cx::CT_RelId {
        r_id: Some(rel_id.to_owned()),
        ..Default::default()
    };
    dml::CT_GraphicalObjectData {
        uri: Some(CHART_EX_URI.to_owned()),
        any: vec![RawElement::from_typed(&reference, Ns::CX, "chart")],
        ..Default::default()
    }
}

/// The relationship id of the chartex part referenced by `graphicData`
/// (given as raw XML, as it appears inside `mc:AlternateContent`).
pub fn chart_ex_rel_id(graphic_data: &RawElement) -> Option<String> {
    if graphic_data.attr(Ns::NONE, "uri") != Some(CHART_EX_URI) {
        return None;
    }
    graphic_data
        .child(Ns::CX, "chart")
        .and_then(|e| e.attr(Ns::R, "id"))
        .map(str::to_owned)
}

/// A series read from a chartex part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartExSeriesInfo {
    /// Series name.
    pub name: Option<String>,
    /// Layout as written (`waterfall`, `funnel`, …).
    pub layout: Option<String>,
    /// Values (sizes for sunburst and treemap charts); `None` for a missing point.
    pub values: Vec<Option<f64>>,
}

/// The content of a chartex part.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChartExInfo {
    /// Kind of the first series, when it is one this crate writes.
    pub kind: Option<ChartExKind>,
    /// Title text.
    pub title: Option<String>,
    /// Category path of each point of the first series, outermost level first.
    pub categories: Vec<Vec<String>>,
    /// The series.
    pub series: Vec<ChartExSeriesInfo>,
    /// Subtotal points of a waterfall chart.
    pub subtotals: Vec<usize>,
}

fn text_of(t: &cx::CT_Text) -> Option<String> {
    match t.choice.as_ref()? {
        cx::CT_Text_Choice::TxData(d) => d.choice.iter().find_map(|c| match c {
            cx::CT_TextData_Choice::V(v) => Some(v.clone()),
            _ => None,
        }),
        cx::CT_Text_Choice::Rich(body) => {
            let mut out = String::new();
            for (i, p) in body.p.iter().enumerate() {
                if i > 0 {
                    out.push('\n');
                }
                for r in &p.text_run {
                    if let dml::EG_TextRun::R(r) = r {
                        out.push_str(r.t.as_deref().unwrap_or_default());
                    }
                }
            }
            Some(out)
        }
        cx::CT_Text_Choice::Other(_) => None,
    }
}

/// Points of a level by index. Indices past a million are ignored, and a
/// declared count only extends the list up to 65 536 points, so that a
/// small malformed part cannot make the reader allocate without bound.
fn level_points<T: Clone>(count: Option<u32>, pts: impl Iterator<Item = (Option<u32>, T)>) -> Vec<Option<T>> {
    const MAX_INDEX: usize = 1 << 20;
    let pts: Vec<(usize, T)> = pts
        .enumerate()
        .map(|(n, (idx, v))| (idx.map_or(n, |i| i as usize), v))
        .filter(|(i, _)| *i < MAX_INDEX)
        .collect();
    let present = pts.iter().map(|(i, _)| i + 1).max().unwrap_or(0);
    let declared = count.map_or(0, |c| (c as usize).min(1 << 16));
    let mut out = vec![None; present.max(declared)];
    for (i, v) in pts {
        out[i] = Some(v);
    }
    out
}

/// Reads a chartex part.
pub fn read_chart_ex(xml: &[u8]) -> Result<ChartExInfo> {
    let space = cx::elements::CHART_SPACE
        .parse_bytes(xml)
        .map_err(|source| Error::Xml {
            part: "chartex".into(),
            source,
        })?;
    let mut info = ChartExInfo::default();
    let data = space
        .chart_data
        .as_ref()
        .map(|d| d.data.as_slice())
        .unwrap_or(&[]);
    let Some(cx::CT_ChartSpace_Choice::Chart(chart)) = &space.choice else {
        return Ok(info);
    };
    info.title = chart
        .title
        .as_ref()
        .and_then(|t| t.tx.as_ref())
        .and_then(|t| text_of(t));
    let series = chart
        .plot_area
        .as_ref()
        .and_then(|p| p.plot_area_region.as_ref())
        .map(|r| r.series.as_slice())
        .unwrap_or(&[]);
    for (n, s) in series.iter().enumerate() {
        let d = s
            .data_id
            .as_ref()
            .and_then(|d| d.val)
            .and_then(|id| data.iter().find(|d| d.id == Some(id)));
        let mut values = Vec::new();
        for c in d.map(|d| d.choice.as_slice()).unwrap_or(&[]) {
            match c {
                cx::CT_Data_Choice::NumDim(dim) if values.is_empty() => {
                    if let Some(lvl) = dim.choice.iter().find_map(|c| match c {
                        cx::CT_NumericDimension_Choice::Lvl(l) => Some(l),
                        _ => None,
                    }) {
                        values = level_points(lvl.pt_count, lvl.pt.iter().map(|p| (p.idx, p.value)));
                    }
                }
                cx::CT_Data_Choice::StrDim(dim)
                    if n == 0 && dim.type_ == Some(ST_StringDimensionType::Cat) =>
                {
                    // Levels from the leaf outwards.
                    let levels: Vec<Vec<Option<String>>> = dim
                        .choice
                        .iter()
                        .filter_map(|c| match c {
                            cx::CT_StringDimension_Choice::Lvl(l) => Some(level_points(
                                l.pt_count,
                                l.pt.iter().map(|p| (p.idx, p.value.clone())),
                            )),
                            _ => None,
                        })
                        .collect();
                    let points = levels.iter().map(Vec::len).max().unwrap_or(0);
                    info.categories = (0..points)
                        .map(|p| {
                            levels
                                .iter()
                                .rev()
                                .map(|l| l.get(p).cloned().flatten().unwrap_or_default())
                                .collect()
                        })
                        .collect();
                }
                _ => {}
            }
        }
        if n == 0 {
            info.kind = s.layout_id.and_then(ChartExKind::from_layout);
            info.subtotals = s
                .layout_pr
                .as_ref()
                .and_then(|l| l.subtotals.as_ref())
                .map(|t| t.idx.iter().filter_map(|i| i.val).map(|v| v as usize).collect())
                .unwrap_or_default();
        }
        info.series.push(ChartExSeriesInfo {
            name: s.tx.as_ref().and_then(|t| text_of(t)),
            layout: s.layout_id.map(|l| openxml_xml::XmlValue::to_xml_string(&l)),
            values,
        });
    }
    Ok(info)
}

#[cfg(test)]
mod tests;
