//! Charts in Word documents (DrawingML charts and Office 2016 charts from
//! `openxml-chart`).

use openxml_chart::{
    CHART_EX_REQUIRES, Chart, ChartData, ChartEx, ChartExInfo, ChartInfo, chart_ex_graphic_data,
    chart_ex_rel_id, chart_rel_id, graphic_data, insert_chart, insert_chart_ex, read_chart, read_chart_ex,
};
use openxml_core::image::tiny_png;
use openxml_core::{Error, Length, Result};
use openxml_opc::known::rel_types;
use openxml_schema::{dml, wml};
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, RawElement};

use crate::document::Document;
use crate::drawing::{Floating, FrameInfo, drawing, frames};
use crate::paragraph::ParagraphMut;
use crate::text::{self, RunItem};
use crate::walk;

/// `a:graphicData/@uri` of a picture.
const PICTURE_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";

impl ParagraphMut<'_> {
    /// Appends a chart, inline or floating. The chart data is stored in an
    /// embedded workbook so that Word's "Edit Data" works. Returns the
    /// drawing object id.
    pub fn add_chart(
        &mut self,
        chart: &Chart,
        width: Length,
        height: Length,
        floating: Option<&Floating>,
    ) -> Result<u32> {
        let part = self.part.clone();
        let inserted = insert_chart(
            &mut self.shared.package,
            &part,
            "/word",
            chart,
            ChartData::EmbeddedWorkbook,
        )?;
        let name = format!("Chart {}", self.shared.next_drawing_id + 1);
        Ok(self.add_graphic(graphic_data(&inserted.rel_id), width, height, &name, floating))
    }
}

impl ParagraphMut<'_> {
    /// Appends an Office 2016 chart (waterfall, box and whisker, sunburst,
    /// treemap), inline or floating, with its data in an embedded workbook.
    /// Returns the drawing object id.
    ///
    /// As in Word, the chart is alternate content: Word 2016 and later show
    /// the chart, and other consumers a picture in its place. Word stores a
    /// rendering of the chart there; this crate cannot render charts, so the
    /// picture is a blank placeholder (a 1×1 grey image stretched to the
    /// chart's size). Word also writes chart style and colour parts, which
    /// are not written here.
    ///
    /// ```
    /// use openxml_chart::{ChartEx, ChartExKind, Series};
    /// use openxml_docx::{Document, Length};
    ///
    /// let mut doc = Document::new();
    /// let chart = ChartEx::new(ChartExKind::Treemap)
    ///     .category_paths([["Fruit", "Apple"], ["Fruit", "Pear"], ["Veg", "Leek"]])
    ///     .series(Series::new("Units", [5.0, 3.0, 2.0]));
    /// doc.add_paragraph("").add_chart_ex(&chart, Length::cm(15.0), Length::cm(8.0), None)?;
    /// let doc = Document::from_bytes(&doc.to_bytes()?)?;
    /// assert_eq!(doc.charts_ex()?[0].categories[1], ["Fruit", "Pear"]);
    /// # Ok::<(), openxml_docx::Error>(())
    /// ```
    pub fn add_chart_ex(
        &mut self,
        chart: &ChartEx,
        width: Length,
        height: Length,
        floating: Option<&Floating>,
    ) -> Result<u32> {
        if width.as_emu() <= 0 || height.as_emu() <= 0 {
            return Err(Error::InvalidArgument("chart size must be positive".into()));
        }
        chart.validate()?;
        let part = self.part.clone();
        let inserted = insert_chart_ex(
            &mut self.shared.package,
            &part,
            "/word",
            chart,
            ChartData::EmbeddedWorkbook,
        )?;
        let package = &mut self.shared.package;
        let image = package.next_part_name("/word/media/image{}.png")?;
        package.add_part(image.clone(), "image/png", tiny_png(1, 1))?;
        let image_rel = package.add_relationship(Some(&part), rel_types::IMAGE, &image)?;

        self.shared.next_drawing_id += 1;
        let id = self.shared.next_drawing_id;
        let info = FrameInfo {
            id,
            name: format!("Chart {id}"),
            ..Default::default()
        };
        let choice = drawing(
            chart_ex_graphic_data(&inserted.rel_id),
            width,
            height,
            &info,
            floating,
        );
        let mut fallback = drawing(
            placeholder_picture(&image_rel, &info, width, height),
            width,
            height,
            &info,
            floating,
        );
        lock_frame(&mut fallback);
        let alternate = mce::alternate_content(
            CHART_EX_REQUIRES,
            vec![RawElement::from_typed(&choice, Ns::W, "drawing")],
            vec![RawElement::from_typed(&fallback, Ns::W, "drawing")],
        );
        self.p.p_content.push(wml::EG_PContent::R(Box::new(wml::CT_R {
            run_inner_content: vec![wml::EG_RunInnerContent::Other(Box::new(alternate))],
            ..Default::default()
        })));
        self.declare_on_root(&[(Ns::MC.prefix(), Ns::MC.uri()), CHART_EX_REQUIRES]);
        Ok(id)
    }
}

