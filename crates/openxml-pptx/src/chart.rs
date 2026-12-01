//! Charts on slides (DrawingML charts and Office 2016 charts from
//! `openxml-chart`).

use openxml_chart::{
    CHART_EX_REQUIRES, Chart, ChartData, ChartEx, ChartExInfo, ChartInfo, chart_ex_graphic_data,
    chart_ex_rel_id, chart_rel_id, graphic_data, insert_chart, insert_chart_ex, read_chart, read_chart_ex,
};
use openxml_core::image::tiny_png;
use openxml_core::{Error, Length, Result};
use openxml_opc::known::rel_types;
use openxml_schema::pml;
use openxml_xml::mce::{self, Config};
use openxml_xml::{Ns, RawAttribute, RawElement};

use crate::graphic_frame::new_graphic_frame;
use crate::presentation::Presentation;
use crate::slide::SlideMut;

impl SlideMut<'_> {
    /// Adds a chart at the given position. The chart data is stored in an
    /// embedded workbook, so PowerPoint's "Edit Data" works. Returns the
    /// shape id of the graphic frame.
    ///
    /// ```
    /// use openxml_chart::{Chart, ChartKind, Series};
    /// use openxml_core::Length;
    /// use openxml_pptx::{LayoutKind, Presentation};
    ///
    /// let mut deck = Presentation::new();
    /// let mut slide = deck.add_slide(LayoutKind::TitleOnly)?;
    /// slide.set_title("Revenue")?;
    /// let chart = Chart::new(ChartKind::Column)
    ///     .categories(["Q1", "Q2"])
    ///     .series(Series::new("2024", [10.0, 12.0]));
    /// slide.add_chart(&chart, Length::cm(2.0), Length::cm(4.0), Length::cm(20.0), Length::cm(12.0))?;
    /// let bytes = deck.to_bytes()?;
    /// let deck = Presentation::from_bytes(&bytes)?;
    /// assert_eq!(deck.slide_charts(0)?[0].plots[0].series[0].values, [Some(10.0), Some(12.0)]);
    /// # Ok::<(), openxml_core::Error>(())
    /// ```
    pub fn add_chart(&mut self, chart: &Chart, x: Length, y: Length, w: Length, h: Length) -> Result<u32> {
        let slide_part = self.part_name().clone();
        let inserted = insert_chart(
            &mut self.pres.package,
            &slide_part,
            "/ppt",
            chart,
            ChartData::EmbeddedWorkbook,
        )?;
        let name = format!("Chart {}", self.next_id());
        Ok(self.add_graphic_frame(&name, graphic_data(&inserted.rel_id), x, y, w, h))
    }
}

