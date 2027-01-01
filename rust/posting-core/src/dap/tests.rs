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
    let init = send(
        &mut s,
        "initialize",
        json!({"adapterID":"rentgen-expense","linesStartAt1":!zero,"columnsStartAt1":!zero}),
    )
    .unwrap();
    assert_eq!(init[0]["body"]["supportsConditionalBreakpoints"], true);
    s
}
fn configure(zero: bool) -> Session {
    let mut s = ready(zero);
    let reply = send(&mut s, "launch", json!({"stopOnEntry":true})).unwrap();
    assert_eq!(reply.len(), 1);
    assert_eq!(reply[0]["event"], "initialized");
    s
}

fn model_launch(s: &Session) -> Value {
    json!({
        "rentgenWaitForModel":true,
        "stopOnEntry":true,
        "sourceSha256":s.cursor.report().source.sha256,
        "scenarioSha256":s.scenario,
    })
}

#[test]
fn an_embedded_save_requires_both_digests_and_the_same_build_on_every_source() {
    let digest = bsl::embedded_source().unwrap().sha256;
    let (saved, other) = ("a".repeat(64), "b".repeat(64));
    let bad = "DAP_INPUT_MISMATCH";
    for malformed in [
        String::new(),
        format!("v2:{saved}:{digest}"),
        format!("v1:{}:{digest}", saved.to_uppercase()),
        format!("v1:{}:{digest}", &saved[..63]),
        format!("v1:{saved}:{other}"),
        format!("v1:{saved}:{digest}:extra"),
    ] {
        assert!(matches!(Session::with_build(INPUT,6,Some(&malformed)), Err(code) if code == bad));
    }
    let mut plain = ready(false);
    let mut launch = model_launch(&plain);
    launch["buildInputsId"] = json!(saved);
    assert_eq!(send(&mut plain, "launch", launch.clone()), Err(bad));
    let mut s = Session::with_build(INPUT, 6, Some(&format!("v1:{saved}:{digest}"))).unwrap();
    send(&mut s, "initialize", json!({"adapterID":"rentgen-expense"})).unwrap();
    for key in ["sourceSha256", "scenarioSha256", "buildInputsId"] {
        let mut missing = launch.clone();
        missing["rentgenWaitForModel"] = json!(false);
        missing.as_object_mut().unwrap().remove(key);
        assert_eq!(send(&mut s, "launch", missing), Err(bad));
        let mut wrong = launch.clone();
        wrong[key] = json!(other);
        assert_eq!(send(&mut s, "launch", wrong), Err(bad));
    }
    let announcement = send(&mut s, "launch", launch).unwrap();
    assert_eq!(announcement.len(), 2);
    assert_eq!(announcement[0]["event"], "initialized");
    assert_eq!(announcement[1]["event"], "loadedSource");
    send(&mut s, "configurationDone", json!({})).unwrap();
    let mut sources = send(&mut s, "loadedSources", json!({})).unwrap();
    let source = sources[0]["body"]["sources"][0].take();
    assert_eq!(source["adapterData"], json!({"buildInputsId":saved}));
    assert_eq!(
        announcement[1]["body"],
        json!({"reason":"new","source":source})
    );
    let mut old = source.clone();
    old["adapterData"]["buildInputsId"] = json!(other);
    for request in [
        json!({"sourceReference":1}),
        json!({"sourceReference":1,"source":{"path":"/Module.bsl","sourceReference":1}}),
        json!({"sourceReference":1,"source":old}),
    ] {
        assert_eq!(send(&mut s, "source", request), Err(STALE));
    }
    for cmd in ["setBreakpoints", "breakpointLocations"] {
        assert_eq!(
            send(&mut s, cmd, json!({"source":old,"line":93})),
            Err(STALE)
        );
    }
    send(
        &mut s,
        "source",
        json!({"sourceReference":1,"source":source}),
    )
    .unwrap();
    let ack = "rentgenModelReady";
    assert_eq!(send(&mut s, ack, json!({"sourceSha256":digest})), Err(bad));
    assert_eq!(
        send(
            &mut s,
            ack,
            json!({"sourceSha256":digest,"buildInputsId":other})
        ),
        Err(bad)
    );
    send(
        &mut s,
        ack,
        json!({"sourceSha256":digest,"buildInputsId":saved}),
    )
    .unwrap();
    let reply = send(&mut s, "stackTrace", json!({"threadId":1})).unwrap();
    let stack = reply[0]["body"]["stackFrames"].as_array().unwrap();
    assert_eq!(stack.len(), 2);
    assert!(stack.iter().all(|frame| frame["source"] == source));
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
fn waiting_for_the_model_requires_entry_and_both_pins() {
    let mut s = ready(false);
    for value in [json!(null), json!("true"), json!(1)] {
        let mut args = model_launch(&s);
        args["rentgenWaitForModel"] = value;
        assert_eq!(send(&mut s, "launch", args), Err(INVALID));
    }
    for (key, wrong, error) in [
        ("stopOnEntry", json!(false), INVALID),
        ("sourceSha256", json!("wrong"), "DAP_INPUT_MISMATCH"),
        ("scenarioSha256", json!("wrong"), "DAP_INPUT_MISMATCH"),
    ] {
        let mut args = model_launch(&s);
        args[key] = wrong;
        assert_eq!(send(&mut s, "launch", args.clone()), Err(error));
        args.as_object_mut().unwrap().remove(key);
        assert_eq!(send(&mut s, "launch", args), Err(error));
    }
    send(&mut s, "launch", json!({"rentgenWaitForModel":false})).unwrap();
    let replies = send(&mut s, "configurationDone", json!({})).unwrap();
    assert_eq!(replies[2]["event"], "terminated");
}

#[test]
fn entry_waits_for_a_valid_source_after_configuration_then_one_exact_acknowledgement() {
    let mut s = ready(false);
    let launch = model_launch(&s);
    let ack = json!({"sourceSha256":launch["sourceSha256"]});
    let request = "rentgenModelReady";
    assert_eq!(send(&mut s, request, ack.clone()), Err(STATE));
    send(&mut s, "launch", launch).unwrap();
    send(&mut s, "source", json!({"sourceReference":1})).unwrap();
    assert_eq!(send(&mut s, request, ack.clone()), Err(STATE));
    let replies = s
        .dispatch(&Request {
            seq: 5,
            command: "configurationDone".into(),
            arguments: json!({}),
        })
        .unwrap();
    assert_eq!(
        replies,
        vec![
            response(5, "configurationDone", json!({})),
            response(2, "launch", json!({})),
        ]
    );
    assert_eq!(send(&mut s, request, ack.clone()), Err(STATE));
    assert_eq!(
        send(&mut s, "stackTrace", json!({"threadId":1})),
        Err("DAP_NOT_STOPPED")
    );
    let loaded = send(&mut s, "loadedSources", json!({})).unwrap();
    let source = &loaded[0]["body"]["sources"][0];
    send(&mut s, "threads", json!({})).unwrap();
    send(
        &mut s,
        "setBreakpoints",
        json!({"source":source,"breakpoints":[{"line":93}]}),
    )
    .unwrap();
    for invalid in [
        json!({"sourceReference":2}),
        json!({"sourceReference":1,"source":{"path":"/tmp/Module.bsl"}}),
    ] {
        assert_eq!(send(&mut s, "source", invalid), Err(STALE));
        assert_eq!(send(&mut s, request, ack.clone()), Err(STATE));
    }
    let module = send(
        &mut s,
        "source",
        json!({"sourceReference":1,"source":source}),
    )
    .unwrap();
    assert_eq!(module.len(), 1);
    assert_eq!(module[0]["body"]["content"], bsl::embedded_module());
    for invalid in [
        json!({}),
        json!({"sourceSha256":null}),
        json!({"scenarioSha256":s.scenario}),
        json!({"sourceSha256":ack["sourceSha256"],"path":"/Module.bsl"}),
    ] {
        assert_eq!(send(&mut s, request, invalid), Err(INVALID));
    }
    assert_eq!(
        send(&mut s, request, json!({"sourceSha256":"wrong"})),
        Err("DAP_INPUT_MISMATCH")
    );
    for cmd in ["stackTrace", "continue", "next"] {
        assert_eq!(
            send(&mut s, cmd, json!({"threadId":1})),
            Err("DAP_NOT_STOPPED")
        );
    }
    assert_eq!(
        send(&mut s, request, ack.clone()).unwrap(),
        vec![
            response(2, request, json!({})),
            event(
                "stopped",
                json!({"threadId":1,"allThreadsStopped":true,"reason":"entry"})
            ),
        ]
    );
    assert_eq!(send(&mut s, request, ack), Err(STATE));
    let stack = send(&mut s, "stackTrace", json!({"threadId":1})).unwrap();
    assert_eq!(stack[0]["body"]["stackFrames"][0]["line"], 67);
    let hit = send(&mut s, "continue", json!({"threadId":1})).unwrap();
    assert_eq!(hit[1]["body"]["hitBreakpointIds"], json!([93]));
}

#[test]
fn disconnect_while_waiting_never_answers_launch_twice() {
    for fetched in [false, true] {
        let mut s = ready(false);
        let launch = model_launch(&s);
        send(&mut s, "launch", launch).unwrap();
        send(&mut s, "configurationDone", json!({})).unwrap();
        if fetched {
            send(&mut s, "source", json!({"sourceReference":1})).unwrap();
        }
        assert_eq!(
            send(&mut s, "disconnect", json!({})).unwrap(),
            vec![response(2, "disconnect", json!({}))]
        );
        assert!(matches!(s.phase, Phase::Closed));
    }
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

#[test]
fn a_condition_selects_individual_visits_and_agrees_in_both_directions() {
    for zero in [false, true] {
        let mut s = configure(zero);
        let source = s.source();
        let line = 92 - usize::from(zero);
        let rule = "Пара.Значение > Остатки[Пара.Ключ]";
        let reply = send(
            &mut s,
            "setBreakpoints",
            json!({"source":source,"breakpoints":[
            {"line":line,"column":usize::from(!zero),"condition":rule},
            {"line":line}]}),
        )
        .unwrap();
        let accepted = &reply[0]["body"]["breakpoints"];
        assert_eq!(
            accepted[0],
            json!({"line":line,"source":source,"verified":true,"id":92})
        );
        assert_eq!(accepted[1]["verified"], false);
        send(&mut s, "configurationDone", json!({})).unwrap();
        // A bad tail must not partially install the preceding unconditional point.
        assert_eq!(
            send(
                &mut s,
                "setBreakpoints",
                json!({"source":source,"breakpoints":[
          {"line":line},{"line":null}]})
            ),
            Err(INVALID)
        );
        assert_eq!(
            send(
                &mut s,
                "setBreakpoints",
                json!({"source":{"sourceReference":2},"breakpoints":[]})
            ),
            Err(STALE)
        );
        for (command, reason, key, number) in [
            ("continue", "breakpoint", "CABLE", 92),
            ("stepBack", "step", "SWITCH", 92),
            ("next", "breakpoint", "CABLE", 92),
            ("next", "step", "CABLE", 93),
            ("reverseContinue", "breakpoint", "CABLE", 92),
            ("reverseContinue", "entry", "", 67),
        ] {
            let response = send(&mut s, command, json!({"threadId":1})).unwrap();
            let body = &response[1]["body"];
            assert_eq!(body["reason"], reason);
            if reason == "breakpoint" {
                assert_eq!(body["hitBreakpointIds"], json!([92]));
            } else {
                assert!(body.get("hitBreakpointIds").is_none());
            }
            let event = s.cursor.current().unwrap();
            assert_eq!(event.line, number);
            if !key.is_empty() {
                assert_eq!(event.locals["Пара.Ключ"], key);
            }
        }
        // A valid replacement with no matching events must clear the old hits.
        let reply = send(
            &mut s,
            "setBreakpoints",
            json!({"source":source,"breakpoints":[
            {"line":line,"condition":"Пара.Значение < -1"}]}),
        )
        .unwrap();
        assert_eq!(reply[0]["body"]["breakpoints"][0]["verified"], true);
        assert_eq!(
            send(&mut s, "continue", json!({"threadId":1})).unwrap()[1]["event"],
            "terminated"
        );
    }
}

#[test]
fn conditions_are_total_typed_comparisons_not_code_or_logpoints() {
    let mut s = configure(false);
    let events = &s.cursor.report().events;
    for (expr, expected) in [
        (r#"Позиция.sku = "CABLE""#, vec![16, 20]),
        (r#"Позиция.sku <> "CABLE""#, vec![11]),
        ("Сумма >= 60000", vec![20]),
        ("Сумма <= 0", vec![11, 16]),
        ("Сумма < Позиция.milli", vec![11, 16]),
        ("Сумма > 0", vec![20]),
        ("Проведение = Истина", vec![11, 16, 20]),
        ("Проведение <> Ложь", vec![11, 16, 20]),
        ("Действие.lines.Количество() = 3", vec![11, 16, 20]),
    ] {
        let rule = condition::Rule::prepare(events, 89, Some(&json!(expr))).unwrap();
        assert_eq!(
            (0..events.len())
                .filter(|&i| rule.hit(i))
                .collect::<Vec<_>>(),
            expected,
            "{expr}"
        );
    }
    // At 85 the first event has no sum. At 86 some sums are null.
    for line in [85, 86] {
        assert!(condition::Rule::prepare(events, line, Some(&json!("Сумма = 0"))).is_none());
    }
    let mut limit = String::from("Сумма=0");
    limit.push_str(&" ".repeat(256 - limit.len()));
    assert!(condition::Rule::prepare(events, 89, Some(&json!(limit))).is_some());
    let mut points = vec![
        json!({"line":89,"hitCondition":"2"}),
        json!({"line":89,"logMessage":"text"}),
        json!({"line":89,"condition":"Сумма=0","logMessage":"text"}),
    ];
    for expr in [
        json!(null),
        json!(true),
        json!(3),
        json!(["Сумма"]),
        json!(""),
        json!("Истина"),
        json!("Сумма ="),
        json!("Сумма == 0"),
        json!("Сумма = 1.5"),
        json!("Сумма=01"),
        json!("Сумма = 9223372036854775808"),
        json!("Сумма = Ложь"),
        json!("Сумма = Позиция.sku"),
        json!(r#"Позиция.sku > "CABLE""#),
        json!(r#"Сумма = "0""#),
        json!("Сумма=0\n"),
        json!("Сумма > 0 И Проведение"),
        json!("Сумма = Вычислить(1)"),
        json!("сумма = 0"),
        json!(format!("{limit} ")),
    ] {
        points.push(json!({"line":89,"condition":expr}));
    }
    points.push(json!({"line":89,"condition":"Сумма > 0"}));
    let source = s.source();
    let reply = send(
        &mut s,
        "setBreakpoints",
        json!({"source":source,"breakpoints":points}),
    )
    .unwrap();
    let result = reply[0]["body"]["breakpoints"].as_array().unwrap();
    assert_eq!(result.len(), points.len());
    for (index, r) in result.iter().enumerate() {
        assert_eq!(r["verified"], index + 1 == points.len(), "{index}");
    }
}

#[test]
fn retained_admission_requires_a_bound_build_before_any_execution_or_reply() {
    let hash = bsl::embedded_source().unwrap().sha256;
    let stamp = format!("v1:{}:{hash}", "f".repeat(64));
    let mut reader = Buffer::new(vec![0; 256]);
    let mut output = Vec::new();
    let mut calls = 0;
    for (pin, err) in [
        (None, "DAP_INPUT_MISMATCH"),
        (Some("invalid"), "DAP_INPUT_MISMATCH"),
        (Some(stamp.as_str()), "DAP_ACCESS_DENIED"),
    ] {
        let status = access::serve(
            b"invalid scenario",
            6,
            pin,
            &mut reader,
            &mut output,
            |_| {
                calls += 1;
                None::<u64>
            },
        );
        assert_eq!(status, Err(err));
    }
    assert_eq!(calls, 1);
    assert_eq!(reader.position(), 0);
    assert!(output.is_empty());
}

#[test]
fn revoke_or_replace_a_grant_before_each_batch_including_pending_launch_and_stop() {
    let digest = bsl::embedded_source().unwrap().sha256;
    let id = "a".repeat(64);
    let scenario = format!("{:x}", Sha256::digest(INPUT));
    let stamp = format!("v1:{id}:{digest}");
    let source = Session::with_build(INPUT, 6, Some(&stamp))
        .unwrap()
        .source();
    let commands = [
        ("initialize", json!({"adapterID":"test"})),
        (
            "launch",
            json!({"buildInputsId":id,"scenarioSha256":scenario,"sourceSha256":digest,"stopOnEntry":true}),
        ),
        ("configurationDone", json!({})),
        ("source", json!({"sourceReference":1,"source":source})),
        ("stackTrace", json!({"threadId":1})),
        ("scopes", json!({"frameId":5})),
        ("variables", json!({"variablesReference":7})),
        (
            "evaluate",
            json!({"frameId":5,"context":"watch","expression":"Состояние.Ревизия"}),
        ),
        ("next", json!({"threadId":1})),
        ("disconnect", json!({})),
    ];
    let requests = commands
        .iter()
        .enumerate()
        .map(|(i, (name, args))| {
            packet(json!({"type":"request","seq":i+1,"command":name,"arguments":args}))
        })
        .collect::<Vec<_>>();
    let stream = requests.concat();
    let baseline = |count: usize| {
        let mut bytes = Vec::new();
        Session::with_build(INPUT, 6, Some(&stamp))
            .unwrap()
            .serve(&mut Buffer::new(requests[..count].concat()), &mut bytes)
            .unwrap();
        bytes
    };
    let complete = baseline(commands.len());
    let text = std::str::from_utf8(&complete).unwrap();
    assert!(!text.contains("\"success\":false"));
    assert_eq!(text.matches("Content-Length:").count(), 14);
    assert!(text.contains("ПрименитьКоманду"));
    let allow = Some(("reader", 7));
    let mut accepted = vec![];
    let mut checks = 0;
    access::serve(
        INPUT,
        6,
        Some(&stamp),
        &mut Buffer::new(&stream),
        &mut accepted,
        |pins| {
            assert_eq!(pins.build_inputs_id, id);
            assert_eq!(pins.source_sha256, digest);
            assert_eq!(pins.scenario_sha256, scenario);
            assert_eq!(pins.step, 6);
            checks += 1;
            allow
        },
    )
    .unwrap();
    assert_eq!(accepted, complete);
    assert_eq!(checks, commands.len()); // admission plus nine deliveries, disconnect is unconditional

    for n in 1..commands.len() {
        let mut expected = baseline(n - 1);
        let mut serial = std::str::from_utf8(&expected)
            .unwrap()
            .matches("Content-Length:")
            .count();
        let mut append = |mut value: Value| {
            serial += 1;
            value["seq"] = json!(serial);
            expected.extend(packet(value));
        };
        if n == 3 {
            append(
                json!({"type":"response","request_seq":2,"command":"launch","success":false,"message":"DAP_ACCESS_DENIED"}),
            );
        }
        append(
            json!({"type":"response","request_seq":n,"command":commands[n-1].0,"success":false,"message":"DAP_ACCESS_DENIED"}),
        );
        append(json!({"type":"event","event":"terminated","body":{}}));
        for replacement in [None, Some(("reader", 9)), Some(("another", 7))] {
            let mut read = Buffer::new(&stream);
            let mut answer = vec![];
            let mut checks = 0;
            access::serve(INPUT, 6, Some(&stamp), &mut read, &mut answer, |_| {
                checks += 1;
                if checks == n + 1 {
                    replacement
                } else {
                    allow
                }
            })
            .unwrap();
            assert_eq!(checks, n + 1);
            assert_eq!(read.position() as usize, requests[..n].concat().len());
            assert_eq!(answer, expected, "denial at frame {n}");
        }
    }
}
