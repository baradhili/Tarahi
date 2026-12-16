//! #32 W2.2 acceptance gate: the corpus recordset — the one the W0
//! note witnessed in the Visio-authored drawing — authors into the
//! two data parts field-for-field per the pinned schema
//! (`Analysis/data-linking-parts.md`, outer repo). The expected
//! payloads below are the witnessed element/attribute inventory
//! with the documented W2.2 decisions where the witness could not
//! discriminate: no `Checksum` (algorithm unknown), no
//! `ConnectionID` (connections.xml is W3.3), `LangID` `en-US`,
//! `Currency` `13`, `DisplayWidth` `75`, `SortColumn` riding the
//! key, and a `PrimaryKey` with no `RowKeyValue` children and no
//! `RowMap` records — nothing is placed until W2.4's bindings.

use std::path::Path;

fn corpus_csv() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../corpus/imported/visio_basic_flowchart_test.csv")
}

/// The witnessed `TimeRefreshed`, reused so the gate is
/// byte-deterministic.
const TIME: &str = "2026-12-05T11:39:43";

#[test]
fn corpus_recordset_authors_the_pinned_recordsets_xml() {
    let rs = dc_data::from_csv(&corpus_csv()).expect("the corpus CSV parses");
    let authored = dc_data::author(&rs, None, TIME).expect("the corpus authors");
    assert_eq!(
        authored.recordsets_xml,
        "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n\
         <DataRecordSets NextID=\"2\" ActiveRecordsetID=\"1\" DataWindowOrder=\"1;\" \
         xmlns=\"http://schemas.microsoft.com/office/visio/2012/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xml:space=\"preserve\">\
         <DataRecordSet ID=\"1\" TimeRefreshed=\"2026-12-05T11:39:43\" \
         Name=\"visio_basic_flowchart_test\" NextRowID=\"9\">\
         <Rel r:id=\"rId1\"/>\
         <DataColumns SortColumn=\"Step_ID\">\
         <DataColumn ColumnNameID=\"Step_ID\" Name=\"_VisDM_Step_ID\" Label=\"Step_ID\" \
         LangID=\"en-US\" DataType=\"2\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"0\"/>\
         <DataColumn ColumnNameID=\"Shape_Name\" Name=\"_VisDM_Shape_Name\" Label=\"Shape_Name\" \
         LangID=\"en-US\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"1\"/>\
         <DataColumn ColumnNameID=\"Label\" Name=\"_VisDM_Label\" Label=\"Label\" \
         LangID=\"en-US\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"2\"/>\
         <DataColumn ColumnNameID=\"Department\" Name=\"_VisDM_Department\" Label=\"Department\" \
         LangID=\"en-US\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"3\"/>\
         <DataColumn ColumnNameID=\"Owner\" Name=\"_VisDM_Owner\" Label=\"Owner\" \
         LangID=\"en-US\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"4\"/>\
         <DataColumn ColumnNameID=\"SLA_Hours\" Name=\"_VisDM_SLA_Hours\" Label=\"SLA_Hours\" \
         LangID=\"en-US\" DataType=\"2\" Currency=\"13\" DisplayWidth=\"75\" DisplayOrder=\"5\"/>\
         </DataColumns>\
         <PrimaryKey ColumnNameID=\"Step_ID\"/>\
         </DataRecordSet></DataRecordSets>",
        "the container matches the note field-for-field"
    );
}

