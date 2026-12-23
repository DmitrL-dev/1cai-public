use super::{Source, Temp};
use rentgen_workbench_runtime::semantic::{Failure, Query};

const FORM: &str = "base/Catalogs/A/Forms/F/Ext/Form.xml";
const MODULE: &str = "base/Catalogs/A/Forms/F/Ext/Form/Module.bsl";
const OWNER: &str = "base/Catalogs/A.xml";

fn fixture() -> Source {
    let mut source = Source::default();
    for (name, text) in [
        (OWNER, "<Catalog/>"),
        (
            FORM,
            concat!(
                "\u{feff}<Form>\r\n<Events>\r\n",
                "<Event>Open</Event>\n<Event>Перейти</Event>\n",
                "<Event>Missing</Event>\n<Event>Читать</Event>\n",
                "<Event>Note</Event>\n<Event>Пере<![CDATA[йти]]></Event>\n",
                "<Event>Ambiguous</Event>\n</Events></Form>"
            ),
        ),
        (
            MODULE,
            concat!(
                "\u{feff}Procedure Open()\r\nEndProcedure\r\n",
                "ЕслиЧитатьДанные = 1;\r\n\t// Асинх Процедура пЕрЕйТи (Параметр)\r\n",
                "Text = \"// Procedure Note()\";\nProcedure Ambiguous()\nEndProcedure\n",
                "Procedure AMBIGUOUS()\nEndProcedure\n"
            ),
        ),
        (
            "base/CommonModules/B/Ext/Module.bsl",
            "Procedure Missing() Export\nEndProcedure",
        ),
        ("ext/Catalogs/A/A.mdo", "<Catalog/>"),
        (
            "ext/Catalogs/A/Forms/F/Form.form",
            concat!(
                "<f:Form xmlns:f=\"http://g5.1c.ru/v8/dt/form\">\n",
                "<handlers>\n<event>Click</event>\n<name>Missing</name>\n</handlers>\n",
                "<handlers><event>Open</event><name>Missing</name></handlers>\n</f:Form>"
            ),
        ),
        (
            "ext/Catalogs/A/Forms/F/Module.bsl",
            "\u{feff} // Async Function Missing()\r\n",
        ),
    ] {
        source.files.insert(name.into(), text.into());
    }
    source
}

#[test]
fn unlinked_diagnoses_only_the_selected_module_and_keeps_every_designer_occurrence() {
    let dir = Temp::new();
    let mut src = fixture();
    let full = dir.request(Query::Handlers).run(&mut src).unwrap();
    let unchanged = std::fs::read(dir.image()).unwrap();
    src.read_log.clear();
    let issues = dir.request(Query::Unlinked).run(&mut src).unwrap();
    assert_eq!(issues.counts, full.counts);
    assert_eq!((issues.counts.handlers, issues.counts.linked), (8, 1));
    assert_eq!(issues.rows.len(), 7);
    assert!(issues.next_offset.is_none());
    assert_eq!(issues.scanned, 0);
    assert_eq!(src.read_log.len(), 4);
    assert_eq!(src.read_log.iter().filter(|p| *p == MODULE).count(), 1);
    let original = full.rows.iter().filter(|r| !r["unresolved"].is_null());
    let expected = [
        ("COMMENTED_DECLARATION", 4, Some(4)),
        ("NAME_ABSENT", 5, None),
        ("NAME_FRAGMENT", 6, Some(3)),
        ("NAME_MENTION", 7, Some(5)),
        ("COMMENTED_DECLARATION", 8, Some(4)),
        ("AMBIGUOUS_FORM_HANDLER", 9, None),
        ("COMMENTED_DECLARATION", 2, Some(1)),
    ];
    for ((row, prior), (reason, line, hint)) in issues.rows.iter().zip(original).zip(expected) {
        assert_eq!(row["form_line"], line);
        assert_eq!(row["evidence"], reason);
        assert_eq!(row["hint_line"], serde_json::json!(hint));
        assert_eq!(row["line"], serde_json::Value::Null);
        for (k, v) in prior.as_object().unwrap() {
            assert_eq!(row[k], *v);
        }
    }
    assert_eq!(std::fs::read(dir.image()).unwrap(), unchanged);
    src.offline = true;
    assert_eq!(
        dir.request(Query::Handlers).run(&mut src).unwrap().rows,
        full.rows
    );
}