impl SlideMut<'_> {
    /// Adds an Office 2016 chart (waterfall, box and whisker, sunburst,
    /// treemap) at the given position, with its data in an embedded
    /// workbook. Returns the shape id.
    ///
    /// As in PowerPoint, the chart is alternate content: PowerPoint 2016 and
    /// later show the chart, other consumers a picture in its place.
    /// PowerPoint stores a rendering of the chart there; this crate cannot
    /// render charts, so the picture is a blank placeholder. PowerPoint also
    /// writes chart style and colour parts, which are not written here.
    ///
    /// ```
    /// use openxml_chart::{ChartEx, ChartExKind, Series};
    /// use openxml_core::Length;
    /// use openxml_pptx::{LayoutKind, Presentation};
    ///
    /// let mut deck = Presentation::new();
    /// let mut slide = deck.add_slide(LayoutKind::Blank)?;
    /// let chart = ChartEx::new(ChartExKind::Waterfall)
    ///     .categories(["Start", "Sales", "End"])
    ///     .series(Series::new("Cash", [10.0, 5.0, 15.0]))
    ///     .subtotals([0, 2]);
    /// slide.add_chart_ex(&chart, Length::cm(2.0), Length::cm(2.0), Length::cm(20.0), Length::cm(12.0))?;
    /// let deck = Presentation::from_bytes(&deck.to_bytes()?)?;
    /// assert_eq!(deck.slide_charts_ex(0)?[0].subtotals, [0, 2]);
    /// # Ok::<(), openxml_core::Error>(())
    /// ```
    pub fn add_chart_ex(
        &mut self,
        chart: &ChartEx,
        x: Length,
        y: Length,
        w: Length,
        h: Length,
    ) -> Result<u32> {
        if w.as_emu() <= 0 || h.as_emu() <= 0 {
            return Err(Error::InvalidArgument("chart size must be positive".into()));
        }
        chart.validate()?;
        let slide_part = self.part_name().clone();
        let inserted = insert_chart_ex(
            &mut self.pres.package,
            &slide_part,
            "/ppt",
            chart,
            ChartData::EmbeddedWorkbook,
        )?;
        let package = &mut self.pres.package;
        let image = package.next_part_name("/ppt/media/image{}.png")?;
        package.add_part(image.clone(), "image/png", tiny_png(1, 1))?;
        let image_rel = package.add_relationship(Some(&slide_part), rel_types::IMAGE, &image)?;

        let id = self.next_id();
        let name = format!("Chart {}", id - 1);
        let mut frame = new_graphic_frame(id, &name, chart_ex_graphic_data(&inserted.rel_id), x, y, w, h);
        // PowerPoint writes the frame of a chartex without locks.
        if let Some(nv) = frame.nv_graphic_frame_pr.as_mut() {
            nv.c_nv_graphic_frame_pr = Some(Box::default());
        }
        let fallback = placeholder_picture(id, &name, &image_rel, x, y, w, h);
        let alternate = mce::alternate_content(
            CHART_EX_REQUIRES,
            vec![RawElement::from_typed(&frame, Ns::P, "graphicFrame")],
            vec![fallback],
        );
        let slide = self.slide();
        let root = &mut slide.data.extra_attrs;
        mce::declare_namespace(root, Ns::MC.prefix(), Ns::MC.uri());
        mce::declare_namespace(root, CHART_EX_REQUIRES.0, CHART_EX_REQUIRES.1);
        self.tree_mut()
            .choice
            .push(pml::CT_GroupShape_Choice::Other(Box::new(alternate)));
        Ok(id)
    }
}

/// The locked picture PowerPoint puts in place of a chart for consumers
/// without Office 2016 charts.
fn placeholder_picture(
    id: u32,
    name: &str,
    rel_id: &str,
    x: Length,
    y: Length,
    w: Length,
    h: Length,
) -> RawElement {
    let xml = format!(
        r#"<p:pic xmlns:p="{p}" xmlns:a="{a}" xmlns:r="{r}"><p:nvPicPr><p:cNvPr id="{id}" name="{name}"/><p:cNvPicPr><a:picLocks noGrp="1" noRot="1" noChangeAspect="1" noMove="1" noResize="1" noEditPoints="1" noAdjustHandles="1" noChangeArrowheads="1" noChangeShapeType="1"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed="{rel_id}"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr><a:xfrm><a:off x="{x}" y="{y}"/><a:ext cx="{cx}" cy="{cy}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></p:spPr></p:pic>"#,
        p = Ns::P.uri(),
        a = Ns::A.uri(),
        r = Ns::R.uri(),
        x = x.as_emu(),
        y = y.as_emu(),
        cx = w.as_emu(),
        cy = h.as_emu(),
    );
    let mut pic = RawElement::parse(&xml).expect("well-formed picture");
    // The declarations are written where needed.
    pic.attributes
        .retain(|a: &RawAttribute| !a.is_namespace_declaration());
    pic
}

/// Relationship ids of the Office 2016 charts of a shape tree, in drawing
/// order (inside alternate content, the branch PowerPoint 2016 selects).
fn chart_ex_ids(tree: &pml::CT_GroupShape, root: &[RawAttribute], config: &Config, out: &mut Vec<String>) {
    let from_raw = |e: &RawElement, out: &mut Vec<String>| {
        out.extend(
            e.descendants()
                .into_iter()
                .filter(|d| d.name.is(Ns::A, "graphicData"))
                .filter_map(chart_ex_rel_id),
        );
    };
    let foreign = |e: &RawElement, out: &mut Vec<String>| {
        if let Some(branch) = mce::selected_branch(e, config, root) {
            from_raw(branch, out);
        }
    };
    for x in tree.extra_children.iter().filter(|x| x.anchor < 2) {
        foreign(&x.element, out);
    }
    for item in &tree.choice {
        match item {
            pml::CT_GroupShape_Choice::Other(e) => foreign(e, out),
            pml::CT_GroupShape_Choice::GraphicFrame(frame) => {
                if let Some(data) = frame.graphic.as_ref().and_then(|g| g.graphic_data.as_ref()) {
                    from_raw(&RawElement::from_typed(&**data, Ns::A, "graphicData"), out);
                }
            }
            pml::CT_GroupShape_Choice::GrpSp(group) => chart_ex_ids(group, root, config, out),
            _ => {}
        }
    }
    for x in tree.extra_children.iter().filter(|x| x.anchor >= 2) {
        foreign(&x.element, out);
    }
}

