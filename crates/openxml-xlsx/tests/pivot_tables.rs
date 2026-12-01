//! Pivot tables: reading their definition and editing their cache.

mod common;

use openxml_core::Error;
use openxml_opc::{Package, PartName};
use openxml_testkit::fixture;
use openxml_xlsx::{PivotAxisField, PivotDataField, PivotFunction, PivotSource, Workbook};

fn field(s: &str) -> PivotAxisField {
    PivotAxisField::Field(s.into())
}

#[test]
fn pivot_tables_written_by_excel_are_read() {
    let wb = Workbook::open(fixture("poi/ExcelPivotTableSample.xlsx")).unwrap();
    let pivots = wb.pivot_tables().unwrap();
    assert_eq!(pivots.len(), 2);
    let a = &pivots[0];
    assert_eq!((a.name.as_str(), a.sheet.as_str()), ("PivotTable1", "Tabelle2"));
    assert_eq!(a.part.as_str(), "/xl/pivotTables/pivotTable1.xml");
    assert_eq!(a.cache_part.as_str(), "/xl/pivotCache/pivotCacheDefinition1.xml");
    assert_eq!(a.location.unwrap().to_string(), "A3:D7");
    assert_eq!(
        a.source,
        PivotSource::Range {
            sheet: Some("Tabelle1".into()),
            range: "A1:C4".into()
        }
    );
    assert_eq!(a.fields, ["Field1", "Field2", "Field3"]);
    assert_eq!(a.row_fields, [field("Field1")]);
    assert_eq!(a.column_fields, [field("Field3")]);
    assert!(a.page_fields.is_empty());
    assert_eq!(
        a.data_fields,
        [PivotDataField {
            name: Some("Summe von Field2".into()),
            field: "Field2".into(),
            function: PivotFunction::Sum
        }]
    );
    assert!(!a.refresh_on_load);
    let b = &pivots[1];
    assert_eq!(b.sheet, "Tabelle3");
    assert_eq!(b.source, PivotSource::Named("Tabelle1".into()));
    assert_eq!(b.page_fields, [field("Field3")]);

    // Excel 2007, an external data connection, several data fields.
    let wb = Workbook::open(fixture("sdk/Pivot2.xlsx")).unwrap();
    let pivots = wb.pivot_tables().unwrap();
    assert_eq!(pivots.len(), 3);
    let p = pivots.iter().find(|p| p.name == "PivotTable8").unwrap();
    assert_eq!(p.source, PivotSource::External);
    assert_eq!(p.fields.len(), 19);
    assert_eq!(
        p.row_fields,
        [field("LastName2"), field("LastName"), field("FirstName")]
    );
    assert_eq!(p.column_fields, [field("Country"), PivotAxisField::Values]);
    assert_eq!(p.page_fields, [field("City")]);
    assert_eq!(p.data_fields.len(), 9);
    assert_eq!(p.data_fields[0].function, PivotFunction::Count);
    assert_eq!(p.data_fields[0].field, "HomePhone");
    assert_eq!(p.data_fields[1].function, PivotFunction::Sum);
    // Workbooks without pivot tables.
    assert!(
        Workbook::open(fixture("poi/sample.xlsx"))
            .unwrap()
            .pivot_tables()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn the_source_of_a_pivot_table_can_be_changed() {
    let path = fixture("poi/ExcelPivotTableSample.xlsx");
    let original = Package::open_path(&path).unwrap();
    let mut wb = Workbook::open(&path).unwrap();
    // Same field names in the other block of data.
    wb.set_pivot_source("Tabelle2", "pivottable1", "'Tabelle1'!$E$1:$G$4")
        .unwrap();
    let bytes = wb.to_bytes().unwrap();
    let back = Workbook::from_bytes(&bytes).unwrap();
    let p = &back.pivot_tables().unwrap()[0];
    assert_eq!(
        p.source,
        PivotSource::Range {
            sheet: Some("Tabelle1".into()),
            range: "E1:G4".into()
        }
    );
    assert!(p.refresh_on_load, "Excel rebuilds the cache on open");
    // Only the cache definition changed.
    let pkg = Package::from_bytes(&bytes).unwrap();
    let cache = PartName::new("/xl/pivotCache/pivotCacheDefinition1.xml").unwrap();
    for (name, part) in original.parts() {
        if *name != cache {
            assert_eq!(pkg.part(name).unwrap().data(), part.data(), "{name}");
        }
    }
    common::assert_valid(&pkg);
    // A named source can become a range of the pivot table's own sheet... if
    // the data is there: Tabelle3 has none, so the header row does not match.
    assert!(matches!(
        wb.set_pivot_source("Tabelle3", "PivotTable1", "A1:C4"),
        Err(Error::InvalidArgument(_))
    ));
}

#[test]
fn refresh_on_load_can_be_switched() {
    let mut wb = Workbook::open(fixture("poi/ExcelPivotTableSample.xlsx")).unwrap();
    wb.set_pivot_refresh_on_load("Tabelle3", "PivotTable1", true)
        .unwrap();
    let mut back = common::reopen(&mut wb);
    assert!(back.pivot_tables().unwrap()[1].refresh_on_load);
    assert!(!back.pivot_tables().unwrap()[0].refresh_on_load, "another cache");
    back.set_pivot_refresh_on_load("Tabelle3", "PivotTable1", false)
        .unwrap();
    let again = common::reopen(&mut back);
    assert!(!again.pivot_tables().unwrap()[1].refresh_on_load);
}

#[test]
fn invalid_sources_are_refused_without_changes() {
    let path = fixture("poi/ExcelPivotTableSample.xlsx");
    let mut wb = Workbook::open(&path).unwrap();
    for (source, what) in [
        ("Tabelle1!B1:D4", "other headers"),
        ("Tabelle1!A1:B4", "fewer columns"),
        ("Tabelle1!A1:C1", "no data rows"),
        ("Tabelle1!nonsense", "not a range"),
    ] {
        assert!(
            matches!(
                wb.set_pivot_source("Tabelle2", "PivotTable1", source),
                Err(Error::InvalidArgument(_))
            ),
            "{what}"
        );
    }
    assert!(
        wb.set_pivot_source("Tabelle2", "PivotTable1", "Nowhere!A1:C4")
            .is_err()
    );
    assert!(matches!(
        wb.set_pivot_source("Tabelle2", "PivotTable9", "Tabelle1!A1:C4"),
        Err(Error::NotFound(_))
    ));
    assert!(
        wb.set_pivot_refresh_on_load("Nowhere", "PivotTable1", true)
            .is_err()
    );
    let unchanged = wb.to_bytes().unwrap();
    assert_eq!(
        Workbook::from_bytes(&unchanged).unwrap().pivot_tables().unwrap(),
        Workbook::open(&path).unwrap().pivot_tables().unwrap()
    );
    // Pivot tables on external data have no worksheet source to change.
    let mut wb = Workbook::open(fixture("sdk/Pivot2.xlsx")).unwrap();
    let p = wb.pivot_tables().unwrap()[0].clone();
    assert!(matches!(
        wb.set_pivot_source(&p.sheet, &p.name, "A1:B2"),
        Err(Error::InvalidArgument(_))
    ));
}
