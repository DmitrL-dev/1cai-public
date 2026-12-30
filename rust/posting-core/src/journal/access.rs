//! Local owner-managed grants. Every request reads the current policy under
//! the same directory lock that protects its snapshot or history publication.
use super::*;
use rentgen_posting_core::ledger::valid_code;
use std::os::unix::fs::PermissionsExt;

const NAME: &str = "access.json";
const SCHEMA: &str = "rentgen.expense.access/1";
const INVALID: &str = "INVALID_ACCESS";
const DAMAGED: &str = "CORRUPT_ACCESS";
const DENIED: &str = "ACCESS_DENIED";

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Read,
    Post,
    Print,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    uid: u32,
    role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    document: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    warehouse: String,
    members: Vec<Member>,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Summary {
    schema: String,
    warehouse: String,
    revision: u32,
    members: Vec<Member>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    access: T,
    sha256: String,
}

fn valid_members(members: &[Member]) -> bool {
    members.len() <= 64
        && members.iter().all(|m| {
            (1..=2_147_483_647).contains(&m.uid)
                && m.uid != 65_534
                && match m.role {
                    Role::Read | Role::Post => m.document.is_none(),
                    Role::Print => m.document.as_deref().is_some_and(valid_code),
                }
        })
        && members.windows(2).all(|pair| pair[0].uid < pair[1].uid)
}

fn parse(raw: &[u8]) -> Result<Input> {
    if raw.len() > MAX_OPERATION {
        return Err(INVALID);
    }
    // Typed decoding rejects duplicate fields. Comparing the JSON shape
    // also rejects positional arrays and explicit null for an omitted document.
    let mut input: Input = serde_json::from_slice(raw).map_err(|_| INVALID)?;
    let value: serde_json::Value = serde_json::from_slice(raw).map_err(|_| INVALID)?;
    if !valid_code(&input.warehouse) || serde_json::to_value(&input).map_err(|_| INVALID)? != value
    {
        return Err(INVALID);
    }
    input.members.sort_unstable_by_key(|m| m.uid);
    if !valid_members(&input.members) {
        return Err(INVALID);
    }
    Ok(input)
}

fn encode(access: &Summary) -> Result<Vec<u8>> {
    let canonical = serde_json::to_vec(access).map_err(|_| DAMAGED)?;
    let record = Record {
        access,
        sha256: digest(&canonical),
    };
    let mut bytes = serde_json::to_vec(&record).map_err(|_| DAMAGED)?;
    bytes.push(b'\n');
    if bytes.len() > MAX_OPERATION {
        return Err(DAMAGED);
    }
    Ok(bytes)
}

fn load(lock: &Locked, warehouse: &str) -> Result<Option<Summary>> {
    let path = pinned(&lock.dir).join(NAME);
    let meta = match fs::symlink_metadata(&path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(DAMAGED),
    };
    if !meta.is_file()
        || !owner_only(&meta)
        || meta.nlink() != 1
        || meta.len() > MAX_OPERATION as u64
    {
        return Err(DAMAGED);
    }
    let bytes = read_private(&path, DAMAGED, DAMAGED)?;
    if bytes.len() > MAX_OPERATION {
        return Err(DAMAGED);
    }
    let Record { access, .. }: Record<Summary> =
        serde_json::from_slice(&bytes).map_err(|_| DAMAGED)?;
    if access.schema != SCHEMA
        || access.warehouse != warehouse
        || !valid_code(&access.warehouse)
        || access.revision == 0
        || !valid_members(&access.members)
        || encode(&access)? != bytes
    {
        return Err(DAMAGED);
    }
    Ok(Some(access))
}

