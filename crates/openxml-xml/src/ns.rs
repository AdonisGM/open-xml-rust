//! Registry of the XML namespaces the toolkit understands.
//!
//! Every namespace that appears in the ECMA-376 schemas (plus the handful of
//! infrastructure namespaces used by packages and markup compatibility) gets a
//! compact [`Ns`] identifier. Generated code matches on `(Ns, local_name)`
//! pairs instead of comparing namespace URIs, which keeps parsing fast.
//!
//! Strict-conformance documents (ECMA-376 Part 1 "Strict") use different
//! namespace URIs from Transitional documents. [`Ns::from_uri`] maps both
//! spellings to the same identifier, so a Strict document is read into the
//! same object model and is written back using Transitional URIs.

use std::fmt;

/// Compact identifier of a known XML namespace.
///
/// Two special values exist: [`Ns::NONE`] for names without a namespace and
/// [`Ns::OTHER`] for namespaces that are not part of the registry (their URI
/// is carried separately, e.g. in [`crate::RawName`]).
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Ns(u16);

struct NsInfo {
    ident: &'static str,
    prefix: &'static str,
    uri: &'static str,
    strict_uri: Option<&'static str>,
    default_on_root: bool,
    extension: bool,
}

macro_rules! namespaces {
    ($(
        $(#[$meta:meta])*
        $id:ident = $idx:literal, $prefix:literal, $uri:literal
            $(, strict = $strict:literal)? $(, default_on_root = $dor:literal)?
            $(, extension = $ext:literal)?;
    )*) => {
        impl Ns {
            $( $(#[$meta])* pub const $id: Ns = Ns($idx); )*
        }

        static TABLE: &[NsInfo] = &[
            $( NsInfo {
                ident: stringify!($id),
                prefix: $prefix,
                uri: $uri,
                strict_uri: namespaces!(@opt $($strict)?),
                default_on_root: namespaces!(@bool $($dor)?),
                extension: namespaces!(@bool $($ext)?),
            }, )*
        ];

        #[allow(unreachable_patterns)]
        fn lookup_uri(uri: &str) -> Option<Ns> {
            match uri {
                "" => None,
                $( $uri => Some(Ns::$id), )*
                $( $( $strict => Some(Ns::$id), )? )*
                _ => None,
            }
        }
    };
    (@opt) => { None };
    (@opt $v:literal) => { Some($v) };
    (@bool) => { false };
    (@bool $v:literal) => { $v };
}

namespaces! {
    /// No namespace (unqualified names).
    NONE = 0, "", "";
    /// A namespace that is not part of the registry.
    OTHER = 1, "", "\u{0}other";
    /// The `xml:` namespace (always bound, never declared).
    XML = 2, "xml", "http://www.w3.org/XML/1998/namespace";
    /// The `xmlns` pseudo-namespace used for namespace declarations.
    XMLNS = 3, "xmlns", "http://www.w3.org/2000/xmlns/";

    /// WordprocessingML main (`w:`), ECMA-376 Part 1 §17.
    W = 4, "w", "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
        strict = "http://purl.oclc.org/ooxml/wordprocessingml/main";
    /// SpreadsheetML main (`x:`), ECMA-376 Part 1 §18.
    X = 5, "x", "http://schemas.openxmlformats.org/spreadsheetml/2006/main",
        strict = "http://purl.oclc.org/ooxml/spreadsheetml/main", default_on_root = true;
    /// PresentationML main (`p:`), ECMA-376 Part 1 §19.
    P = 6, "p", "http://schemas.openxmlformats.org/presentationml/2006/main",
        strict = "http://purl.oclc.org/ooxml/presentationml/main";
    /// DrawingML main (`a:`), ECMA-376 Part 1 §20.1 and §21.1.
    A = 7, "a", "http://schemas.openxmlformats.org/drawingml/2006/main",
        strict = "http://purl.oclc.org/ooxml/drawingml/main";
    /// DrawingML picture (`pic:`), §20.2.
    PIC = 8, "pic", "http://schemas.openxmlformats.org/drawingml/2006/picture",
        strict = "http://purl.oclc.org/ooxml/drawingml/picture";
    /// DrawingML chart (`c:`), §21.2.
    C = 9, "c", "http://schemas.openxmlformats.org/drawingml/2006/chart",
        strict = "http://purl.oclc.org/ooxml/drawingml/chart";
    /// DrawingML chart drawing (`cdr:`), §21.3.
    CDR = 10, "cdr", "http://schemas.openxmlformats.org/drawingml/2006/chartDrawing",
        strict = "http://purl.oclc.org/ooxml/drawingml/chartDrawing";
    /// DrawingML diagram (`dgm:`), §21.4.
    DGM = 11, "dgm", "http://schemas.openxmlformats.org/drawingml/2006/diagram",
        strict = "http://purl.oclc.org/ooxml/drawingml/diagram";
    /// DrawingML locked canvas (`lc:`), §20.3.
    LC = 12, "lc", "http://schemas.openxmlformats.org/drawingml/2006/lockedCanvas",
        strict = "http://purl.oclc.org/ooxml/drawingml/lockedCanvas";
    /// DrawingML WordprocessingML drawing (`wp:`), §20.4.
    WP = 13, "wp", "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing",
        strict = "http://purl.oclc.org/ooxml/drawingml/wordprocessingDrawing";
    /// DrawingML SpreadsheetML drawing (`xdr:`), §20.5.
    XDR = 14, "xdr", "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing",
        strict = "http://purl.oclc.org/ooxml/drawingml/spreadsheetDrawing";
    /// Office document relationship references (`r:`), §22.8.
    R = 15, "r", "http://schemas.openxmlformats.org/officeDocument/2006/relationships",
        strict = "http://purl.oclc.org/ooxml/officeDocument/relationships";
    /// Office Math (`m:`), §22.1.
    M = 16, "m", "http://schemas.openxmlformats.org/officeDocument/2006/math",
        strict = "http://purl.oclc.org/ooxml/officeDocument/math";
    /// Shared simple types (`s:`), §22.9.
    S = 17, "s", "http://schemas.openxmlformats.org/officeDocument/2006/sharedTypes",
        strict = "http://purl.oclc.org/ooxml/officeDocument/sharedTypes";
    /// Extended (application) file properties, §22.2.
    EP = 18, "ep", "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties",
        strict = "http://purl.oclc.org/ooxml/officeDocument/extendedProperties", default_on_root = true;
    /// Custom file properties, §22.3.
    OP = 19, "op", "http://schemas.openxmlformats.org/officeDocument/2006/custom-properties",
        strict = "http://purl.oclc.org/ooxml/officeDocument/customProperties", default_on_root = true;
    /// Variant types (`vt:`), §22.4.
    VT = 20, "vt", "http://schemas.openxmlformats.org/officeDocument/2006/docPropsVTypes",
        strict = "http://purl.oclc.org/ooxml/officeDocument/docPropsVTypes";
    /// Custom XML data properties (`ds:`), §22.5.
    DS = 21, "ds", "http://schemas.openxmlformats.org/officeDocument/2006/customXml",
        strict = "http://purl.oclc.org/ooxml/officeDocument/customXml";
    /// Bibliography (`b:`), §22.6.
    B = 22, "b", "http://schemas.openxmlformats.org/officeDocument/2006/bibliography",
        strict = "http://purl.oclc.org/ooxml/officeDocument/bibliography";
    /// Additional characteristics (`ac:`), §22.7.
    AC = 23, "ac", "http://schemas.openxmlformats.org/officeDocument/2006/characteristics",
        strict = "http://purl.oclc.org/ooxml/officeDocument/characteristics";
    /// Custom XML schema references (`sl:`), §23.
    SL = 24, "sl", "http://schemas.openxmlformats.org/schemaLibrary/2006/main",
        strict = "http://purl.oclc.org/ooxml/schemaLibrary/main";

    /// VML main (`v:`), ECMA-376 Part 4 §19.1.
    V = 25, "v", "urn:schemas-microsoft-com:vml";
    /// VML Office drawing (`o:`), Part 4 §19.2.
    O = 26, "o", "urn:schemas-microsoft-com:office:office";
    /// VML WordprocessingML drawing (`w10:`), Part 4 §19.3.
    W10 = 27, "w10", "urn:schemas-microsoft-com:office:word";
    /// VML SpreadsheetML drawing (`x:` in VML parts), Part 4 §19.4.
    XVML = 28, "x", "urn:schemas-microsoft-com:office:excel";
    /// VML PresentationML drawing (`pvml:`), Part 4 §19.5.
    PVML = 29, "pvml", "urn:schemas-microsoft-com:office:powerpoint";

    /// Markup Compatibility and Extensibility (`mc:`), ECMA-376 Part 3.
    MC = 30, "mc", "http://schemas.openxmlformats.org/markup-compatibility/2006";
    /// OPC content types stream, ECMA-376 Part 2.
    CT = 31, "ct", "http://schemas.openxmlformats.org/package/2006/content-types",
        default_on_root = true;
    /// OPC relationships part, ECMA-376 Part 2.
    PR = 32, "pr", "http://schemas.openxmlformats.org/package/2006/relationships",
        default_on_root = true;
    /// OPC core properties (`cp:`), ECMA-376 Part 2.
    CP = 33, "cp", "http://schemas.openxmlformats.org/package/2006/metadata/core-properties";
    /// Dublin Core elements (`dc:`).
    DC = 34, "dc", "http://purl.org/dc/elements/1.1/";
    /// Dublin Core terms (`dcterms:`).
    DCTERMS = 35, "dcterms", "http://purl.org/dc/terms/";
    /// Dublin Core types (`dcmitype:`).
    DCMITYPE = 36, "dcmitype", "http://purl.org/dc/dcmitype/";
    /// XML Schema instance (`xsi:`).
    XSI = 37, "xsi", "http://www.w3.org/2001/XMLSchema-instance";

    // Microsoft Office extensions ([MS-DOCX], [MS-XLSX], [MS-PPTX],
    // [MS-ODRAWXML]); schemas in schemas/microsoft. Prefixes follow
    // schemas/microsoft/index.json.

    /// Word 2010 WordprocessingML extensions (`w14:`), [MS-DOCX] §2.6.
    W14 = 38, "w14", "http://schemas.microsoft.com/office/word/2010/wordml", extension = true;
    /// Office 2010 DrawingML extensions (`a14:`), [MS-ODRAWXML] §2.3.
    A14 = 39, "a14", "http://schemas.microsoft.com/office/drawing/2010/main", extension = true;
    /// `w15:` — `word/2012/wordml`, [MS-DOCX] §5.2 (schema).
    W15 = 40, "w15", "http://schemas.microsoft.com/office/word/2012/wordml", extension = true;
    /// `w16se:` — `word/2015/wordml/symex`, [MS-DOCX] §5.3 (schema).
    W16SE = 41, "w16se", "http://schemas.microsoft.com/office/word/2015/wordml/symex", extension = true;
    /// `w16cid:` — `word/2016/wordml/cid`, [MS-DOCX] §5.4 (schema).
    W16CID = 42, "w16cid", "http://schemas.microsoft.com/office/word/2016/wordml/cid", extension = true;
    /// `w16:` — `word/2018/wordml`, [MS-DOCX] §5.5 (schema).
    W16 = 43, "w16", "http://schemas.microsoft.com/office/word/2018/wordml", extension = true;
    /// `w16cex:` — `word/2018/wordml/cex`, [MS-DOCX] §5.6 (schema).
    W16CEX = 44, "w16cex", "http://schemas.microsoft.com/office/word/2018/wordml/cex", extension = true;
    /// `w16sdtdh:` — `word/2020/wordml/sdtdatahash`, [MS-DOCX] §5.7 (schema).
    W16SDTDH = 45, "w16sdtdh", "http://schemas.microsoft.com/office/word/2020/wordml/sdtdatahash", extension = true;
    /// `w16du:` — `word/2023/wordml/word16du`, [MS-DOCX] §5.8 (schema).
    W16DU = 46, "w16du", "http://schemas.microsoft.com/office/word/2023/wordml/word16du", extension = true;
    /// `w16sdtfl:` — `word/2024/wordml/sdtformatlock`, [MS-DOCX] §5.9 (schema).
    W16SDTFL = 47, "w16sdtfl", "http://schemas.microsoft.com/office/word/2024/wordml/sdtformatlock", extension = true;
    /// `w16cei:` — `word/2026/wordml/cei`, [MS-DOCX] §5.10 (schema).
    W16CEI = 48, "w16cei", "http://schemas.microsoft.com/office/word/2026/wordml/cei", extension = true;
    /// `wps:` — `word/2010/wordprocessingShape`, [MS-ODRAWXML] §5.2 (schema).
    WPS = 49, "wps", "http://schemas.microsoft.com/office/word/2010/wordprocessingShape", extension = true;
    /// `wpg:` — `word/2010/wordprocessingGroup`, [MS-ODRAWXML] §5.4 (schema).
    WPG = 50, "wpg", "http://schemas.microsoft.com/office/word/2010/wordprocessingGroup", extension = true;
    /// `wpc:` — `word/2010/wordprocessingCanvas`, [MS-ODRAWXML] §5.5 (schema).
    WPC = 51, "wpc", "http://schemas.microsoft.com/office/word/2010/wordprocessingCanvas", extension = true;
    /// `dsp:` — `drawing/2008/diagram`, [MS-ODRAWXML] §5.6 (schema).
    DSP = 52, "dsp", "http://schemas.microsoft.com/office/drawing/2008/diagram", extension = true;
    /// `msink:` — `http://schemas.microsoft.com/ink/2010/main`, [MS-ODRAWXML] §5.7 (schema).
    MSINK = 53, "msink", "http://schemas.microsoft.com/ink/2010/main", extension = true;
    /// `cdr14:` — `drawing/2010/chartDrawing`, [MS-ODRAWXML] §5.8 (schema).
    CDR14 = 54, "cdr14", "http://schemas.microsoft.com/office/drawing/2010/chartDrawing", extension = true;
    /// `c14:` — `drawing/2007/8/2/chart`, [MS-ODRAWXML] §5.10 (schema).
    C14 = 55, "c14", "http://schemas.microsoft.com/office/drawing/2007/8/2/chart", extension = true;
    /// `wp14:` — `word/2010/wordprocessingDrawing`, [MS-ODRAWXML] §5.11 (schema).
    WP14 = 56, "wp14", "http://schemas.microsoft.com/office/word/2010/wordprocessingDrawing", extension = true;
    /// `pic14:` — `drawing/2010/picture`, [MS-ODRAWXML] §5.12 (schema).
    PIC14 = 57, "pic14", "http://schemas.microsoft.com/office/drawing/2010/picture", extension = true;
    /// `c15:` — `drawing/2012/chart`, [MS-ODRAWXML] §5.13 (schema).
    C15 = 58, "c15", "http://schemas.microsoft.com/office/drawing/2012/chart", extension = true;
    /// `a15:` — `drawing/2012/main`, [MS-ODRAWXML] §5.14 (schema).
    A15 = 59, "a15", "http://schemas.microsoft.com/office/drawing/2012/main", extension = true;
    /// `cs:` — `drawing/2012/chartStyle`, [MS-ODRAWXML] §5.15 (schema).
    CS = 60, "cs", "http://schemas.microsoft.com/office/drawing/2012/chartStyle", extension = true;
    /// `dgm14:` — `drawing/2010/diagram`, [MS-ODRAWXML] §5.16 (schema).
    DGM14 = 61, "dgm14", "http://schemas.microsoft.com/office/drawing/2010/diagram", extension = true;
    /// `thm15:` — `thememl/2012/main`, [MS-ODRAWXML] §5.17 (schema).
    THM15 = 62, "thm15", "http://schemas.microsoft.com/office/thememl/2012/main", extension = true;
    /// `wp15:` — `word/2012/wordprocessingDrawing`, [MS-ODRAWXML] §5.18 (schema).
    WP15 = 63, "wp15", "http://schemas.microsoft.com/office/word/2012/wordprocessingDrawing", extension = true;
    /// `c16:` — `drawing/2014/chart`, [MS-ODRAWXML] §5.20 (schema).
    C16 = 64, "c16", "http://schemas.microsoft.com/office/drawing/2014/chart", extension = true;
    /// `c16ac:` — `drawing/2014/chart/ac`, [MS-ODRAWXML] §5.21 (schema).
    C16AC = 65, "c16ac", "http://schemas.microsoft.com/office/drawing/2014/chart/ac", extension = true;
    /// `cx:` — `drawing/2014/chartex`, [MS-ODRAWXML] §5.22 (schema).
    CX = 66, "cx", "http://schemas.microsoft.com/office/drawing/2014/chartex", extension = true;
    /// `a16:` — `drawing/2014/main`, [MS-ODRAWXML] §5.23 (schema).
    A16 = 67, "a16", "http://schemas.microsoft.com/office/drawing/2014/main", extension = true;
    /// `asvg:` — `drawing/2016/SVG/main`, [MS-ODRAWXML] §5.24 (schema).
    ASVG = 68, "asvg", "http://schemas.microsoft.com/office/drawing/2016/SVG/main", extension = true;
    /// `a1611:` — `drawing/2016/11/main`, [MS-ODRAWXML] §5.25 (schema).
    A1611 = 69, "a1611", "http://schemas.microsoft.com/office/drawing/2016/11/main", extension = true;
    /// `dgm1611:` — `drawing/2016/11/diagram`, [MS-ODRAWXML] §5.26 (schema).
    DGM1611 = 70, "dgm1611", "http://schemas.microsoft.com/office/drawing/2016/11/diagram", extension = true;
    /// `oac:` — `drawing/2013/main/command`, [MS-ODRAWXML] §5.27 (schema).
    OAC = 71, "oac", "http://schemas.microsoft.com/office/drawing/2013/main/command", extension = true;
    /// `aink:` — `drawing/2016/ink`, [MS-ODRAWXML] §5.28 (schema).
    AINK = 72, "aink", "http://schemas.microsoft.com/office/drawing/2016/ink", extension = true;
    /// `am3d:` — `drawing/2017/model3d`, [MS-ODRAWXML] §5.29 (schema).
    AM3D = 73, "am3d", "http://schemas.microsoft.com/office/drawing/2017/model3d", extension = true;
    /// `dgm1612:` — `drawing/2016/12/diagram`, [MS-ODRAWXML] §5.30 (schema).
    DGM1612 = 74, "dgm1612", "http://schemas.microsoft.com/office/drawing/2016/12/diagram", extension = true;
    /// `c16r3:` — `drawing/2017/03/chart`, [MS-ODRAWXML] §5.31 (schema).
    C16R3 = 75, "c16r3", "http://schemas.microsoft.com/office/drawing/2017/03/chart", extension = true;
    /// `adec:` — `drawing/2017/decorative`, [MS-ODRAWXML] §5.32 (schema).
    ADEC = 76, "adec", "http://schemas.microsoft.com/office/drawing/2017/decorative", extension = true;
    /// `ahyp:` — `drawing/2018/hyperlinkcolor`, [MS-ODRAWXML] §5.33 (schema).
    AHYP = 77, "ahyp", "http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor", extension = true;
    /// `a3danim:` — `drawing/2018/animation/model3d`, [MS-ODRAWXML] §5.34 (schema).
    A3DANIM = 78, "a3danim", "http://schemas.microsoft.com/office/drawing/2018/animation/model3d", extension = true;
    /// `aanim:` — `drawing/2018/animation`, [MS-ODRAWXML] §5.35 (schema).
    AANIM = 79, "aanim", "http://schemas.microsoft.com/office/drawing/2018/animation", extension = true;
    /// `ask:` — `drawing/2018/sketchyshapes`, [MS-ODRAWXML] §5.36 (schema).
    ASK = 80, "ask", "http://schemas.microsoft.com/office/drawing/2018/sketchyshapes", extension = true;
    /// `aclsh:` — `drawing/2020/classificationShape`, [MS-ODRAWXML] §5.37 (schema).
    ACLSH = 81, "aclsh", "http://schemas.microsoft.com/office/drawing/2020/classificationShape", extension = true;
    /// `woe:` — `word/2020/oembed`, [MS-ODRAWXML] §5.38 (schema).
    WOE = 82, "woe", "http://schemas.microsoft.com/office/word/2020/oembed", extension = true;
    /// `asl:` — `drawing/2021/scriptlink`, [MS-ODRAWXML] §5.39 (schema).
    ASL = 83, "asl", "http://schemas.microsoft.com/office/drawing/2021/scriptlink", extension = true;
    /// `alf:` — `drawing/2021/livefeed`, [MS-ODRAWXML] §5.40 (schema).
    ALF = 84, "alf", "http://schemas.microsoft.com/office/drawing/2021/livefeed", extension = true;
    /// `aif:` — `drawing/2022/imageformula`, [MS-ODRAWXML] §5.41 (schema).
    AIF = 85, "aif", "http://schemas.microsoft.com/office/drawing/2022/imageformula", extension = true;
    /// `c1506:` — `drawing/2015/06/chart`, [MS-ODRAWXML] §5.42 (schema).
    C1506 = 86, "c1506", "http://schemas.microsoft.com/office/drawing/2015/06/chart", extension = true;
    /// `p14:` — `powerpoint/2010/main`, [MS-PPTX] §5.1 (schema).
    P14 = 87, "p14", "http://schemas.microsoft.com/office/powerpoint/2010/main", extension = true;
    /// `p15:` — `powerpoint/2012/main`, [MS-PPTX] §5.2 (schema).
    P15 = 88, "p15", "http://schemas.microsoft.com/office/powerpoint/2012/main", extension = true;
    /// `pc:` — `powerpoint/2013/main/command`, [MS-PPTX] §5.3 (schema).
    PC = 89, "pc", "http://schemas.microsoft.com/office/powerpoint/2013/main/command", extension = true;
    /// `p159:` — `powerpoint/2015/09/main`, [MS-PPTX] §5.4 (schema).
    P159 = 90, "p159", "http://schemas.microsoft.com/office/powerpoint/2015/09/main", extension = true;
    /// `p1510:` — `powerpoint/2015/10/main`, [MS-PPTX] §5.5 (schema).
    P1510 = 91, "p1510", "http://schemas.microsoft.com/office/powerpoint/2015/10/main", extension = true;
    /// `p16:` — `powerpoint/2015/main`, [MS-PPTX] §5.6 (schema).
    P16 = 92, "p16", "http://schemas.microsoft.com/office/powerpoint/2015/main", extension = true;
    /// `p166:` — `powerpoint/2016/6/main`, [MS-PPTX] §5.7 (schema).
    P166 = 93, "p166", "http://schemas.microsoft.com/office/powerpoint/2016/6/main", extension = true;
    /// `psez:` — `powerpoint/2016/sectionzoom`, [MS-PPTX] §5.8 (schema).
    PSEZ = 94, "psez", "http://schemas.microsoft.com/office/powerpoint/2016/sectionzoom", extension = true;
    /// `pslz:` — `powerpoint/2016/slidezoom`, [MS-PPTX] §5.9 (schema).
    PSLZ = 95, "pslz", "http://schemas.microsoft.com/office/powerpoint/2016/slidezoom", extension = true;
    /// `psuz:` — `powerpoint/2016/summaryzoom`, [MS-PPTX] §5.10 (schema).
    PSUZ = 96, "psuz", "http://schemas.microsoft.com/office/powerpoint/2016/summaryzoom", extension = true;
    /// `p1710:` — `powerpoint/2017/10/main`, [MS-PPTX] §5.11 (schema).
    P1710 = 97, "p1710", "http://schemas.microsoft.com/office/powerpoint/2017/10/main", extension = true;
    /// `p173:` — `powerpoint/2017/3/main`, [MS-PPTX] §5.12 (schema).
    P173 = 98, "p173", "http://schemas.microsoft.com/office/powerpoint/2017/3/main", extension = true;
    /// `p184:` — `powerpoint/2018/4/main`, [MS-PPTX] §5.13 (schema).
    P184 = 99, "p184", "http://schemas.microsoft.com/office/powerpoint/2018/4/main", extension = true;
    /// `p188:` — `powerpoint/2018/8/main`, [MS-PPTX] §5.14 (schema).
    P188 = 100, "p188", "http://schemas.microsoft.com/office/powerpoint/2018/8/main", extension = true;
    /// `pc2:` — `powerpoint/2019/9/main/command`, [MS-PPTX] §5.15 (schema).
    PC2 = 101, "pc2", "http://schemas.microsoft.com/office/powerpoint/2019/9/main/command", extension = true;
    /// `p202:` — `powerpoint/2020/02/main`, [MS-PPTX] §5.16 (schema).
    P202 = 102, "p202", "http://schemas.microsoft.com/office/powerpoint/2020/02/main", extension = true;
    /// `p223:` — `powerpoint/2022/03/main`, [MS-PPTX] §5.17 (schema).
    P223 = 103, "p223", "http://schemas.microsoft.com/office/powerpoint/2022/03/main", extension = true;
    /// `pc226:` — `powerpoint/2022/06/main/command`, [MS-PPTX] §5.18 (schema).
    PC226 = 104, "pc226", "http://schemas.microsoft.com/office/powerpoint/2022/06/main/command", extension = true;
    /// `p228:` — `powerpoint/2022/08/main`, [MS-PPTX] §5.19 (schema).
    P228 = 105, "p228", "http://schemas.microsoft.com/office/powerpoint/2022/08/main", extension = true;
    /// `p232:` — `powerpoint/2023/02/main`, [MS-PPTX] §5.20 (schema).
    P232 = 106, "p232", "http://schemas.microsoft.com/office/powerpoint/2023/02/main", extension = true;
    /// `xne:` — `excel/2006/main`, [MS-XLSX] §5.1 (schema).
    XNE = 107, "xne", "http://schemas.microsoft.com/office/excel/2006/main", extension = true;
    /// `sle:` — `drawing/2010/slicer`, [MS-XLSX] §5.2 (schema).
    SLE = 108, "sle", "http://schemas.microsoft.com/office/drawing/2010/slicer", extension = true;
    /// `x15:` — `spreadsheetml/2010/11/main`, [MS-XLSX] §5.3 (schema).
    X15 = 109, "x15", "http://schemas.microsoft.com/office/spreadsheetml/2010/11/main", extension = true;
    /// `x14:` — `spreadsheetml/2009/9/main`, [MS-XLSX] §5.4 (schema).
    X14 = 110, "x14", "http://schemas.microsoft.com/office/spreadsheetml/2009/9/main", extension = true;
    /// `x14ac:` — `spreadsheetml/2009/9/ac`, [MS-XLSX] §5.5 (schema).
    X14AC = 111, "x14ac", "http://schemas.microsoft.com/office/spreadsheetml/2009/9/ac", extension = true;
    /// `x12ac:` — `spreadsheetml/2011/1/ac`, [MS-XLSX] §5.6 (schema).
    X12AC = 112, "x12ac", "http://schemas.microsoft.com/office/spreadsheetml/2011/1/ac", extension = true;
    /// `tsle:` — `drawing/2012/timeslicer`, [MS-XLSX] §5.7 (schema).
    TSLE = 113, "tsle", "http://schemas.microsoft.com/office/drawing/2012/timeslicer", extension = true;
    /// `xdr14:` — `excel/2010/spreadsheetDrawing`, [MS-XLSX] §5.8 (schema).
    XDR14 = 114, "xdr14", "http://schemas.microsoft.com/office/excel/2010/spreadsheetDrawing", extension = true;
    /// `x15ac:` — `spreadsheetml/2010/11/ac`, [MS-XLSX] §5.9 (schema).
    X15AC = 115, "x15ac", "http://schemas.microsoft.com/office/spreadsheetml/2010/11/ac", extension = true;
    /// `x16:` — `spreadsheetml/2014/11/main`, [MS-XLSX] §5.10 (schema).
    X16 = 116, "x16", "http://schemas.microsoft.com/office/spreadsheetml/2014/11/main", extension = true;
    /// `x16r2:` — `spreadsheetml/2015/02/main`, [MS-XLSX] §5.11 (schema).
    X16R2 = 117, "x16r2", "http://schemas.microsoft.com/office/spreadsheetml/2015/02/main", extension = true;
    /// `xr10:` — `spreadsheetml/2016/revision10`, [MS-XLSX] §5.12 (schema).
    XR10 = 118, "xr10", "http://schemas.microsoft.com/office/spreadsheetml/2016/revision10", extension = true;
    /// `xr9:` — `spreadsheetml/2016/revision9`, [MS-XLSX] §5.13 (schema).
    XR9 = 119, "xr9", "http://schemas.microsoft.com/office/spreadsheetml/2016/revision9", extension = true;
    /// `xr6:` — `spreadsheetml/2016/revision6`, [MS-XLSX] §5.14 (schema).
    XR6 = 120, "xr6", "http://schemas.microsoft.com/office/spreadsheetml/2016/revision6", extension = true;
    /// `xr:` — `spreadsheetml/2014/revision`, [MS-XLSX] §5.15 (schema).
    XR = 121, "xr", "http://schemas.microsoft.com/office/spreadsheetml/2014/revision", extension = true;
    /// `xr2:` — `spreadsheetml/2015/revision2`, [MS-XLSX] §5.16 (schema).
    XR2 = 122, "xr2", "http://schemas.microsoft.com/office/spreadsheetml/2015/revision2", extension = true;
    /// `xr3:` — `spreadsheetml/2016/revision3`, [MS-XLSX] §5.17 (schema).
    XR3 = 123, "xr3", "http://schemas.microsoft.com/office/spreadsheetml/2016/revision3", extension = true;
    /// `xr5:` — `spreadsheetml/2016/revision5`, [MS-XLSX] §5.18 (schema).
    XR5 = 124, "xr5", "http://schemas.microsoft.com/office/spreadsheetml/2016/revision5", extension = true;
    /// `xpdl:` — `spreadsheetml/2016/pivotdefaultlayout`, [MS-XLSX] §5.19 (schema).
    XPDL = 125, "xpdl", "http://schemas.microsoft.com/office/spreadsheetml/2016/pivotdefaultlayout", extension = true;
    /// `xlrd2:` — `spreadsheetml/2017/richdata2`, [MS-XLSX] §5.20 (schema).
    XLRD2 = 126, "xlrd2", "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata2", extension = true;
    /// `xlrd:` — `spreadsheetml/2017/richdata`, [MS-XLSX] §5.21 (schema).
    XLRD = 127, "xlrd", "http://schemas.microsoft.com/office/spreadsheetml/2017/richdata", extension = true;
    /// `xcalcf:` — `spreadsheetml/2018/calcfeatures`, [MS-XLSX] §5.22 (schema).
    XCALCF = 128, "xcalcf", "http://schemas.microsoft.com/office/spreadsheetml/2018/calcfeatures", extension = true;
    /// `xltc:` — `spreadsheetml/2018/threadedcomments`, [MS-XLSX] §5.23 (schema).
    XLTC = 129, "xltc", "http://schemas.microsoft.com/office/spreadsheetml/2018/threadedcomments", extension = true;
    /// `x16r3:` — `spreadsheetml/2018/08/main`, [MS-XLSX] §5.24 (schema).
    X16R3 = 130, "x16r3", "http://schemas.microsoft.com/office/spreadsheetml/2018/08/main", extension = true;
    /// `xda:` — `spreadsheetml/2017/dynamicarray`, [MS-XLSX] §5.25 (schema).
    XDA = 131, "xda", "http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray", extension = true;
    /// `xnsv:` — `spreadsheetml/2019/namedsheetviews`, [MS-XLSX] §5.26 (schema).
    XNSV = 132, "xnsv", "http://schemas.microsoft.com/office/spreadsheetml/2019/namedsheetviews", extension = true;
    /// `xxlnp:` — `spreadsheetml/2019/extlinksprops`, [MS-XLSX] §5.27 (schema).
    XXLNP = 133, "xxlnp", "http://schemas.microsoft.com/office/spreadsheetml/2019/extlinksprops", extension = true;
    /// `xlrdwi:` — `spreadsheetml/2020/richdatawebimage`, [MS-XLSX] §5.28 (schema).
    XLRDWI = 134, "xlrdwi", "http://schemas.microsoft.com/office/spreadsheetml/2020/richdatawebimage", extension = true;
    /// `xxpim:` — `spreadsheetml/2020/pivotNov2020`, [MS-XLSX] §5.29 (schema).
    XXPIM = 135, "xxpim", "http://schemas.microsoft.com/office/spreadsheetml/2020/pivotNov2020", extension = true;
    /// `xltc2:` — `spreadsheetml/2020/threadedcomments2`, [MS-XLSX] §5.30 (schema).
    XLTC2 = 136, "xltc2", "http://schemas.microsoft.com/office/spreadsheetml/2020/threadedcomments2", extension = true;
    /// `xlrvr:` — `spreadsheetml/2020/richvaluerefresh`, [MS-XLSX] §5.31 (schema).
    XLRVR = 137, "xlrvr", "http://schemas.microsoft.com/office/spreadsheetml/2020/richvaluerefresh", extension = true;
    /// `xxpvi:` — `spreadsheetml/2022/pivotVersionInfo`, [MS-XLSX] §5.32 (schema).
    XXPVI = 138, "xxpvi", "http://schemas.microsoft.com/office/spreadsheetml/2022/pivotVersionInfo", extension = true;
    /// `xprd:` — `spreadsheetml/2022/pivotRichData`, [MS-XLSX] §5.33 (schema).
    XPRD = 139, "xprd", "http://schemas.microsoft.com/office/spreadsheetml/2022/pivotRichData", extension = true;
    /// `xxl21:` — `spreadsheetml/2021/extlinks2021`, [MS-XLSX] §5.34 (schema).
    XXL21 = 140, "xxl21", "http://schemas.microsoft.com/office/spreadsheetml/2021/extlinks2021", extension = true;
    /// `xlrvrel:` — `spreadsheetml/2022/richvaluerel`, [MS-XLSX] §5.35 (schema).
    XLRVREL = 141, "xlrvrel", "http://schemas.microsoft.com/office/spreadsheetml/2022/richvaluerel", extension = true;
    /// `xfpb:` — `spreadsheetml/2022/featurepropertybag`, [MS-XLSX] §5.36 (schema).
    XFPB = 142, "xfpb", "http://schemas.microsoft.com/office/spreadsheetml/2022/featurepropertybag", extension = true;
    /// `xlmsforms:` — `spreadsheetml/2023/msForms`, [MS-XLSX] §5.37 (schema).
    XLMSFORMS = 143, "xlmsforms", "http://schemas.microsoft.com/office/spreadsheetml/2023/msForms", extension = true;
    /// `xlecs:` — `spreadsheetml/2023/externalCodeService`, [MS-XLSX] §5.38 (schema).
    XLECS = 144, "xlecs", "http://schemas.microsoft.com/office/spreadsheetml/2023/externalCodeService", extension = true;
    /// `xpy:` — `spreadsheetml/2023/python`, [MS-XLSX] §5.39 (schema).
    XPY = 145, "xpy", "http://schemas.microsoft.com/office/spreadsheetml/2023/python", extension = true;
    /// `xlpcalc:` — `spreadsheetml/2023/pivot2023Calculation`, [MS-XLSX] §5.40 (schema).
    XLPCALC = 146, "xlpcalc", "http://schemas.microsoft.com/office/spreadsheetml/2023/pivot2023Calculation", extension = true;
    /// `xlpar:` — `spreadsheetml/2024/pivotAutoRefresh`, [MS-XLSX] §5.41 (schema).
    XLPAR = 147, "xlpar", "http://schemas.microsoft.com/office/spreadsheetml/2024/pivotAutoRefresh", extension = true;
    /// `xlwcv:` — `spreadsheetml/2024/workbookCompatibilityVersion`, [MS-XLSX] §5.42 (schema).
    XLWCV = 148, "xlwcv", "http://schemas.microsoft.com/office/spreadsheetml/2024/workbookCompatibilityVersion", extension = true;
    /// `xdti:` — `spreadsheetml/2023/showDataTypeIcons`, [MS-XLSX] §5.43 (schema).
    XDTI = 149, "xdti", "http://schemas.microsoft.com/office/spreadsheetml/2023/showDataTypeIcons", extension = true;
    /// `xlecs2:` — `spreadsheetml/2025/externalCodeService2`, [MS-XLSX] §5.44 (schema).
    XLECS2 = 150, "xlecs2", "http://schemas.microsoft.com/office/spreadsheetml/2025/externalCodeService2", extension = true;
    /// `xlpds:` — `spreadsheetml/2025/pivotDataSource`, [MS-XLSX] §5.45 (schema).
    XLPDS = 151, "xlpds", "http://schemas.microsoft.com/office/spreadsheetml/2025/pivotDataSource", extension = true;
    /// `xpdsc:` — `spreadsheetml/2026/pivotDataSourceClean`, [MS-XLSX] §5.46 (schema).
    XPDSC = 152, "xpdsc", "http://schemas.microsoft.com/office/spreadsheetml/2026/pivotDataSourceClean", extension = true;
}

impl Ns {
    /// Looks up a namespace by URI. Both Transitional and Strict URIs are accepted.
    ///
    /// Returns `None` for the empty URI and for namespaces outside the registry.
    pub fn from_uri(uri: &str) -> Option<Ns> {
        lookup_uri(uri)
    }

    /// Resolves a URI to an identifier, mapping unknown URIs to [`Ns::OTHER`]
    /// and the empty URI to [`Ns::NONE`].
    pub fn classify(uri: &str) -> Ns {
        if uri.is_empty() {
            Ns::NONE
        } else {
            lookup_uri(uri).unwrap_or(Ns::OTHER)
        }
    }

    fn info(self) -> &'static NsInfo {
        &TABLE[self.0 as usize]
    }

    /// The canonical (Transitional) namespace URI. Empty for [`Ns::NONE`] and [`Ns::OTHER`].
    pub fn uri(self) -> &'static str {
        match self {
            Ns::OTHER => "",
            _ => self.info().uri,
        }
    }

    /// The Strict-conformance URI, if this namespace has one.
    pub fn strict_uri(self) -> Option<&'static str> {
        self.info().strict_uri
    }

    /// The conventional prefix used when a declaration has to be generated.
    pub fn prefix(self) -> &'static str {
        self.info().prefix
    }

    /// Whether new documents conventionally bind this namespace as the default
    /// namespace on the root element (e.g. SpreadsheetML and OPC parts).
    pub fn default_on_root(self) -> bool {
        self.info().default_on_root
    }

    /// Whether this is a real namespace from the registry.
    pub fn is_known(self) -> bool {
        self != Ns::NONE && self != Ns::OTHER
    }

    /// Whether this is a Microsoft Office extension namespace (not part of
    /// ECMA-376).
    pub fn is_extension(self) -> bool {
        self.is_known() && self.info().extension
    }

    /// The numeric index of this identifier (stable within a build).
    pub fn index(self) -> u16 {
        self.0
    }

    /// Iterates over every registered namespace (excluding `NONE` and `OTHER`).
    pub fn all() -> impl Iterator<Item = Ns> {
        (2..TABLE.len() as u16).map(Ns)
    }

    /// The constant name of this namespace, e.g. `"W"`.
    pub fn ident(self) -> &'static str {
        self.info().ident
    }
}

