use super::*;
use std::io::Cursor as Buffer;

const INPUT: &[u8] = include_bytes!("../../fixtures/expense.json");

fn send(session: &mut Session, command: &str, arguments: Value) -> Result<Vec<Value>> {
    session.dispatch(&Request {
        seq: 2,
        command: command.into(),
        arguments,
    })
}
fn ready(zero: bool) -> Session {
    let mut s = Session::new(INPUT, 6).unwrap();
    send(
        &mut s,
        "initialize",
        json!({"adapterID":"rentgen-expense","linesStartAt1":!zero,"columnsStartAt1":!zero}),
    )
    .unwrap();
    s
}
fn configure(zero: bool) -> Session {
    let mut s = ready(zero);
    let reply = send(&mut s, "launch", json!({"stopOnEntry":true})).unwrap();
    assert_eq!(reply[0]["event"], "initialized");
    s
}

#[test]
fn pin_inputs_before_launch_and_reject_replacement() {
    let mut s = ready(false);
    for bad in [
        json!({"program":"other"}),
        json!({"noDebug":true}),
        json!({"sourceSha256":"wrong"}),
        json!({"scenarioSha256":"wrong"}),
        json!({"sourceSha256":null}),
    ] {
        assert!(send(&mut s, "launch", bad).is_err());
    }
    let pins = json!({"sourceSha256":s.cursor.report().source.sha256,"scenarioSha256":s.scenario});
    send(&mut s, "launch", pins).unwrap();
    assert!(send(&mut s, "launch", json!({})).is_err());
    assert!(send(&mut s, "stackTrace", json!({"threadId":1})).is_err());
    let partial = send(&mut s, "disconnect", json!({})).unwrap();
    assert_eq!(partial[0]["command"], "launch");
    assert_eq!(partial[0]["success"], false);
    assert_eq!(partial[1]["command"], "disconnect");
}

#[test]
fn entry_frames_identify_the_same_virtual_module_before_any_source_request() {
    let mut s = configure(false);
    send(&mut s, "configurationDone", json!({})).unwrap();
    let stack = send(&mut s, "stackTrace", json!({"threadId":1})).unwrap();
    let frames = stack[0]["body"]["stackFrames"].as_array().unwrap();
    assert_eq!(frames.len(), 2);
    assert_eq!(frames[0]["line"], 67);
    assert_eq!(frames[1]["line"], 48);
    let source = &frames[0]["source"];
    let module = bsl::embedded_module();
    assert_eq!(
        *source,
        json!({"name":"Module.bsl","path":"/Module.bsl","sourceReference":1,
            "checksums":[{"algorithm":"SHA256","checksum":format!("{:x}", Sha256::digest(module.as_bytes()))}]})
    );
    assert_eq!(&frames[1]["source"], source);
    let reply = send(
        &mut s,
        "source",
        json!({"sourceReference":1,"source":source}),
    )
    .unwrap();
    assert_eq!(
        reply[0]["body"],
        json!({"content":module,"mimeType":"text/x-rentgen-expense-bsl"})
    );
}