fn publish(lock: &Locked, previous: Option<&Summary>, next: &Summary) -> Result<()> {
    let bytes = encode(next)?;
    let root = pinned(&lock.dir);
    let (tmp, mut file) = temporary(&root, ".pending-access-")?;
    let result = (|| {
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .and_then(|_| file.write_all(&bytes))
            .and_then(|_| file.sync_all())
            .map_err(|_| STORAGE)?;
        if previous.is_some() && load(lock, &next.warehouse)?.as_ref() != previous {
            return Err(DAMAGED);
        }
        if !backup::staged_file(&tmp, &file) {
            return Err(STORAGE);
        }
        if previous.is_some() {
            fs::rename(&tmp, root.join(NAME)).map_err(|_| STORAGE)
        } else {
            let name = tmp.file_name().ok_or(STORAGE)?;
            publish_new(&lock.dir, name, OsStr::new(NAME)).map_err(|e| {
                if e == "ALREADY_EXISTS" {
                    DAMAGED
                } else {
                    e
                }
            })
        }
    })();
    if let Err(error) = result {
        if backup::staged_file(&tmp, &file) {
            let _ = fs::remove_file(tmp);
        }
        return Err(error);
    }
    lock.durable()
}

pub(super) fn replace(dir: &Path, expected: &OsStr, input: &[u8]) -> Result<Summary> {
    let raw = expected.to_str().ok_or(INVALID)?;
    let expected = raw
        .parse::<u32>()
        .ok()
        .filter(|n| n.to_string() == raw)
        .ok_or(INVALID)?;
    let input = parse(input)?;
    let lock = Locked::open(dir)?;
    let warehouse = lock.load()?.report()?.scenario.warehouse;
    if input.warehouse != warehouse {
        return Err("WAREHOUSE_MISMATCH");
    }
    let current = load(&lock, &warehouse)?;
    if current.as_ref().map_or(0, |policy| policy.revision) != expected {
        return Err("STALE_ACCESS");
    }
    let next = Summary {
        schema: SCHEMA.into(),
        warehouse,
        revision: expected.checked_add(1).ok_or(INVALID)?,
        members: input.members,
    };
    publish(&lock, current.as_ref(), &next)?;
    Ok(next)
}

pub(super) fn inspect(dir: &Path) -> Result<Summary> {
    let lock = Locked::open(dir)?;
    let warehouse = lock.load()?.report()?.scenario.warehouse;
    inspect_locked(&lock, &warehouse)
}

pub(super) fn inspect_locked(lock: &Locked, warehouse: &str) -> Result<Summary> {
    load(lock, warehouse)?.ok_or("NO_ACCESS_POLICY")
}

/// The caller supplies the warehouse from the history loaded under this lock
/// and the UID from the socket credentials. Never cache a successful check.
fn member(lock: &Locked, warehouse: &str, uid: u32) -> Result<Member> {
    let policy = load(lock, warehouse).map_err(|_| DENIED)?.ok_or(DENIED)?;
    policy
        .members
        .into_iter()
        .find(|m| m.uid == uid)
        .ok_or(DENIED)
}

/// Membership permits parsing a request. The operation needs its own check.
pub(super) fn authorize_member(lock: &Locked, warehouse: &str, uid: u32) -> Result<()> {
    member(lock, warehouse, uid).map(|_| ())
}

pub(super) fn authorize(lock: &Locked, warehouse: &str, uid: u32, write: bool) -> Result<()> {
    match member(lock, warehouse, uid)?.role {
        Role::Post => Ok(()),
        Role::Read if !write => Ok(()),
        _ => Err(DENIED),
    }
}

