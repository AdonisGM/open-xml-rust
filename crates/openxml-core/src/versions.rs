//! Which Office versions can read a package.
//!
//! Office applications read the markup of the namespaces their version
//! knows; newer markup must be ignorable or have a fallback
//! (markup compatibility, ECMA-376 Part 3). [`minimum_version`] processes
//! every part as each Office version would (knowing the Microsoft extension
//! namespaces of that version and before) and reports the first version for
//! which nothing is a mismatch, with what an older one would fail on.
//!
//! ```
//! use openxml_core::versions::{OfficeVersion, minimum_version};
//! # use openxml_opc::{Package, PartName};
//!
//! # let mut pkg = Package::new();
//! # let doc = PartName::new("/word/document.xml")?;
//! // A paragraph with Word 2010 markup that is not declared ignorable.
//! # let xml = r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
//! #   xmlns:w14="http://schemas.microsoft.com/office/word/2010/wordml"><w:body>
//! #   <w:p w14:paraId="00000001"/></w:body></w:document>"#;
//! # pkg.add_part(doc.clone(), openxml_opc::known::content_types::WML_DOCUMENT, xml.as_bytes().to_vec())?;
//! # pkg.add_relationship(None, openxml_opc::known::rel_types::OFFICE_DOCUMENT, &doc)?;
//! let report = minimum_version(&pkg);
//! assert_eq!(report.minimum, Some(OfficeVersion::Office2010));
//! assert!(report.reasons[0].contains("/word/document.xml"));
//! # Ok::<(), openxml_core::Error>(())
//! ```

use openxml_opc::Package;
use openxml_xml::mce::{self, Config, IssueKind};
use openxml_xml::{Ns, decode_xml_bytes};

/// An Office version, as the Open XML SDK names file format versions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OfficeVersion {
    /// Office 2007 (application version 12).
    Office2007,
    /// Office 2010 (14).
    Office2010,
    /// Office 2013 (15).
    Office2013,
    /// Office 2016 (16).
    Office2016,
    /// Office 2019 (16).
    Office2019,
    /// Office 2021 (16).
    Office2021,
    /// Microsoft 365 (16).
    Microsoft365,
}

impl OfficeVersion {
    /// Every version, oldest first.
    pub const ALL: [OfficeVersion; 7] = [
        OfficeVersion::Office2007,
        OfficeVersion::Office2010,
        OfficeVersion::Office2013,
        OfficeVersion::Office2016,
        OfficeVersion::Office2019,
        OfficeVersion::Office2021,
        OfficeVersion::Microsoft365,
    ];

    /// The newest version an application version (`AppVersion` in
    /// `docProps/app.xml`, such as `14.0300`) can be: 16 is every version
    /// from Office 2016 to Microsoft 365.
    pub fn from_app_version(app_version: &str) -> Option<OfficeVersion> {
        let major: u32 = app_version.split('.').next()?.trim().parse().ok()?;
        Some(match major {
            0..=12 => OfficeVersion::Office2007,
            13 | 14 => OfficeVersion::Office2010,
            15 => OfficeVersion::Office2013,
            _ => OfficeVersion::Microsoft365,
        })
    }

    /// The Microsoft extension namespaces this version knows.
    pub fn namespaces(self) -> impl Iterator<Item = &'static str> {
        NAMESPACE_VERSIONS
            .iter()
            .filter(move |(_, v, _)| *v <= self)
            .map(|(uri, _, _)| *uri)
    }

    /// A consumer configured as this version: ECMA-376 and the extension
    /// namespaces of this version and before, plus the content every version
    /// reads where ECMA-376 allows any markup: XML Schema (Excel's XML
    /// maps) and the DrawingML compatibility namespace (OLE objects of
    /// PowerPoint 2007).
    pub fn config(self) -> Config {
        self.namespaces().fold(
            Config::ecma376()
                .understand("http://www.w3.org/2001/XMLSchema")
                .understand("http://schemas.openxmlformats.org/drawingml/2006/compatibility"),
            Config::understand,
        )
    }
}

/// The Office version that introduced an extension namespace, if known.
pub fn namespace_version(uri: &str) -> Option<OfficeVersion> {
    NAMESPACE_VERSIONS
        .iter()
        .find(|(u, _, _)| *u == uri)
        .map(|(_, v, _)| *v)
}

/// Outcome of [`minimum_version`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VersionReport {
    /// The oldest Office version that reads every part without a mismatch
    /// (newer markup is ignorable or has a fallback for it); `None` when
    /// even Microsoft 365 meets markup it does not know (a pre-release or
    /// third-party namespace that is not ignorable).
    pub minimum: Option<OfficeVersion>,
    /// Why the version before it (or Microsoft 365) does not read it: part
    /// and mismatch; empty for Office 2007.
    pub reasons: Vec<String>,
}

fn mismatches(pkg: &Package, config: &Config) -> Vec<String> {
    let mut out = Vec::new();
    for (name, part) in pkg.parts() {
        let Ok(text) = decode_xml_bytes(part.data()) else {
            continue;
        };
        // Parts in extension namespaces are skipped by older versions (their
        // relationship types are unknown to them), not misread.
        let Ok((ns, _)) = openxml_xml::root_name(&text) else {
            continue;
        };
        if !ns.is_known() || ns.is_extension() || matches!(ns, Ns::CP | Ns::CT | Ns::PR) {
            continue;
        }
        if let Ok(processed) = mce::process_xml(&text, config) {
            for issue in processed.issues.iter().filter(|i| i.kind == IssueKind::Mismatch) {
                out.push(format!("{name}: {}", issue.message));
            }
        }
    }
    out
}

