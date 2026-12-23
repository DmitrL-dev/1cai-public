"""Components report support explicitly and refuse before side effects (PORT-GATE-01)."""
import pytest

from rentgen_core import capabilities, gui

EXPECTED = {
    "win32": {"local_gui": False, "observer_service": True, "native_execution": True, "companion_editor": True},
    "linux": {"local_gui": True, "observer_service": False, "native_execution": False, "companion_editor": False},
    "darwin": {"local_gui": False, "observer_service": False, "native_execution": False, "companion_editor": False},
}


@pytest.mark.parametrize("platform", sorted(EXPECTED))
def test_component_matrix_is_explicit_with_reasons(monkeypatch, platform):
    monkeypatch.setattr(capabilities, "_platform", platform)
    components = capabilities.capability_report()["components"]
    assert {name: row["supported"] for name, row in components.items()} == EXPECTED[platform]
    for row in components.values():
        assert (row["reason"] is None) is row["supported"]
    assert capabilities.component_status("unreviewed") == {
        "supported": False,
        "reason": "No reviewed component contract exists",
    }


@pytest.mark.parametrize("platform", ["win32", "darwin"])
def test_local_gui_refuses_before_reading_inputs(monkeypatch, tmp_path, platform):
    monkeypatch.setattr(capabilities, "_platform", platform)
    missing = tmp_path / "absent"
    with pytest.raises(SystemExit) as error:
        gui.main([
            "--registry", str(missing / "registry.sqlite3"),
            "--identity-profile", str(missing / "identity.json"),
            "--input-core", str(missing / "rentgen-input-core"),
            "--project", "00000000-0000-4000-8000-000000000001",
            "--input-core-sha256", "a" * 64,
        ])
    assert error.value.code == 2
    assert not missing.exists()


def test_operations_do_not_depend_on_group_order():
    reverse = dict(reversed(list(capabilities._GROUPS.items())))
    assert capabilities._command_capabilities(reverse) == capabilities.COMMAND_CAPABILITIES
    with pytest.raises(ValueError, match="Ambiguous"):
        capabilities._command_capabilities({**reverse, "another": ("draft-edit",)})
    reverse.pop("snapshot.source.read")
    with pytest.raises(ValueError, match="Missing explicit"):
        capabilities._command_capabilities(reverse)


@pytest.mark.parametrize("platform", ["linux", "win32", "darwin", "freebsd14"])
def test_membership_commands_are_independent_of_other_administration(monkeypatch, platform):
    from rentgen_core.stdio_mcp import TOOL_SCHEMAS

    monkeypatch.setattr(capabilities, "_platform", platform)
    status = capabilities.capability_report()["capabilities"]
    members = {"membership-set", "membership-revoke"}
    for command in members:
        assert capabilities.operation_supported(command) is (platform in {"linux", "win32"})
        assert capabilities.COMMAND_CAPABILITIES[command] == "project.membership.write"
    assert set(status["project.membership.write"]["operations"]) == members
    legacy = status["state.administration.write"]
    assert members <= set(legacy["operations"])
    assert legacy["supported"] is (platform == "win32")
    for command in set(legacy["operations"]) - members:
        assert capabilities.operation_supported(command) is (platform == "win32")
    assert members.isdisjoint(capabilities.operation_name(tool) for tool in TOOL_SCHEMAS)
    groups = dict(reversed(list(capabilities._GROUPS.items())))
    assert capabilities._command_capabilities(groups) == capabilities.COMMAND_CAPABILITIES
    groups.pop("project.membership.write")
    with pytest.raises(ValueError, match="Missing explicit"):
        capabilities._command_capabilities(groups)