#[test]
fn unresolved_page_refuses_corrupt_evidence_and_identifies_missing_owners() {
    let dir = Temp::new();
    let mut src = fixture();
    dir.request(Query::Summary).run(&mut src).unwrap();
    for p in [FORM, MODULE] {
        src.corrupt_path = Some(p.into());
        assert_eq!(
            dir.request(Query::Unlinked).run(&mut src).unwrap_err(),
            Failure::InvalidSource
        );
    }
    src.corrupt_path = None;
    src.files.remove(OWNER);
    let page = dir.request(Query::Unlinked).run(&mut src).unwrap();
    assert_eq!(page.rows[0]["evidence"], "OWNER_NOT_FOUND");
    src.files.insert(OWNER.into(), String::new());
    src.files.remove(MODULE);
    let page = dir.request(Query::Unlinked).run(&mut src).unwrap();
    assert_eq!(page.rows[0]["evidence"], "MODULE_NOT_FOUND");
    assert!(page.rows[0]["hint_line"].is_null());
}

#[test]
fn paged_issues_keep_byte_budgets_and_do_not_scan_a_later_form() {
    let dir = Temp::new();
    let mut src = fixture();
    let events = (0..205)
        .map(|i| format!("<Event>Absent{i}</Event>\n"))
        .collect::<String>();
    src.files
        .insert(FORM.into(), format!("<Form>\n{events}</Form>"));
    dir.request(Query::Summary).run(&mut src).unwrap();
    src.read_log.clear();
    let mut req = dir.request(Query::Unlinked);
    let first = req.run(&mut src).unwrap();
    assert_eq!(first.next_offset, Some(200));
    assert_eq!(src.read_log.len(), 2);
    req.offset = 200;
    let tail = req.run(&mut src).unwrap();
    assert_eq!(tail.rows[0]["form_line"], 202);
    assert_eq!(tail.rows.len(), 6);
    assert!(tail.next_offset.is_none());
    req.offset = 207;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::InvalidQuery);
    req.offset = 0;
    src.budget = Some(1);
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Limit);
    src.budget = Some(2048);
    let part = req.run(&mut src).unwrap();
    assert!(part.rows.len() >= 2);
    assert_eq!(part.next_offset, Some(part.rows.len()));
    assert!(part.rows.iter().map(|v| v.to_string().len()).sum::<usize>() <= 2048);
}

#[test]
fn unlinked_uses_physical_lines_and_strongest_evidence() {
    let dir = Temp::new();
    let mut src = fixture();
    src.files.insert(
        FORM.into(),
        concat!(
            "<Form>\r<!-- skipped -->\r",
            "<Event> </Event>\r<Event>invalid name</Event>\r",
            "  <Event\r name=\"Before\">\r  Action\r</Event>\r<Event>Other</Event></Form>"
        )
        .into(),
    );
    src.files.insert(
        MODULE.into(),
        concat!(
            "PreAction = True;\rAction();\r// Function Action ()\r",
            "// Procedure Action()\r // Procedure OtherName()\r// Other"
        )
        .into(),
    );
    let page = dir.request(Query::Unlinked).run(&mut src).unwrap();
    assert_eq!(page.counts.truncated_forms, 1);
    assert_eq!(page.rows[0]["form_line"], 5);
    assert_eq!(page.rows[0]["event_ordinal"], 1);
    assert_eq!(page.rows[0]["hint_line"], 3);
    assert_eq!(page.rows[0]["evidence"], "COMMENTED_DECLARATION");
    assert_eq!(page.rows[1]["form_line"], 9);
    assert_eq!(page.rows[1]["hint_line"], 6);
    assert_eq!(page.rows[1]["evidence"], "NAME_MENTION");
}

#[test]
fn unlinked_requires_fresh_access_and_never_publishes_an_interrupted_query() {
    let dir = Temp::new();
    let mut src = fixture();
    let req = dir.request(Query::Unlinked);
    src.exit_error = true;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    assert!(!dir.image().exists());
    src.exit_error = false;
    let cold = req.run(&mut src).unwrap();
    assert_eq!(cold.scanned, 5);
    let before = std::fs::read(dir.image()).unwrap();
    src.reads = 0;
    src.cancel = true;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Cancelled);
    assert_eq!(src.reads, 1);
    src.cancel = false;
    src.refuse = src.checks + 2;
    assert_eq!(req.run(&mut src).unwrap_err(), Failure::Access);
    assert_eq!(std::fs::read(dir.image()).unwrap(), before);
}