/// The oldest Office version that can read `pkg` (see the module documentation).
pub fn minimum_version(pkg: &Package) -> VersionReport {
    let mut previous: Vec<String> = Vec::new();
    for v in OfficeVersion::ALL {
        let found = mismatches(pkg, &v.config());
        if found.is_empty() {
            return VersionReport {
                minimum: Some(v),
                reasons: previous,
            };
        }
        previous = found;
    }
    VersionReport {
        minimum: None,
        reasons: previous,
    }
}

/// Office version of each Microsoft extension namespace: from the Open
/// XML SDK (`data/namespaces.json`, via `schemas/microsoft/index.json`),
/// or inferred from the namespace (`inferred`) where the SDK has none.
pub(crate) const NAMESPACE_VERSIONS: &[(&str, OfficeVersion, bool)] = &[
    (
        "http://schemas.microsoft.com/ink/2010/main",
        OfficeVersion::Office2010,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2007/8/2/chart",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2008/diagram",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/chartDrawing",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/diagram",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/main",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/picture",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2010/slicer",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2012/chart",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2012/chartStyle",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2012/main",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2012/timeslicer",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2013/main/command",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/chart",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/chart/ac",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/chartex",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2014/main",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2015/06/chart",
        OfficeVersion::Office2016,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2016/11/diagram",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2016/11/main",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2016/12/diagram",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2016/SVG/main",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2016/ink",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2017/03/chart",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2017/decorative",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2017/model3d",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2018/animation",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2018/animation/model3d",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2018/sketchyshapes",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2020/classificationShape",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2021/livefeed",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2021/scriptlink",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/drawing/2022/imageformula",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/excel/2006/main",
        OfficeVersion::Office2007,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/excel/2010/spreadsheetDrawing",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2010/main",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2012/main",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2013/main/command",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2014/inkAction",
        OfficeVersion::Office2016,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2015/09/main",
        OfficeVersion::Office2016,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2015/10/main",
        OfficeVersion::Office2016,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2015/main",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/6/main",
        OfficeVersion::Office2019,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/sectionzoom",
        OfficeVersion::Office2019,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/slidezoom",
        OfficeVersion::Office2019,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2016/summaryzoom",
        OfficeVersion::Office2019,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2017/10/main",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2017/3/main",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2018/4/main",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2018/8/main",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2019/9/main/command",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2020/02/main",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2022/03/main",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2022/06/main/command",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2022/08/main",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/powerpoint/2023/02/main",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2010/11/ac",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2011/1/ac",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2014/11/main",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2014/revision",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2015/02/main",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2015/revision2",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2016/pivotdefaultlayout",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2016/revision10",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2016/revision3",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2016/revision5",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2016/revision6",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2016/revision9",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata2",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2018/08/main",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2018/calcfeatures",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2019/extlinksprops",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2019/namedsheetviews",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2020/pivotNov2020",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2020/richdatawebimage",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2020/richvaluerefresh",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2020/threadedcomments2",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2021/extlinks2021",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2022/pivotRichData",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2022/pivotVersionInfo",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2022/richvaluerel",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2023/externalCodeService",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2023/msForms",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2023/pivot2023Calculation",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2023/python",
        OfficeVersion::Microsoft365,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2023/showDataTypeIcons",
        OfficeVersion::Microsoft365,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2024/pivotAutoRefresh",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2024/workbookCompatibilityVersion",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2025/externalCodeService2",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2025/pivotDataSource",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/spreadsheetml/2026/pivotDataSourceClean",
        OfficeVersion::Microsoft365,
        true,
    ),
    (
        "http://schemas.microsoft.com/office/thememl/2012/main",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordml",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2010/wordprocessingShape",
        OfficeVersion::Office2010,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2012/wordml",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2012/wordprocessingDrawing",
        OfficeVersion::Office2013,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2015/wordml/symex",
        OfficeVersion::Office2016,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2016/wordml/cid",
        OfficeVersion::Office2019,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2018/wordml",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2018/wordml/cex",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2020/oembed",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2020/wordml/sdtdatahash",
        OfficeVersion::Office2021,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2023/wordml/word16du",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2024/wordml/sdtformatlock",
        OfficeVersion::Microsoft365,
        false,
    ),
    (
        "http://schemas.microsoft.com/office/word/2026/wordml/cei",
        OfficeVersion::Microsoft365,
        true,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_versions_map_to_office_versions() {
        assert_eq!(
            OfficeVersion::from_app_version("12.0000"),
            Some(OfficeVersion::Office2007)
        );
        assert_eq!(
            OfficeVersion::from_app_version("14.0300"),
            Some(OfficeVersion::Office2010)
        );
        assert_eq!(
            OfficeVersion::from_app_version("15.0000"),
            Some(OfficeVersion::Office2013)
        );
        assert_eq!(
            OfficeVersion::from_app_version("16.0300"),
            Some(OfficeVersion::Microsoft365)
        );
        assert_eq!(OfficeVersion::from_app_version("x"), None);
    }

    #[test]
    fn the_table_covers_every_extension_namespace_once() {
        let mut seen = std::collections::HashSet::new();
        for (uri, _, _) in NAMESPACE_VERSIONS {
            assert!(seen.insert(*uri), "{uri}");
        }
        for ns in Ns::all().filter(|n| n.is_extension()) {
            assert!(namespace_version(ns.uri()).is_some(), "{}", ns.uri());
        }
        assert_eq!(
            namespace_version("http://schemas.microsoft.com/office/word/2010/wordml"),
            Some(OfficeVersion::Office2010)
        );
        assert_eq!(namespace_version("urn:nope"), None);
        // Each version knows what the versions before it know.
        for w in OfficeVersion::ALL.windows(2) {
            assert!(w[0].namespaces().count() < w[1].namespaces().count());
        }
    }
}
