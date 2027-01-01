"""Negative controls for the observer, independent of the live Linux exercise."""
import io
import json
from pathlib import Path
from types import SimpleNamespace

import pytest
import yaml

from scripts.verification import expense_dap as dap
from scripts.verification import expense_retained as retained


def test_only_verified_main_builds_can_supply_the_retained_dap_report():
    steps = yaml.safe_load(Path(".github/workflows/portable-ci.yml").read_bytes())["jobs"]["linux"]["steps"]
    direct, = [s for s in steps if s.get("id") == "direct_upload"]
    check, = [s for s in steps if s.get("id") == "retained_dap"]
    upload, = [s for s in steps if s.get("with", {}).get("name", "").startswith("experimental-linux-python-")]
    assert steps.index(direct) < steps.index(check) < steps.index(upload)
    assert check["if"] == ("matrix.python == '3.11' && github.event_name == 'push' && "
                           "github.ref == 'refs/heads/main' && !cancelled() && steps.direct_upload.outcome == 'success'")
    assert check["env"] == {"RENTGEN_DIRECT_REPORT_SHA256": "${{ steps.saved_build.outputs.report }}"}
    assert "continue-on-error" not in check
    shell = check["run"]
    assert retained.PROBE.as_posix() in shell and retained.EXAMPLE.as_posix() in shell
    start = shell.index('CARGO_NET_OFFLINE=true python -I -B "$driver"')
    assert shell.index("git show") < shell.index("RENTGEN_DIRECT_REPORT_SHA256") < start
    assert start < shell.rindex('sha256_of "$direct"') < shell.index("jq -e") < shell.index("mv ")
    assert upload["if"] == "always()"
    assert [p for p in upload["with"]["path"].splitlines() if "retained" in p] == ["output/retained-dap.json"]
    assert direct["with"]["path"] == "output/saved-expense.json"


def exchange(command, *, response=None, event=None):
    frames = [
        dict(seq=12, type="response", command=command, request_seq=9,
             message="DAP_ACCESS_DENIED", success=False),
        dict(seq=13, type="event", event="terminated", body={}),
    ]
    frames[0].update(response or {})
    frames[1].update(event or {})
    wire = b"".join(dap.frame(json.dumps(obj).encode()) for obj in frames)
    process = SimpleNamespace(stdin=io.BytesIO())
    client = dap.Client(process, io.BytesIO(wire), source_sha256="0" * 64)
    client.received = 11
    client.sent = 8
    return client, frames


@pytest.mark.parametrize("command", ["source", "variables"])
def test_observer_accepts_only_the_ordered_denial_for_its_own_request(command):
    client, frames = exchange(command)
    assert retained.deny(client, command) == frames
    assert (client.sent, client.received) == (9, 13)
    assert json.loads(client.stdin.getvalue().split(b"\r\n\r\n")[1]) == {
        "seq": 9, "type": "request", "command": command, "arguments": {},
    }


@pytest.mark.parametrize(("response", "event"), [
    ({"body": {"content": "private"}}, {}),
    ({"message": "DAP_STALE_REFERENCE"}, {}),
    ({"success": 0}, {}),
    ({"success": True}, {}),
    ({"request_seq": 9.0}, {}),
    ({"request_seq": 8}, {}),
    ({"command": "source"}, {}),
    ({"type": "event"}, {}),
    ({}, {"seq": 14}),
    ({}, {"event": "stopped"}),
    ({}, {"body": {"variables": []}}),
    ({}, {"extra": "private"}),
])
def test_observer_rejects_stale_malformed_or_data_bearing_replies(response, event):
    client, _ = exchange("variables", response=response, event=event)
    with pytest.raises(AssertionError):
        retained.deny(client, "variables", variablesReference=7)
