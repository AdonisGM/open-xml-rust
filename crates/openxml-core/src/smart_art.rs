//! SmartArt diagrams (ECMA-376 Part 1 §21.4): the nodes and their text,
//! read from a diagram's data part, for any host (Word, Excel, PowerPoint).
//!
//! A diagram is a graphic frame whose `a:graphicData` holds `dgm:relIds`;
//! its data part lists points (the nodes, plus presentation and transition
//! points) and the connections that make the nodes a tree.

use std::collections::HashMap;

use openxml_opc::{Package, PartName};
use openxml_schema::{dml, dml_diagram as dgm};
use openxml_xml::{Ns, RawElement, XmlValue};

use crate::part::read_part;
use crate::{Error, Result};

/// `uri` of `a:graphicData` holding a SmartArt diagram.
pub const DIAGRAM_URI: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";

/// A SmartArt diagram.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmartArt {
    /// Identifier of its layout (`urn:microsoft.com/office/officeart/2005/8/layout/orgChart1`).
    pub layout: Option<String>,
    /// The top-level nodes, in order.
    pub nodes: Vec<SmartArtNode>,
}

impl SmartArt {
    /// The text of every node, depth first, indented by level (as the
    /// diagram's text pane shows it).
    pub fn outline(&self) -> String {
        fn walk(nodes: &[SmartArtNode], level: usize, out: &mut Vec<String>) {
            for n in nodes {
                out.push(format!("{}{}", "  ".repeat(level), n.text));
                walk(&n.children, level + 1, out);
            }
        }
        let mut out = Vec::new();
        walk(&self.nodes, 0, &mut out);
        out.join("\n")
    }
}

/// A node of a diagram.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmartArtNode {
    /// Its text (paragraphs separated by line breaks); empty for a node
    /// still showing its placeholder.
    pub text: String,
    /// The placeholder text shown while the node is empty (`[Text]`).
    pub placeholder: Option<String>,
    /// Whether it is an assistant node (organization charts).
    pub assistant: bool,
    /// Its child nodes, in order.
    pub children: Vec<SmartArtNode>,
}

/// The relationship ids of a diagram's data and layout parts, if
/// `graphic_data` (raw `a:graphicData`) shows a diagram.
pub fn diagram_rel_ids(graphic_data: &RawElement) -> Option<(String, Option<String>)> {
    if graphic_data.attr(Ns::NONE, "uri") != Some(DIAGRAM_URI) {
        return None;
    }
    let ids = graphic_data.child(Ns::DGM, "relIds")?;
    Some((
        ids.attr(Ns::R, "dm")?.to_owned(),
        ids.attr(Ns::R, "lo").map(str::to_owned),
    ))
}

/// The same for typed graphic data.
pub fn diagram_rel_ids_of(data: &dml::CT_GraphicalObjectData) -> Option<(String, Option<String>)> {
    if data.uri.as_deref() != Some(DIAGRAM_URI) {
        return None;
    }
    diagram_rel_ids(&RawElement::from_typed(data, Ns::A, "graphicData"))
}