pub(super) fn authorize_print(
    lock: &Locked,
    warehouse: &str,
    uid: u32,
    document: &str,
) -> Result<()> {
    if !valid_code(document) {
        return Err(DENIED);
    }
    let grant = member(lock, warehouse, uid)?;
    match grant.role {
        Role::Read | Role::Post => Ok(()),
        Role::Print if grant.document.as_deref() == Some(document) => Ok(()),
        Role::Print => Err(DENIED),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::tests::Case;
    use serde_json::json;
    use std::os::unix::fs::symlink;
    use std::sync::Barrier;

    const WAREHOUSE: &str = "SKLAD-01";
    const GRANT: &[u8] = br#"{"warehouse":"SKLAD-01","members":[
        {"uid":20,"role":"post"},{"role":"read","uid":10}]}"#;
    const REVOKE: &[u8] = br#"{"warehouse":"SKLAD-01","members":[]}"#;

    #[test]
    fn replacing_grants_changes_only_access_and_revokes_the_next_request() {
        let case = Case::create();
        let dir = case.store();
        let history = dir.join("history.json");
        let before = fs::read(&history).unwrap();
        let inode = fs::metadata(&history).unwrap().ino();
        assert_eq!(inspect(&dir), Err("NO_ACCESS_POLICY"));
        {
            let lock = Locked::open(&dir).unwrap();
            assert_eq!(authorize(&lock, WAREHOUSE, 20, false), Err(DENIED));
            assert_eq!(authorize_member(&lock, WAREHOUSE, 20), Err(DENIED));
            assert_eq!(authorize_print(&lock, WAREHOUSE, 20, "RN-001"), Err(DENIED));
        }
        let policy = replace(&dir, OsStr::new("0"), GRANT).unwrap();
        let legacy = concat!(
            r#"{"schema":"rentgen.expense.access/1","warehouse":"SKLAD-01","revision":1,"#,
            r#""members":[{"uid":10,"role":"read"},{"uid":20,"role":"post"}]}"#
        );
        assert_eq!(
            fs::read_to_string(dir.join(NAME)).unwrap(),
            format!(
                "{{\"access\":{legacy},\"sha256\":\"{}\"}}\n",
                digest(legacy.as_bytes())
            )
        );
        assert_eq!(
            serde_json::to_value(&policy).unwrap(),
            json!({
                "schema":"rentgen.expense.access/1", "warehouse":"SKLAD-01", "revision":1,
                "members":[{"uid":10,"role":"read"},{"uid":20,"role":"post"}]
            })
        );
        assert_eq!(inspect(&dir), Ok(policy));
        let meta = fs::symlink_metadata(dir.join(NAME)).unwrap();
        assert!(meta.is_file() && meta.nlink() == 1 && owner_only(&meta));
        assert_eq!(meta.mode() & 0o777, 0o600);
        {
            let lock = Locked::open(&dir).unwrap();
            assert_eq!(authorize(&lock, WAREHOUSE, 10, false), Ok(()));
            assert_eq!(authorize(&lock, WAREHOUSE, 10, true), Err(DENIED));
            assert_eq!(authorize(&lock, WAREHOUSE, 20, false), Ok(()));
            assert_eq!(authorize(&lock, WAREHOUSE, 20, true), Ok(()));
            assert_eq!(authorize(&lock, "OTHER", 20, false), Err(DENIED));
            for uid in [0, 30, 65_534, u32::MAX] {
                assert_eq!(authorize(&lock, WAREHOUSE, uid, false), Err(DENIED));
            }
        }
        let revoked = replace(&dir, OsStr::new("1"), REVOKE).unwrap();
        assert_eq!(revoked.revision, 2);
        assert!(revoked.members.is_empty());
        assert_ne!(meta.ino(), fs::metadata(dir.join(NAME)).unwrap().ino());
        assert_eq!(replace(&dir, OsStr::new("0"), GRANT), Err("STALE_ACCESS"));
        assert_eq!(replace(&dir, OsStr::new("1"), GRANT), Err("STALE_ACCESS"));
        assert_eq!(inspect(&dir), Ok(revoked));
        let lock = Locked::open(&dir).unwrap();
        for uid in [10, 20] {
            for write in [false, true] {
                assert_eq!(authorize(&lock, WAREHOUSE, uid, write), Err(DENIED));
            }
        }
        assert_eq!(fs::metadata(&history).unwrap().ino(), inode);
        assert_eq!(fs::read(history).unwrap(), before);
    }

    #[test]
    fn print_grant_matches_one_document_without_granting_journal_access() {
        let case = Case::create();
        let dir = case.store();
        let grant = br#"{"warehouse":"SKLAD-01","members":[
            {"uid":30,"role":"print","document":"RN-001"},
            {"uid":10,"role":"read"},{"uid":20,"role":"post"}]}"#;
        replace(&dir, OsStr::new("0"), grant).unwrap();
        let policy = serde_json::to_value(inspect(&dir).unwrap()).unwrap();
        assert_eq!(
            policy["members"],
            json!([{"uid":10,"role":"read"},{"uid":20,"role":"post"},
                   {"uid":30,"role":"print","document":"RN-001"}])
        );
        {
            let lock = Locked::open(&dir).unwrap();
            for uid in [10, 20, 30] {
                assert_eq!(authorize_member(&lock, WAREHOUSE, uid), Ok(()));
                assert_eq!(authorize_print(&lock, WAREHOUSE, uid, "RN-001"), Ok(()));
                for bad in [
                    "",
                    "rn-001",
                    "RN-001 ",
                    "RN/001",
                    "123456789012345678901234567890123",
                ] {
                    assert_eq!(authorize_print(&lock, WAREHOUSE, uid, bad), Err(DENIED));
                }
            }
            for uid in [10, 20] {
                assert_eq!(authorize_print(&lock, WAREHOUSE, uid, "RN-002"), Ok(()));
            }
            for write in [false, true] {
                assert_eq!(authorize(&lock, WAREHOUSE, 30, write), Err(DENIED));
            }
            for other in ["RN-00", "RN-0010", "RN-002"] {
                assert_eq!(authorize_print(&lock, WAREHOUSE, 30, other), Err(DENIED));
            }
            for (warehouse, uid) in [("OTHER", 30), (WAREHOUSE, 0), (WAREHOUSE, 40)] {
                assert_eq!(authorize_member(&lock, warehouse, uid), Err(DENIED));
                assert_eq!(
                    authorize_print(&lock, warehouse, uid, "RN-001"),
                    Err(DENIED)
                );
            }
        }
        let moved = br#"{"warehouse":"SKLAD-01","members":[
            {"uid":30,"role":"print","document":"RN-002"}]}"#;
        replace(&dir, OsStr::new("1"), moved).unwrap();
        {
            let lock = Locked::open(&dir).unwrap();
            assert_eq!(authorize_print(&lock, WAREHOUSE, 30, "RN-001"), Err(DENIED));
            assert_eq!(authorize_print(&lock, WAREHOUSE, 30, "RN-002"), Ok(()));
        }
        replace(&dir, OsStr::new("2"), REVOKE).unwrap();
        let lock = Locked::open(&dir).unwrap();
        assert_eq!(authorize_member(&lock, WAREHOUSE, 30), Err(DENIED));
        assert_eq!(authorize_print(&lock, WAREHOUSE, 30, "RN-002"), Err(DENIED));
    }

    #[test]
    fn only_print_accepts_a_single_non_null_document() {
        let case = Case::create();
        let dir = case.store();
        let original = replace(&dir, OsStr::new("0"), GRANT).unwrap();
        for members in [
            r#"{"uid":1,"role":"read","document":null}"#,
            r#"{"uid":1,"role":"post","document":"RN-001"}"#,
            r#"{"uid":1,"role":"print"}"#,
            r#"{"uid":1,"role":"print","document":null}"#,
            r#"{"uid":1,"role":"print","document":""}"#,
            r#"{"uid":1,"role":"print","document":"rn-001"}"#,
            r#"{"uid":1,"role":"print","document":"123456789012345678901234567890123"}"#,
            r#"{"uid":1,"role":"print","document":["RN-001"]}"#,
            r#"{"uid":1,"role":"print","document":"RN-001","documents":[]}"#,
            r#"{"uid":1,"role":"print","document":"RN-001","document":"RN-001"}"#,
            r#"{"uid":1,"role":"print","role":"post","document":"RN-001"}"#,
            r#"{"uid":1,"role":"print","document":"RN-001"},{"uid":1,"role":"print","document":"RN-002"}"#,
            r#"{"uid":1,"role":"print","document":"RN-001"},{"uid":1,"role":"read"}"#,
            r#"[1,"print","RN-001"]"#,
        ] {
            let raw = format!(r#"{{"warehouse":"SKLAD-01","members":[{members}]}}"#);
            assert_eq!(
                replace(&dir, OsStr::new("1"), raw.as_bytes()),
                Err(INVALID),
                "{members}"
            );
        }
        assert_eq!(inspect(&dir), Ok(original));
    }

    #[test]
    fn one_writer_wins_each_expected_revision_including_initial_creation() {
        let case = Case::create();
        let dir = case.store();
        for expected in 0..2_u32 {
            let revision = expected.to_string();
            let start = Barrier::new(2);
            let submit = |input: &[u8]| {
                start.wait();
                replace(&dir, OsStr::new(&revision), input)
            };
            let results = std::thread::scope(|scope| {
                [GRANT, REVOKE]
                    .map(|input| scope.spawn(move || submit(input)))
                    .map(|worker| worker.join().unwrap())
            });
            let winner = inspect(&dir).unwrap();
            assert_eq!(winner.revision, expected + 1);
            let index = usize::from(winner.members.is_empty());
            assert_eq!(results[index], Ok(winner));
            assert_eq!(results[1 - index], Err("STALE_ACCESS"));
        }
    }

    #[test]
    fn invalid_input_never_initializes_a_policy() {
        let case = Case::create();
        let dir = case.store();
        let initial = OsStr::new("0");
        for expected in ["", "00", "+0", "-0", " 0", "0 ", "1.0", "4294967296"] {
            assert_eq!(replace(&dir, OsStr::new(expected), GRANT), Err(INVALID));
        }
        assert_eq!(replace(&dir, OsStr::new("1"), GRANT), Err("STALE_ACCESS"));
        let other = br#"{"warehouse":"OTHER","members":[]}"#;
        assert_eq!(replace(&dir, initial, other), Err("WAREHOUSE_MISMATCH"));
        for raw in [
            r#"["SKLAD-01",[]]"#,
            r#"{"warehouse":"SKLAD-01","members":[],"members":[]}"#,
            r#"{"warehouse":"SKLAD-01","members":[],"revision":1}"#,
            r#"{"warehouse":"SKLAD-01"}"#,
            r#"{"warehouse":"","members":[]}"#,
            r#"{"warehouse":"SKLAD-01","members":[[1,"read"]]}"#,
            r#"{"warehouse":"SKLAD-01","members":[{"uid":1,"uid":1,"role":"read"}]}"#,
            r#"{"warehouse":"SKLAD-01","members":[{"uid":1,"role":"read","post":true}]}"#,
            r#"{"warehouse":"SKLAD-01","members":[{"uid":1,"role":"admin"}]}"#,
            r#"{"warehouse":"SKLAD-01","members":[{"uid":1,"role":{"read":null}}]}"#,
            r#"{"warehouse":"SKLAD-01","members":[{"uid":1,"role":"post"},{"uid":1,"role":"read"}]}"#,
        ] {
            assert_eq!(
                replace(&dir, initial, raw.as_bytes()),
                Err(INVALID),
                "{raw}"
            );
        }
        for uid in [
            "0",
            "-1",
            "1.0",
            "65534",
            "2147483648",
            "4294967295",
            r#""42""#,
        ] {
            let raw =
                format!(r#"{{"warehouse":"SKLAD-01","members":[{{"uid":{uid},"role":"post"}}]}}"#);
            assert_eq!(
                replace(&dir, initial, raw.as_bytes()),
                Err(INVALID),
                "{uid}"
            );
        }
        let mut members: Vec<_> = (1..=64)
            .map(|uid| json!({"uid":uid,"role":"read"}))
            .collect();
        members.push(json!({"uid":2_147_483_647_u32,"role":"post"}));
        let input = |members: &[serde_json::Value]| {
            serde_json::to_vec(&json!({"warehouse":WAREHOUSE,"members":members})).unwrap()
        };
        assert_eq!(replace(&dir, initial, &input(&members)), Err(INVALID));
        members.remove(1);
        let mut bytes = input(&members);
        bytes.resize(MAX_OPERATION + 1, b' ');
        assert_eq!(replace(&dir, initial, &bytes), Err(INVALID));
        assert_eq!(inspect(&dir), Err("NO_ACCESS_POLICY"));
        bytes.pop();
        let accepted = replace(&dir, initial, &bytes).unwrap();
        assert_eq!(accepted.members.len(), 64);
        assert_eq!(accepted.members.last().unwrap().uid, 2_147_483_647);
    }

    fn rejects_damaged(dir: &Path) {
        assert_eq!(inspect(dir), Err(DAMAGED));
        for expected in ["0", "1"] {
            assert_eq!(replace(dir, OsStr::new(expected), REVOKE), Err(DAMAGED));
        }
        let lock = Locked::open(dir).unwrap();
        assert_eq!(authorize(&lock, WAREHOUSE, 20, false), Err(DENIED));
        assert_eq!(authorize(&lock, WAREHOUSE, 20, true), Err(DENIED));
        assert_eq!(authorize_member(&lock, WAREHOUSE, 20), Err(DENIED));
        assert_eq!(authorize_print(&lock, WAREHOUSE, 20, "RN-001"), Err(DENIED));
    }

    #[test]
    fn rejects_corruption_even_on_retry_and_valid_checksums_on_invalid_grants() {
        let case = Case::create();
        let dir = case.store();
        let path = dir.join(NAME);
        let mut policy = replace(&dir, OsStr::new("0"), GRANT).unwrap();
        let original = fs::read(&path).unwrap();
        let swapped_role = std::str::from_utf8(&original)
            .unwrap()
            .replace("read", "post");
        let mut damaged = vec![
            vec![],
            original[..original.len() - 1].to_vec(),
            swapped_role.into_bytes(),
            vec![b' '; MAX_OPERATION + 1],
        ];
        policy.members.swap(0, 1);
        damaged.push(encode(&policy).unwrap());
        policy.members.swap(0, 1);
        policy.members[0].uid = 0;
        damaged.push(encode(&policy).unwrap());
        policy.members[0].uid = 10;
        policy.members[0].document = Some("RN-001".into());
        damaged.push(encode(&policy).unwrap());
        policy.members[0].role = Role::Print;
        policy.members[0].document = Some("rn-001".into());
        damaged.push(encode(&policy).unwrap());
        policy.members[0].document = None;
        damaged.push(encode(&policy).unwrap());
        policy.members[0].role = Role::Read;
        policy.warehouse = "OTHER".into();
        damaged.push(encode(&policy).unwrap());
        policy.warehouse = WAREHOUSE.into();
        policy.revision = 0;
        damaged.push(encode(&policy).unwrap());
        policy.revision = 1;
        policy.schema = "rentgen.expense.access/2".into();
        damaged.push(encode(&policy).unwrap());
        policy.schema = SCHEMA.into();
        for bytes in damaged {
            fs::write(&path, &bytes).unwrap();
            rejects_damaged(&dir);
            assert_eq!(fs::read(&path).unwrap(), bytes);
        }
        policy.revision = u32::MAX;
        fs::write(&path, encode(&policy).unwrap()).unwrap();
        assert_eq!(
            replace(&dir, OsStr::new("4294967295"), REVOKE),
            Err(INVALID)
        );
        assert_eq!(inspect(&dir), Ok(policy));
    }

    #[test]
    fn refuses_shared_files_links_and_non_files_without_replacing_them() {
        let case = Case::create();
        let dir = case.store();
        let path = dir.join(NAME);
        let other = dir.join("other");
        replace(&dir, OsStr::new("0"), GRANT).unwrap();
        let bytes = fs::read(&path).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        rejects_damaged(&dir);
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
        fs::hard_link(&path, &other).unwrap();
        rejects_damaged(&dir);
        fs::remove_file(&path).unwrap();
        symlink(&other, &path).unwrap();
        rejects_damaged(&dir);
        assert_eq!(fs::read(&other).unwrap(), bytes);
        fs::remove_file(&other).unwrap();
        rejects_damaged(&dir);
        assert!(path.is_symlink());
        fs::remove_file(&path).unwrap();
        fs::create_dir(&path).unwrap();
        rejects_damaged(&dir);
        assert!(path.is_dir());
    }

    #[test]
    fn publication_preserves_an_unexpected_generation_even_with_the_same_revision() {
        let case = Case::create();
        let dir = case.store();
        let path = dir.join(NAME);
        let previous = replace(&dir, OsStr::new("0"), GRANT).unwrap();
        let mut next = inspect(&dir).unwrap();
        next.members.clear();
        let unexpected = encode(&next).unwrap();
        next.revision += 1;
        let lock = Locked::open(&dir).unwrap();
        fs::write(&path, &unexpected).unwrap();
        for expected in [None, Some(&previous)] {
            assert_eq!(publish(&lock, expected, &next), Err(DAMAGED));
            assert_eq!(fs::read(&path).unwrap(), unexpected);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }
}
