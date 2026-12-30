"""Check the XML/BSL bindings only. No compilation or execution of the form."""

import re
from pathlib import Path
from xml.etree import ElementTree as ET

FORMS = Path(__file__).resolve().parent / "ExpenseDemo" / "Forms"
MD = {"": "http://v8.1c.ru/8.3/MDClasses"}
UI = {"": "http://v8.1c.ru/8.3/xcf/logform", "v8": "http://v8.1c.ru/8.1/data/core"}


def require(condition: bool, message: str) -> None:
    if not condition:
        raise SystemExit(f"expense-bsl: {message}")


def main() -> None:
    metadata = ET.parse(FORMS / "Check.xml").getroot()
    folder = FORMS / "Check" / "Ext"
    form = ET.parse(folder / "Form.xml").getroot()
    module = (folder / "Form" / "Module.bsl").read_text(encoding="utf-8-sig")

    require(metadata.get("version") == form.get("version") == "2.20", "XML versions")
    require(metadata.findtext("Form/Properties/Name", namespaces=MD) == "Check", "name")
    kind = metadata.findtext("Form/Properties/FormType", namespaces=MD)
    require(kind == "Managed", "form type")
    fields = form.findall("ChildItems/InputField", UI)
    paths = [field.findtext("DataPath", namespaces=UI) for field in fields]
    require(paths == ["СценарийJSON", "РезультатJSON"], "input and output paths")
    for field, path in zip(fields, paths):
        attr = form.find(f"Attributes/Attribute[@name='{path}']", UI)
        require(attr is not None, f"missing attribute {path}")
        require(attr.findtext("Type/v8:Type", namespaces=UI) == "xs:string", f"type {path}")
        length = attr.findtext("Type/v8:StringQualifiers/v8:Length", namespaces=UI)
        require(length == "0", f"limited length {path}")
        require(field.findtext("MultiLine", namespaces=UI) == "true", f"multiline {path}")
        readonly = field.findtext("ReadOnly", default="false", namespaces=UI)
        require(readonly == ("true" if path == "РезультатJSON" else "false"), f"edit mode {path}")

    changes = fields[0].findall("Events/Event[@name='OnChange']", UI)
    require([event.text for event in changes] == ["СценарийJSONПриИзменении"], "input change event")
    reset = (
        r"(?m)^&НаКлиенте\nПроцедура СценарийJSONПриИзменении\(Элемент\)\s+"
        r'РезультатJSON\s*=\s*"";\s+КонецПроцедуры\s*$'
    )
    require(len(re.findall(reset, module)) == 1, "output reset in client change handler")

    link = form.findtext("ChildItems/Button/CommandName", namespaces=UI)
    require(link == "Form.Command.Рассчитать", "button command")
    action = form.findtext("Commands/Command[@name='Рассчитать']/Action", namespaces=UI)
    require(action == "Рассчитать", "command action")
    handler = rf"(?m)^&НаКлиенте\nПроцедура {action}\(Команда\)\s*$"
    require(len(re.findall(handler, module)) == 1, "client handler")
    require("РазобратьСценарий(СценарийJSON)" in module, "input binding")
    require("РезультатJSON = ТекстОтвета;" in module, "output binding")
    print("expense-bsl: XML and client handler bindings OK (static only)")


if __name__ == "__main__":
    main()
