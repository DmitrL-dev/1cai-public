"""Check the Workbook layout only. The build verifies the generated BSL separately."""

from xml.etree import ElementTree as ET

from check_source import FORMS, MD, UI, require


def main() -> None:
    metadata = ET.parse(FORMS / "Workbook.xml").getroot()
    form = ET.parse(FORMS / "Workbook" / "Ext" / "Form.xml").getroot()
    require(metadata.get("version") == form.get("version") == "2.20", "Workbook XML versions")
    require(metadata.findtext("Form/Properties/Name", namespaces=MD) == "Workbook", "Workbook name")
    kind = metadata.findtext("Form/Properties/FormType", namespaces=MD)
    require(kind == "Managed", "Workbook form type")

    events = form.findall("Events/Event", UI)
    require(
        [(event.get("name"), event.text) for event in events] == [("OnOpen", "ПриОткрытии")],
        "Workbook open event",
    )
    require(form.findall(".//Event", UI) == events, "unexpected item event")
    require(not form.findall("Commands/Command", UI), "unexpected Workbook command")
    items = form.findall("ChildItems/*", UI)
    field = form.find("ChildItems/HTMLDocumentField[@name='РентгенHTML']", UI)
    require(field is not None and items == [field], "single Workbook HTML field")
    require(field.findtext("DataPath", namespaces=UI) == "РентгенHTML", "HTML field binding")
    for prop in ("HorizontalStretch", "VerticalStretch"):
        require(field.findtext(prop, namespaces=UI) == "true", f"HTML field {prop}")

    attrs = form.findall("Attributes/Attribute", UI)
    require(sorted(attr.get("name", "") for attr in attrs) == ["Объект", "РентгенHTML"], "attributes")
    obj = form.find("Attributes/Attribute[@name='Объект']", UI)
    require(obj.findtext("MainAttribute", namespaces=UI) == "true", "Workbook main attribute")
    object_type = obj.findtext("Type/v8:Type", namespaces=UI)
    require(object_type == "cfg:ExternalDataProcessorObject.ExpenseDemo", "Workbook owner")
    attr = form.find("Attributes/Attribute[@name='РентгенHTML']", UI)
    types = attr.findall("Type/v8:Type", UI)
    require([item.text for item in types] == ["xs:string"], "HTML attribute type")
    for prop, expected in (("Length", "0"), ("AllowedLength", "Variable")):
        value = attr.findtext(f"Type/v8:StringQualifiers/v8:{prop}", namespaces=UI)
        require(value == expected, f"HTML attribute {prop}")

    print("expense-bsl: Workbook HTML field and OnOpen binding OK (static XML only)")


if __name__ == "__main__":
    main()