#[test]
fn respects_client_coordinates_and_passive_source_identity() {
    let mut s = configure(true);
    let reply = send(&mut s, "loadedSources", json!({})).unwrap();
    let sources = reply[0]["body"]["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 1);
    let source = sources[0].clone();
    assert_eq!(source["name"], "Module.bsl");
    assert_eq!(source["path"], "/Module.bsl");
    assert_eq!(source["sourceReference"], 1);
    assert_eq!(
        source["checksums"][0]["checksum"],
        s.cursor.report().source.sha256
    );
    let mut changed = source.clone();
    changed["checksums"][0]["checksum"] = json!("stale");
    for invalid in [
        json!({"path":"outside.bsl"}),
        json!({"path":"Module.bsl","sourceReference":1}),
        json!({"path":"//Module.bsl","sourceReference":1}),
        json!({"name":"Module.bsl","path":"../Module.bsl","sourceReference":1}),
        json!({"path":"/tmp/Module.bsl","sourceReference":1}),
        json!({"path":r"C:\src\Module.bsl","sourceReference":1}),
        json!({"path":"file:///Module.bsl","sourceReference":1}),
        json!({"sourceReference":2}),
        changed,
    ] {
        assert_eq!(
            send(
                &mut s,
                "setBreakpoints",
                json!({"source":invalid,"breakpoints":[]})
            ),
            Err(STALE)
        );
        assert_eq!(
            send(
                &mut s,
                "breakpointLocations",
                json!({"source":invalid,"line":92})
            ),
            Err(STALE)
        );
        assert_eq!(
            send(
                &mut s,
                "source",
                json!({"sourceReference":1,"source":invalid})
            ),
            Err(STALE)
        );
    }
    assert!(send(&mut s, "source", json!({"sourceReference":2})).is_err());
    let locations = send(
        &mut s,
        "breakpointLocations",
        json!({"source":source,"line":88,"endLine":92}),
    )
    .unwrap();
    let lines = locations[0]["body"]["breakpoints"].as_array().unwrap();
    let selected = lines
        .iter()
        .map(|x| x["line"].as_u64().unwrap())
        .collect::<Vec<_>>();
    assert!(selected.contains(&88) && selected.contains(&92));
    assert!(selected.windows(2).all(|p| p[0] < p[1]));
    let result = send(
        &mut s,
        "setBreakpoints",
        json!({"source":source,
        "breakpoints":[{"line":92,"column":0},{"line":92,"condition":"no"},{"line":0},{"line":92,"column":1}]}),
    )
    .unwrap();
    let points = &result[0]["body"]["breakpoints"];
    assert_eq!(points[0]["line"], 92);
    assert_eq!(points[0]["source"], source);
    assert_eq!(points[0]["verified"], true);
    assert_eq!(points[1]["verified"], false);
    assert_eq!(points[2]["verified"], false);
    assert_eq!(points[3]["verified"], false);
    let start = send(&mut s, "configurationDone", json!({})).unwrap();
    assert_eq!(start[0]["command"], "configurationDone");
    assert_eq!(start[1]["command"], "launch");
    assert_eq!(start[2]["body"]["reason"], "entry");
    assert!(send(&mut s, "configurationDone", json!({})).is_err());
    assert!(send(&mut s, "continue", json!({"threadId":2})).is_err());
    let hit = send(&mut s, "continue", json!({"threadId":1})).unwrap();
    assert_eq!(hit[1]["body"]["hitBreakpointIds"], json!([93]));
    let stack = send(&mut s, "stackTrace", json!({"threadId":1,"levels":1})).unwrap();
    let body = &stack[0]["body"];
    assert_eq!(body["totalFrames"], 2);
    assert_eq!(body["stackFrames"].as_array().unwrap().len(), 1);
    assert_eq!(body["stackFrames"][0]["source"], source);
    assert_eq!(body["stackFrames"][0]["line"], 92);
    assert_eq!(body["stackFrames"][0]["column"], 0);
    let id = &body["stackFrames"][0]["id"];
    let watch = json!({"frameId":id,"expression":"Остатки[Пара.Ключ]","context":"watch"});
    assert_eq!(
        send(&mut s, "evaluate", watch.clone()).unwrap()[0]["body"]["result"],
        "107500"
    );
    for context in ["repl", "clipboard"] {
        assert!(send(
            &mut s,
            "evaluate",
            json!({"frameId":id,"expression":"Пара.Ключ","context":context})
        )
        .is_err());
    }
    send(&mut s, "stepBack", json!({"threadId":1})).unwrap();
    assert_eq!(send(&mut s, "evaluate", watch), Err(STALE));
    assert_eq!(send(&mut s, "scopes", json!({"frameId":id})), Err(STALE));
}

fn packet(v: Value) -> Vec<u8> {
    let mut frame = Vec::new();
    wire::write(&mut frame, &v).unwrap();
    frame
}

#[test]
fn invalid_sequence_is_terminal_and_never_echoes_the_payload() {
    let init = packet(
        json!({"seq":1,"command":"initialize","type":"request","arguments":{"adapterID":"test"}}),
    );
    let duplicate = packet(
        json!({"seq":1,"command":"launch","type":"request","arguments":{"name":"never_echo_me"}}),
    );
    let mut input = Buffer::new([init, duplicate].concat());
    let mut out = vec![];
    assert_eq!(
        Session::new(INPUT, 6).unwrap().serve(&mut input, &mut out),
        Err("DAP_SEQUENCE")
    );
    let text = String::from_utf8(out).unwrap();
    assert_eq!(text.matches("Content-Length:").count(), 1);
    assert!(!text.contains("never_echo_me"));
}

#[test]
fn restart_does_not_reuse_a_recording_or_stale_data() {
    let mut mutable = INPUT.to_vec();
    let mut s = Session::new(&mutable, 6).unwrap();
    mutable.fill(0);
    assert!(Session::new(&mutable, 6).is_err());
    assert_eq!(s.cursor.report().events.len(), 25);
    let mut output = Vec::new();
    let mut input = Buffer::new(packet(
        json!({"seq":1,"command":"disconnect","type":"request"}),
    ));
    s.serve(&mut input, &mut output).unwrap();
    assert_eq!(
        output,
        packet(
            json!({"type":"response","command":"disconnect","request_seq":1,"success":true,"body":{},"seq":1})
        )
    );
    assert!(matches!(s.phase, Phase::Closed));
}
