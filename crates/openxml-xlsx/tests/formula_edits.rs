//! Replacing formulas keeps a workbook Excel opens without repairs: the
//! calculation chain and shared formulas stay consistent.

mod common;

use openxml_opc::known::rel_types;
use openxml_opc::{Package, PartName};
use openxml_testkit::fixture;
use openxml_xlsx::{CellValue, RichText, Workbook};

fn calc_chain(bytes: &[u8]) -> Option<PartName> {
    let pkg = Package::from_bytes(bytes).unwrap();
    let main = pkg.main_part().unwrap();
    pkg.related_part(Some(&main), rel_types::CALC_CHAIN)
}

#[test]
fn removing_a_formula_drops_the_calculation_chain() {
    // An Excel workbook with a calculation chain.
    let original = std::fs::read(fixture("poi/56688_1.xlsx")).unwrap();
    assert!(calc_chain(&original).is_some());
    for edit in 0..4 {
        let mut wb = Workbook::from_bytes(&original).unwrap();
        {
            let mut s = wb.worksheet_mut("Sheet1").unwrap();
            match edit {
                0 => s.clear("B2").unwrap(),
                1 => s.set_value("B2", 5.0).unwrap(),
                2 => s.set_rich_text("B2", &RichText::new().push("x")).unwrap(),
                _ => s.set_formula("B2", "1+1").unwrap(),
            }
        }
        let bytes = wb.to_bytes().unwrap();
        // Excel rebuilds the chain; a stale one would list a cell without a formula.
        assert!(calc_chain(&bytes).is_none(), "edit {edit}");
        let pkg = Package::from_bytes(&bytes).unwrap();
        assert!(
            !pkg.parts().any(|(n, _)| n.as_str().contains("calcChain")),
            "edit {edit}"
        );
        common::assert_valid(&pkg);
    }
    // Editing other cells keeps it (and the part stays byte-identical).
    let mut wb = Workbook::from_bytes(&original).unwrap();
    wb.worksheet_mut("Sheet1").unwrap().set_value("D9", 1.0).unwrap();
    let bytes = wb.to_bytes().unwrap();
    let before = Package::from_bytes(&original).unwrap();
    let after = Package::from_bytes(&bytes).unwrap();
    let chain = calc_chain(&original).unwrap();
    assert_eq!(
        after.part(&chain).unwrap().data(),
        before.part(&chain).unwrap().data()
    );
}

#[test]
fn clearing_a_shared_formula_master_keeps_the_group_working() {
    let mut wb = Workbook::open(fixture("poi/shared_formulas.xlsx")).unwrap();
    let sheet = wb.worksheet_names()[0].clone();
    // The master of a shared formula and the cells that use it.
    let (master, members) = {
        let s = wb.worksheet(&sheet).unwrap();
        let raw = s.raw();
        let cells: Vec<_> = raw
            .sheet_data
            .iter()
            .flat_map(|d| d.row.iter())
            .flat_map(|r| r.c.iter())
            .collect();
        let master = cells
            .iter()
            .find(|c| c.f.as_ref().is_some_and(|f| f.ref_.is_some() && f.si.is_some()))
            .unwrap();
        let si = master.f.as_ref().unwrap().si;
        let members: Vec<(String, String)> = cells
            .iter()
            .filter(|c| c.f.as_ref().is_some_and(|f| f.si == si && f.ref_.is_none()))
            .map(|c| {
                let at = c.r.clone().unwrap();
                let formula = s.cell(at.as_str()).unwrap().as_formula().unwrap().to_owned();
                (at, formula)
            })
            .collect();
        (master.r.clone().unwrap(), members)
    };
    assert!(!members.is_empty());
    wb.worksheet_mut(&sheet).unwrap().clear(master.as_str()).unwrap();
    let back = common::reopen(&mut wb);
    let s = back.worksheet(&sheet).unwrap();
    assert_eq!(s.cell(master.as_str()).unwrap(), CellValue::Empty);
    for (at, formula) in &members {
        assert_eq!(
            s.cell(at.as_str()).unwrap().as_formula(),
            Some(formula.as_str()),
            "{at}"
        );
    }
    // No cell refers to a shared group without a master any more.
    let formulas: Vec<_> = s
        .raw()
        .sheet_data
        .iter()
        .flat_map(|d| d.row.iter())
        .flat_map(|r| r.c.iter())
        .filter_map(|c| c.f.as_deref())
        .collect();
    let masters: Vec<u32> = formulas
        .iter()
        .filter(|f| f.ref_.is_some())
        .filter_map(|f| f.si)
        .collect();
    for f in &formulas {
        if let Some(si) = f.si {
            assert!(masters.contains(&si), "shared group {si} has no master");
        }
    }
    common::assert_valid(back.package());
}