/// The locked picture Word puts in place of a chart for consumers without
/// Office 2016 charts.
fn placeholder_picture(
    rel_id: &str,
    info: &FrameInfo,
    width: Length,
    height: Length,
) -> dml::CT_GraphicalObjectData {
    let xml = format!(
        r#"<pic:pic xmlns:pic="{PICTURE_URI}" xmlns:a="{a}" xmlns:r="{r}"><pic:nvPicPr><pic:cNvPr id="{id}" name="{name}"/><pic:cNvPicPr><a:picLocks noGrp="1" noRot="1" noChangeAspect="1" noMove="1" noResize="1" noEditPoints="1" noAdjustHandles="1" noChangeArrowheads="1" noChangeShapeType="1"/></pic:cNvPicPr></pic:nvPicPr><pic:blipFill><a:blip r:embed="{rel_id}"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic>"#,
        a = Ns::A.uri(),
        r = Ns::R.uri(),
        id = info.id,
        name = info.name,
        cx = width.as_emu(),
        cy = height.as_emu(),
    );
    dml::CT_GraphicalObjectData {
        uri: Some(PICTURE_URI.to_owned()),
        any: vec![RawElement::parse(&xml).expect("well-formed picture")],
        ..Default::default()
    }
}

/// Locks the frame of the placeholder picture as Word does.
fn lock_frame(d: &mut wml::CT_Drawing) {
    let locks = || dml::CT_GraphicalObjectFrameLocking {
        no_grp: Some(true),
        no_drilldown: Some(true),
        no_select: Some(true),
        no_change_aspect: Some(true),
        no_move: Some(true),
        no_resize: Some(true),
        ..Default::default()
    };
    for c in &mut d.choice {
        let frame = match c {
            wml::CT_Drawing_Choice::Inline(i) => &mut i.c_nv_graphic_frame_pr,
            wml::CT_Drawing_Choice::Anchor(a) => &mut a.c_nv_graphic_frame_pr,
            _ => continue,
        };
        frame.get_or_insert_with(Box::default).graphic_frame_locks = Some(Box::new(locks()));
    }
}

/// Relationship ids of the Office 2016 charts shown in `blocks`, in order:
/// inside alternate content (the branch Word 2016 selects) or directly in a
/// drawing.
fn chart_ex_ids(blocks: &[wml::EG_BlockLevelElts], root: &[openxml_xml::RawAttribute]) -> Vec<String> {
    let config = Config::all_known().understand(CHART_EX_REQUIRES.1);
    let mut ids = Vec::new();
    let from_tree = |e: &RawElement, ids: &mut Vec<String>| {
        ids.extend(
            e.descendants()
                .into_iter()
                .filter(|d| d.name.is(Ns::A, "graphicData"))
                .filter_map(chart_ex_rel_id),
        );
    };
    walk::walk_blocks_ref(blocks, &mut |p: &wml::CT_P| {
        for r in text::runs(&p.p_content) {
            for item in text::run_items(r) {
                match item {
                    RunItem::Foreign(e) => {
                        if let Some(branch) = mce::selected_branch(e, &config, root) {
                            from_tree(branch, &mut ids);
                        }
                    }
                    RunItem::Content(wml::EG_RunInnerContent::Drawing(d)) => {
                        for f in frames(d) {
                            if let Some(data) = f.data {
                                from_tree(&RawElement::from_typed(data, Ns::A, "graphicData"), &mut ids);
                            }
                        }
                    }
                    RunItem::Content(_) => {}
                }
            }
        }
    });
    ids
}