fn text_of(body: &dml::CT_TextBody) -> String {
    body.p
        .iter()
        .map(|p| {
            let mut s = String::new();
            for r in &p.text_run {
                match r {
                    dml::EG_TextRun::R(r) => s.push_str(r.t.as_deref().unwrap_or_default()),
                    dml::EG_TextRun::Br(_) => s.push('\n'),
                    dml::EG_TextRun::Fld(f) => s.push_str(f.t.as_deref().unwrap_or_default()),
                    dml::EG_TextRun::Other(_) => {}
                }
            }
            s
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Reads the diagram whose data part is related from `host` with
/// `data_rel` (and layout part with `layout_rel`).
pub fn read_smart_art(
    pkg: &Package,
    host: &PartName,
    data_rel: &str,
    layout_rel: Option<&str>,
) -> Result<SmartArt> {
    let target = |rel: &str| {
        pkg.relationship_target(Some(host), rel)
            .filter(|p| pkg.contains(p))
            .ok_or_else(|| Error::InvalidDocument(format!("diagram relationship {rel} of {host}")))
    };
    let data = read_part(pkg, &target(data_rel)?, &dgm::elements::DATA_MODEL)?;
    let layout = match layout_rel {
        Some(rel) => read_part(pkg, &target(rel)?, &dgm::elements::LAYOUT_DEF)?.unique_id,
        None => None,
    };
    let points: Vec<&dgm::CT_Pt> = data.pt_lst.iter().flat_map(|l| l.pt.iter()).collect();
    let key = |id: &Option<dgm::ST_ModelId>| id.as_ref().map(XmlValue::to_xml_string);
    let by_id: HashMap<String, &dgm::CT_Pt> = points
        .iter()
        .filter_map(|p| key(&p.model_id).map(|id| (id, *p)))
        .collect();
    // Parent-of connections, in each parent's order.
    let mut children: HashMap<String, Vec<(u32, String)>> = HashMap::new();
    for c in data.cxn_lst.iter().flat_map(|l| l.cxn.iter()) {
        if !matches!(c.type_, None | Some(dgm::ST_CxnType::ParOf)) {
            continue;
        }
        if let (Some(src), Some(dest)) = (key(&c.src_id), key(&c.dest_id)) {
            children
                .entry(src)
                .or_default()
                .push((c.src_ord.unwrap_or(0), dest));
        }
    }
    for list in children.values_mut() {
        list.sort_by_key(|(ord, _)| *ord);
    }
    /// Each point is expanded once: a connection list that reaches a point
    /// twice (a cycle, or shared children) cannot make the tree grow.
    fn build(
        id: &str,
        by_id: &HashMap<String, &dgm::CT_Pt>,
        children: &HashMap<String, Vec<(u32, String)>>,
        seen: &mut std::collections::HashSet<String>,
    ) -> Vec<SmartArtNode> {
        let mut out = Vec::new();
        for (_, child) in children.get(id).map(Vec::as_slice).unwrap_or(&[]) {
            let Some(p) = by_id.get(child) else { continue };
            if !matches!(p.type_, None | Some(dgm::ST_PtType::Node | dgm::ST_PtType::Asst)) {
                continue;
            }
            if !seen.insert(child.clone()) {
                continue;
            }
            let text = p.t.as_deref().map(text_of).unwrap_or_default();
            let set = p.pr_set.as_deref();
            out.push(SmartArtNode {
                placeholder: set
                    .filter(|s| s.phldr == Some(true) && text.is_empty())
                    .and_then(|s| s.phldr_t.clone()),
                text,
                assistant: p.type_ == Some(dgm::ST_PtType::Asst),
                children: build(child, by_id, children, seen),
            });
        }
        out
    }
    let root = points
        .iter()
        .find(|p| p.type_ == Some(dgm::ST_PtType::Doc))
        .and_then(|p| key(&p.model_id));
    Ok(SmartArt {
        layout,
        nodes: root
            .map(|r| {
                let mut seen = std::collections::HashSet::from([r.clone()]);
                build(&r, &by_id, &children, &mut seen)
            })
            .unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DGM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
    const A: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";

    fn package(data: &str) -> (Package, PartName) {
        let mut pkg = Package::new();
        let host = PartName::new("/ppt/slides/slide1.xml").unwrap();
        pkg.add_part(host.clone(), "application/xml", b"<x/>".to_vec())
            .unwrap();
        let part = PartName::new("/ppt/diagrams/data1.xml").unwrap();
        pkg.add_part(part.clone(), "application/xml", data.as_bytes().to_vec())
            .unwrap();
        let id = pkg
            .add_relationship(Some(&host), openxml_opc::known::rel_types::DIAGRAM_DATA, &part)
            .unwrap();
        assert_eq!(id, "rId1");
        (pkg, host)
    }

    #[test]
    fn nodes_form_a_tree_in_connection_order() {
        let (pkg, host) = package(&format!(
            r#"<dgm:dataModel xmlns:dgm="{DGM}" xmlns:a="{A}"><dgm:ptLst>
            <dgm:pt modelId="0" type="doc"/>
            <dgm:pt modelId="1"><dgm:t><a:p><a:r><a:t>B</a:t></a:r><a:br/><a:r><a:t>line</a:t></a:r></a:p><a:p><a:fld id="{{1}}" type="x"><a:t>F</a:t></a:fld></a:p></dgm:t></dgm:pt>
            <dgm:pt modelId="2"><dgm:t><a:p><a:r><a:t>A</a:t></a:r></a:p></dgm:t></dgm:pt>
            <dgm:pt modelId="3" type="pres"/>
            <dgm:pt modelId="4" type="asst"><dgm:prSet phldr="1" phldrT="[Text]"/></dgm:pt>
            </dgm:ptLst><dgm:cxnLst>
            <dgm:cxn modelId="10" srcId="0" destId="1" srcOrd="1" destOrd="0"/>
            <dgm:cxn modelId="11" srcId="0" destId="2" srcOrd="0" destOrd="0"/>
            <dgm:cxn modelId="12" type="presOf" srcId="2" destId="3" srcOrd="0" destOrd="0"/>
            <dgm:cxn modelId="13" srcId="2" destId="3" srcOrd="0" destOrd="0"/>
            <dgm:cxn modelId="14" srcId="2" destId="4" srcOrd="1" destOrd="0"/>
            <dgm:cxn modelId="15" srcId="4" destId="2" srcOrd="0" destOrd="0"/>
            <dgm:cxn modelId="16" srcId="2" destId="99" srcOrd="2" destOrd="0"/>
            </dgm:cxnLst></dgm:dataModel>"#
        ));
        let d = read_smart_art(&pkg, &host, "rId1", None).unwrap();
        assert_eq!(d.layout, None);
        assert_eq!(d.nodes[0].text, "A");
        assert_eq!(d.nodes[1].text, "B\nline\nF");
        let asst = &d.nodes[0].children[0];
        assert!(asst.assistant);
        assert_eq!(asst.placeholder.as_deref(), Some("[Text]"));
        // A connection back to an ancestor is not followed.
        assert!(asst.children.is_empty());
        assert_eq!(d.outline(), "A\n  \nB\nline\nF");
        assert!(read_smart_art(&pkg, &host, "rId9", None).is_err());
        assert!(read_smart_art(&pkg, &host, "rId1", Some("rId9")).is_err());
    }

    #[test]
    fn shared_children_are_expanded_once() {
        // Thirty levels where every node has the same two children would be
        // 2^30 nodes when expanded naively.
        let mut pts = String::from(r#"<dgm:pt modelId="0" type="doc"/>"#);
        let mut cxns = String::new();
        for level in 1..=30 {
            for side in 0..2 {
                pts.push_str(&format!(r#"<dgm:pt modelId="{}"/>"#, level * 2 + side));
                for parent_side in 0..2 {
                    let parent = if level == 1 {
                        0
                    } else {
                        (level - 1) * 2 + parent_side
                    };
                    cxns.push_str(&format!(
                        r#"<dgm:cxn modelId="{}{}{}" srcId="{parent}" destId="{}" srcOrd="{side}" destOrd="0"/>"#,
                        1000 + level,
                        side,
                        parent_side,
                        level * 2 + side
                    ));
                }
            }
        }
        let (pkg, host) = package(&format!(
            r#"<dgm:dataModel xmlns:dgm="{DGM}"><dgm:ptLst>{pts}</dgm:ptLst><dgm:cxnLst>{cxns}</dgm:cxnLst></dgm:dataModel>"#
        ));
        let d = read_smart_art(&pkg, &host, "rId1", None).unwrap();
        fn count(nodes: &[SmartArtNode]) -> usize {
            nodes.iter().map(|n| 1 + count(&n.children)).sum()
        }
        assert_eq!(count(&d.nodes), 60, "each point once");
    }

    #[test]
    fn graphic_data_names_the_parts() {
        let raw = RawElement::parse(&format!(
            r#"<a:graphicData xmlns:a="{A}" uri="{DIAGRAM_URI}"><dgm:relIds xmlns:dgm="{DGM}" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:dm="rId2" r:lo="rId3"/></a:graphicData>"#
        ))
        .unwrap();
        assert_eq!(diagram_rel_ids(&raw), Some(("rId2".into(), Some("rId3".into()))));
        let other = RawElement::parse(&format!(r#"<a:graphicData xmlns:a="{A}" uri="urn:x"/>"#)).unwrap();
        assert_eq!(diagram_rel_ids(&other), None);
        assert_eq!(diagram_rel_ids_of(&dml::CT_GraphicalObjectData::default()), None);
    }
}
