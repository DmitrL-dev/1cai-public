use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

#[test]
fn exact_frame_includes_utf8_escaped_id_per_row_padding_and_cli_lf() {
    let snapshot = hex([2; 32]);
    let mut src = Source::default();
    let mut refs = Vec::new();
    let mut rows = Vec::new();
    let mut total = 0;
    for size in [0, 1, 2, 3, 4, 7, 8, 769] {
        let path = format!("base/Форма_{size}.bsl");
        let bytes = "a".repeat(size);
        let sha = hex(digest(bytes.as_bytes()));
        total += size;
        src.files.insert(path.clone(), bytes.clone());
        refs.push(source_ref(&src, &path));
        let encoded = STANDARD.encode(bytes);
        rows.push(format!(
            concat!(
                r#"{{"ref":{{"snapshot":{{"project_id":"p","snapshot_id":"{}","manifest_hash":"{}"}},"#,
                r#""layer_id":"base","relative_path":"Форма_{}.bsl","raw_sha256":"{}"}},"#,
                r#""raw_sha256":"{}","size_bytes":{},"encoding":"base64","data":"{}"}}"#,
            ),
            snapshot, snapshot, size, sha, sha, size, encoded
        ));
    }
    let page = format!(
        r#"{{"scope":"{}","snapshot":"{snapshot}","total_bytes":{total},"sources":[{}]}}"#,
        hex(scope("reg", "p")),
        rows.join(",")
    );
    let id = format!("\"\\\n{}", "x".repeat(33));
    let cli = format!(
        "{{\"result\":{{\"source_batch\":{page}}},\"request_id\":{}}}\n",
        serde_json::to_string(&id).unwrap()
    );
    let request = serde_json::to_string(&refs).unwrap();
    for (mode, expected) in [
        (BatchOutput::Mcp, &page),
        (BatchOutput::Page, &page),
        (BatchOutput::Cli(&id), &cli),
    ] {
        let before = (src.reads, src.checks, src.closed);
        let plan = mode
            .prepare(&mut src, "reg", "p", &snapshot, &request)
            .unwrap();
        assert_eq!(plan.frame_len(), expected.len());
        let mut bytes = vec![0xa5; plan.frame_len()];
        let (owner, result) = plan.write_into(&mut bytes);
        result.unwrap();
        assert_eq!(bytes, expected.as_bytes());
        assert_eq!(owner.reads, before.0 + refs.len());
        assert_eq!(owner.checks, before.1 + 2);
        assert_eq!(owner.closed, before.2 + 1);
    }
}

#[test]
fn wrong_buffer_size_is_refused_before_reading_any_source() {
    let mut src = sources();
    let refs = serde_json::json!([source_ref(&src, MAIN)]).to_string();
    for longer in [false, true] {
        let plan = BatchOutput::Page
            .prepare(&mut src, "reg", "p", &hex([2; 32]), &refs)
            .unwrap();
        let mut dst = vec![0xa5; plan.frame_len() - 1 + 2 * usize::from(longer)];
        let (owner, result) = plan.write_into(&mut dst);
        assert_eq!(result, Err(Failure::Limit));
        assert_eq!(owner.reads, 0);
        assert!(dst.iter().all(|&b| b == 0xa5));
    }
    let bad = BatchOutput::Cli("short").prepare(&mut src, "reg", "p", &hex([2; 32]), &refs);
    assert!(matches!(bad, Err(Failure::InvalidQuery)));
    assert_eq!(src.reads, 0);
}

#[test]
fn no_partial_frame_survives_damage_cancellation_close_or_a_late_denial() {
    for (mut src, why, reads, closes) in [
        (
            Source {
                corrupt_path: Some(API.into()),
                ..sources()
            },
            Failure::InvalidSource,
            2,
            0,
        ),
        (
            Source {
                cancel: true,
                ..sources()
            },
            Failure::Cancelled,
            1,
            0,
        ),
        (
            Source {
                exit_error: true,
                ..sources()
            },
            Failure::Access,
            2,
            1,
        ),
        (
            Source {
                refuse: 2,
                ..sources()
            },
            Failure::Access,
            2,
            1,
        ),
    ] {
        let refs = serde_json::json!([source_ref(&src, MAIN), source_ref(&src, API)]).to_string();
        let plan = BatchOutput::Cli("00000000-0000-4000-8000-000000000001")
            .prepare(&mut src, "reg", "p", &hex([2; 32]), &refs)
            .unwrap();
        let mut bytes = vec![0xa5; plan.frame_len()];
        let (owner, result) = plan.write_into(&mut bytes);
        assert_eq!(result, Err(why));
        assert_eq!((owner.reads, owner.closed), (reads, closes));
        assert!(bytes.iter().all(|&b| b == 0));
    }
}