#[test]
fn corpus_recordset_authors_the_pinned_ado_cache() {
    let rs = dc_data::from_csv(&corpus_csv()).expect("the corpus CSV parses");
    let authored = dc_data::author(&rs, None, TIME).expect("the corpus authors");
    assert_eq!(
        authored.cache_xml,
        "<xml xmlns:s=\"uuid:BDC6E3F0-6DA3-11d1-A2A3-00AA00C14882\" \
         xmlns:dt=\"uuid:C2F41010-65B3-11d1-A29F-00AA00C14882\" \
         xmlns:rs=\"urn:schemas-microsoft-com:rowset\" xmlns:z=\"#RowsetSchema\">\n\
         \t<s:Schema id=\"RowsetSchema\">\n\
         \t\t<s:ElementType name=\"row\" content=\"eltOnly\" rs:updatable=\"true\">\n\
         \t\t\t<s:AttributeType name=\"c0\" rs:name=\"_Visio_RowID_\" rs:number=\"1\" \
         rs:nullable=\"true\" rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"int\" dt:maxLength=\"4\" rs:precision=\"0\" \
         rs:fixedlength=\"true\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:AttributeType name=\"Step_ID\" rs:number=\"2\" rs:nullable=\"true\" \
         rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"float\" dt:maxLength=\"8\" rs:precision=\"0\" \
         rs:fixedlength=\"true\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:AttributeType name=\"Shape_Name\" rs:number=\"3\" rs:nullable=\"true\" \
         rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"string\" dt:maxLength=\"255\" rs:precision=\"0\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:AttributeType name=\"Label\" rs:number=\"4\" rs:nullable=\"true\" \
         rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"string\" dt:maxLength=\"255\" rs:precision=\"0\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:AttributeType name=\"Department\" rs:number=\"5\" rs:nullable=\"true\" \
         rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"string\" dt:maxLength=\"255\" rs:precision=\"0\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:AttributeType name=\"Owner\" rs:number=\"6\" rs:nullable=\"true\" \
         rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"string\" dt:maxLength=\"255\" rs:precision=\"0\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:AttributeType name=\"SLA_Hours\" rs:number=\"7\" rs:nullable=\"true\" \
         rs:maydefer=\"true\" rs:write=\"true\">\n\
         \t\t\t\t<s:datatype dt:type=\"float\" dt:maxLength=\"8\" rs:precision=\"0\" \
         rs:fixedlength=\"true\"/>\n\
         \t\t\t</s:AttributeType>\n\
         \t\t\t<s:extends type=\"rs:rowbase\"/>\n\
         \t\t</s:ElementType>\n\
         \t</s:Schema>\n\
         \t<rs:data>\n\
         \t\t<z:row c0=\"1\" Step_ID=\"100\" Shape_Name=\"Start/End\" \
         Label=\"Start Order Process\" Department=\"Sales\" Owner=\"Alex Morgan\" SLA_Hours=\"1\"/>\n\
         \t\t<z:row c0=\"2\" Step_ID=\"200\" Shape_Name=\"Process\" \
         Label=\"Receive Customer Order\" Department=\"Sales\" Owner=\"Alex Morgan\" SLA_Hours=\"2\"/>\n\
         \t\t<z:row c0=\"3\" Step_ID=\"300\" Shape_Name=\"Decision\" \
         Label=\"Inventory Available?\" Department=\"Warehouse\" Owner=\"Samira Patel\" SLA_Hours=\"4\"/>\n\
         \t\t<z:row c0=\"4\" Step_ID=\"400\" Shape_Name=\"Process\" \
         Label=\"Pick and Pack Items\" Department=\"Warehouse\" Owner=\"Samira Patel\" SLA_Hours=\"8\"/>\n\
         \t\t<z:row c0=\"5\" Step_ID=\"500\" Shape_Name=\"Subprocess\" \
         Label=\"Backorder Fulfillment\" Department=\"Procurement\" Owner=\"Liam Chen\" SLA_Hours=\"48\"/>\n\
         \t\t<z:row c0=\"6\" Step_ID=\"600\" Shape_Name=\"Document\" \
         Label=\"Generate Shipping Label\" Department=\"Logistics\" Owner=\"Jordan Taylor\" SLA_Hours=\"1\"/>\n\
         \t\t<z:row c0=\"7\" Step_ID=\"700\" Shape_Name=\"Data\" \
         Label=\"Update CRM Tracking\" Department=\"IT / Ops\" Owner=\"System Automated\" SLA_Hours=\"0\"/>\n\
         \t\t<z:row c0=\"8\" Step_ID=\"800\" Shape_Name=\"Start/End\" \
         Label=\"Order Complete\" Department=\"Logistics\" Owner=\"Jordan Taylor\" SLA_Hours=\"1\"/>\n\
         \t</rs:data>\n\
         </xml>\n",
        "the ADO cache matches the note field-for-field: c0/_Visio_RowID_ leading, \
         columns named by ColumnNameID with float/string datatypes, and all 8 rows \
         cached — placed (1–4, 6, 7) and unplaced (5, 8) alike"
    );
}