impl Document {
    /// Appends a paragraph holding an inline chart.
    ///
    /// ```
    /// use openxml_chart::{Chart, ChartKind, Series};
    /// use openxml_docx::{Document, Length};
    ///
    /// let mut doc = Document::new();
    /// let chart = Chart::new(ChartKind::Line)
    ///     .title("Visitors")
    ///     .categories(["Mon", "Tue", "Wed"])
    ///     .series(Series::new("Site", [120.0, 180.0, 150.0]));
    /// doc.add_chart(&chart, Length::cm(15.0), Length::cm(8.0))?;
    /// let doc = Document::from_bytes(&doc.to_bytes()?)?;
    /// assert_eq!(doc.charts()?[0].title.as_deref(), Some("Visitors"));
    /// # Ok::<(), openxml_docx::Error>(())
    /// ```
    pub fn add_chart(&mut self, chart: &Chart, width: Length, height: Length) -> Result<ParagraphMut<'_>> {
        let mut p = self.add_paragraph("");
        p.add_chart(chart, width, height, None)?;
        Ok(p)
    }

    /// The SmartArt diagrams of the document body, in reading order.
    pub fn smart_art(&self) -> Result<Vec<openxml_core::smart_art::SmartArt>> {
        let mut ids = Vec::new();
        walk::walk_blocks_ref(&self.body().block_level_elts, &mut |p: &wml::CT_P| {
            for r in text::runs(&p.p_content) {
                for c in &r.run_inner_content {
                    if let wml::EG_RunInnerContent::Drawing(d) = c {
                        ids.extend(
                            frames(d)
                                .into_iter()
                                .filter_map(|f| f.data.and_then(openxml_core::smart_art::diagram_rel_ids_of)),
                        );
                    }
                }
            }
        });
        ids.iter()
            .map(|(dm, lo)| {
                openxml_core::smart_art::read_smart_art(
                    &self.shared.package,
                    &self.shared.main_part,
                    dm,
                    lo.as_deref(),
                )
            })
            .collect()
    }

    /// The Office 2016 charts of the document body, in reading order.
    pub fn charts_ex(&self) -> Result<Vec<ChartExInfo>> {
        let main = &self.shared.main_part;
        chart_ex_ids(&self.body().block_level_elts, &self.main.extra_attrs)
            .iter()
            .map(|id| {
                let part = self
                    .shared
                    .package
                    .relationship_target(Some(main), id)
                    .ok_or_else(|| Error::InvalidDocument(format!("chart relationship {id} of {main}")))?;
                let data = self
                    .shared
                    .package
                    .part(&part)
                    .ok_or_else(|| Error::MissingPart(part.to_string()))?;
                read_chart_ex(data.data())
            })
            .collect()
    }

    /// The charts of the document body, in reading order.
    pub fn charts(&self) -> Result<Vec<ChartInfo>> {
        let mut ids = Vec::new();
        walk::walk_blocks_ref(&self.body().block_level_elts, &mut |p: &wml::CT_P| {
            for r in text::runs(&p.p_content) {
                for c in &r.run_inner_content {
                    if let wml::EG_RunInnerContent::Drawing(d) = c {
                        ids.extend(
                            frames(d)
                                .into_iter()
                                .filter_map(|f| f.data.and_then(chart_rel_id)),
                        );
                    }
                }
            }
        });
        let main = &self.shared.main_part;
        ids.iter()
            .map(|id| {
                let part = self
                    .shared
                    .package
                    .relationship_target(Some(main), id)
                    .ok_or_else(|| Error::InvalidDocument(format!("chart relationship {id} of {main}")))?;
                let data = self
                    .shared
                    .package
                    .part(&part)
                    .ok_or_else(|| Error::MissingPart(part.to_string()))?;
                read_chart(data.data())
            })
            .collect()
    }
}