fn chart_ids(tree: &pml::CT_GroupShape, out: &mut Vec<String>) {
    for item in &tree.choice {
        match item {
            pml::CT_GroupShape_Choice::GraphicFrame(frame) => {
                if let Some(id) = frame
                    .graphic
                    .as_ref()
                    .and_then(|g| g.graphic_data.as_ref())
                    .and_then(|d| chart_rel_id(d))
                {
                    out.push(id);
                }
            }
            pml::CT_GroupShape_Choice::GrpSp(group) => chart_ids(group, out),
            _ => {}
        }
    }
}

fn smart_art_ids(tree: &pml::CT_GroupShape, out: &mut Vec<(String, Option<String>)>) {
    for item in &tree.choice {
        match item {
            pml::CT_GroupShape_Choice::GraphicFrame(frame) => {
                if let Some(ids) = frame
                    .graphic
                    .as_ref()
                    .and_then(|g| g.graphic_data.as_ref())
                    .and_then(|d| openxml_core::smart_art::diagram_rel_ids_of(d))
                {
                    out.push(ids);
                }
            }
            pml::CT_GroupShape_Choice::GrpSp(group) => smart_art_ids(group, out),
            _ => {}
        }
    }
}

impl Presentation {
    /// The SmartArt diagrams of slide `index`, in drawing order (including
    /// diagrams inside groups).
    pub fn slide_smart_art(&self, index: usize) -> Result<Vec<openxml_core::smart_art::SmartArt>> {
        let slide = self
            .slides
            .get(index)
            .ok_or_else(|| Error::NotFound(format!("slide {index}")))?;
        let mut ids = Vec::new();
        if let Some(tree) = slide.data.c_sld.as_ref().and_then(|c| c.sp_tree.as_ref()) {
            smart_art_ids(tree, &mut ids);
        }
        ids.iter()
            .map(|(dm, lo)| {
                openxml_core::smart_art::read_smart_art(&self.package, &slide.part, dm, lo.as_deref())
            })
            .collect()
    }

    /// The Office 2016 charts of slide `index`, in drawing order (including
    /// charts inside groups).
    pub fn slide_charts_ex(&self, index: usize) -> Result<Vec<ChartExInfo>> {
        let slide = self
            .slides
            .get(index)
            .ok_or_else(|| Error::NotFound(format!("slide {index}")))?;
        let config = Config::all_known().understand(CHART_EX_REQUIRES.1);
        let mut ids = Vec::new();
        if let Some(tree) = slide.data.c_sld.as_ref().and_then(|c| c.sp_tree.as_ref()) {
            chart_ex_ids(tree, &slide.data.extra_attrs, &config, &mut ids);
        }
        ids.iter()
            .map(|id| {
                let part = self
                    .package
                    .relationship_target(Some(&slide.part), id)
                    .ok_or_else(|| {
                        Error::InvalidDocument(format!("chart relationship {id} of {}", slide.part))
                    })?;
                let data = self
                    .package
                    .part(&part)
                    .ok_or_else(|| Error::MissingPart(part.to_string()))?;
                read_chart_ex(data.data())
            })
            .collect()
    }

    /// The charts of slide `index`, in drawing order (including charts inside groups).
    pub fn slide_charts(&self, index: usize) -> Result<Vec<ChartInfo>> {
        let slide = self
            .slides
            .get(index)
            .ok_or_else(|| Error::NotFound(format!("slide {index}")))?;
        let mut ids = Vec::new();
        if let Some(tree) = slide.data.c_sld.as_ref().and_then(|c| c.sp_tree.as_ref()) {
            chart_ids(tree, &mut ids);
        }
        ids.iter()
            .map(|id| {
                let part = self
                    .package
                    .relationship_target(Some(&slide.part), id)
                    .ok_or_else(|| {
                        Error::InvalidDocument(format!("chart relationship {id} of {}", slide.part))
                    })?;
                let data = self
                    .package
                    .part(&part)
                    .ok_or_else(|| Error::MissingPart(part.to_string()))?;
                read_chart(data.data())
            })
            .collect()
    }
}