impl fmt::Debug for Ns {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Ns::{}", self.ident())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_indices_match_constants() {
        for (i, info) in TABLE.iter().enumerate() {
            let ns = Ns(i as u16);
            assert_eq!(ns.ident(), info.ident, "index {i} is out of order");
        }
    }

    #[test]
    fn uris_round_trip_through_lookup() {
        for ns in Ns::all() {
            assert_eq!(Ns::from_uri(ns.uri()), Some(ns), "{ns:?}");
            if let Some(strict) = ns.strict_uri() {
                assert_eq!(Ns::from_uri(strict), Some(ns), "strict {ns:?}");
            }
        }
    }

    #[test]
    fn uris_and_prefixes_are_unique() {
        let mut uris = std::collections::HashSet::new();
        for ns in Ns::all() {
            assert!(uris.insert(ns.uri()), "duplicate uri {}", ns.uri());
            if let Some(s) = ns.strict_uri() {
                assert!(uris.insert(s), "duplicate strict uri {s}");
            }
        }
        // Prefixes may legitimately collide only for XVML ("x" in VML parts) and X.
        let mut prefixes = std::collections::HashMap::new();
        for ns in Ns::all() {
            if let Some(prev) = prefixes.insert(ns.prefix(), ns) {
                assert!(
                    matches!((prev, ns), (Ns::X, Ns::XVML)),
                    "unexpected prefix clash {prev:?} / {ns:?}"
                );
            }
        }
    }

    #[test]
    fn strict_maps_to_transitional() {
        let ns = Ns::from_uri("http://purl.oclc.org/ooxml/wordprocessingml/main").unwrap();
        assert_eq!(ns, Ns::W);
        assert_eq!(
            ns.uri(),
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main"
        );
    }

    #[test]
    fn classify_handles_special_cases() {
        assert_eq!(Ns::classify(""), Ns::NONE);
        assert_eq!(Ns::classify("urn:example"), Ns::OTHER);
        assert_eq!(Ns::classify(Ns::A.uri()), Ns::A);
        assert!(!Ns::NONE.is_known());
        assert!(!Ns::OTHER.is_known());
        assert!(Ns::MC.is_known());
        assert_eq!(Ns::OTHER.uri(), "");
    }

    #[test]
    fn extension_namespaces_match_the_vendored_schemas() {
        // Every extension namespace of the registry is one of the vendored
        // Microsoft schemas, with the same prefix.
        let index = concat!(env!("CARGO_MANIFEST_DIR"), "/../../schemas/microsoft/index.json");
        let text = std::fs::read_to_string(index).expect("schemas/microsoft/index.json");
        let mut extensions = 0;
        for ns in Ns::all().filter(|n| n.is_extension()) {
            extensions += 1;
            let needle = format!("\"namespace\": \"{}\"", ns.uri());
            let at = text
                .find(&needle)
                .unwrap_or_else(|| panic!("{ns:?} not in the index"));
            let entry = &text[text[..at].rfind('{').unwrap()..at + text[at..].find('}').unwrap()];
            assert!(
                entry.contains(&format!("\"prefix\": \"{}\"", ns.prefix())),
                "{ns:?}: {entry}"
            );
            assert!(ns.strict_uri().is_none());
        }
        assert!(extensions >= 2);
        assert!(Ns::W14.is_extension() && Ns::A14.is_extension());
        for ns in [Ns::W, Ns::A, Ns::MC, Ns::XML, Ns::NONE, Ns::OTHER] {
            assert!(!ns.is_extension(), "{ns:?}");
        }
    }

    #[test]
    fn default_on_root_flags() {
        assert!(Ns::X.default_on_root());
        assert!(Ns::CT.default_on_root());
        assert!(!Ns::W.default_on_root());
        assert!(!Ns::P.default_on_root());
    }
}
