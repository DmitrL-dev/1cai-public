//! Local owner-managed grants. Every request reads the current policy under
//! the same directory lock that protects its snapshot or history publication.
use super::*;
use rentgen_posting_core::history::{valid_channel_uid, MAX_COMMANDS};
use rentgen_posting_core::ledger::{valid_code, valid_quantity_change};
use std::os::unix::fs::PermissionsExt;

pub(super) mod identities;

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
    Cancel,
    Quantity,
}

#[derive(Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Member {
    uid: u32,
    role: Role,
    #[serde(skip_serializing_if = "Option::is_none")]
    document: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    document_revision: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    line: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    new_milli: Option<i64>,
}

impl Member {
    fn matches_revision(&self, document: &str, revision: u32) -> bool {
        self.document.as_deref() == Some(document) && self.document_revision == Some(revision)
    }

    fn valid_target(&self) -> bool {
        let valid_document = match (&self.role, self.document.as_deref(), self.document_revision) {
            (Role::Read | Role::Post, None, None) => true,
            (Role::Print, Some(code), None) => valid_code(code),
            (Role::Cancel | Role::Quantity, Some(code), Some(n)) => {
                valid_code(code) && (1..=MAX_COMMANDS as u32).contains(&n)
            }
            _ => false,
        };
        valid_document
            && match (&self.role, self.line, self.new_milli) {
                (Role::Quantity, Some(line), Some(milli)) => valid_quantity_change(line, milli),
                (Role::Read | Role::Post | Role::Print | Role::Cancel, None, None) => true,
                _ => false,
            }
    }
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
    #[serde(skip_serializing_if = "Option::is_none")]
    identities: Option<identities::Identities>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record<T> {
    access: T,
    sha256: String,
}

fn valid_members(members: &[Member]) -> bool {
    members.len() <= 64
        && members
            .iter()
            .all(|m| valid_channel_uid(m.uid) && m.valid_target())
        && members.windows(2).all(|pair| pair[0].uid < pair[1].uid)
}

fn parse(raw: &[u8]) -> Result<Input> {
    if raw.len() > MAX_OPERATION {
        return Err(INVALID);
    }
    // Typed decoding rejects duplicate fields. Comparing the JSON shape
    // also rejects positional arrays and explicit null for omitted fields.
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

fn load(lock: &Locked, history: &History) -> Result<Option<Summary>> {
    let warehouse = history.initial.warehouse.as_str();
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
    if access.warehouse != warehouse
        || !valid_code(&access.warehouse)
        || access.revision == 0
        || !valid_members(&access.members)
        || encode(&access)? != bytes
    {
        return Err(DAMAGED);
    }
    match (&access.identities, access.schema.as_str()) {
        (None, SCHEMA) => {}
        (Some(mapping), identities::SCHEMA) => mapping.verify(history, &access.members)?,
        _ => return Err(DAMAGED),
    }
    Ok(Some(access))
}

fn publish(
    lock: &Locked,
    history: &History,
    previous: Option<&Summary>,
    next: &Summary,
) -> Result<()> {
    let bytes = encode(next)?;
    let root = pinned(&lock.dir);
    let (tmp, mut file) = temporary(&root, ".pending-access-")?;
    let result = (|| {
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .and_then(|_| file.write_all(&bytes))
            .and_then(|_| file.sync_all())
            .map_err(|_| STORAGE)?;
        if previous.is_some() && load(lock, history)?.as_ref() != previous {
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
    let history = lock.load()?;
    let report = history.report()?;
    let warehouse = report.scenario.warehouse;
    if input.warehouse != warehouse {
        return Err("WAREHOUSE_MISMATCH");
    }
    let current = load(&lock, &history)?;
    if current.as_ref().map_or(0, |policy| policy.revision) != expected {
        return Err("STALE_ACCESS");
    }
    // A restored journal can contain a completed cancellation or correction.
    // Its original posting must remain eligible for a retry after a repost.
    for grant in &input.members {
        if !matches!(grant.role, Role::Cancel | Role::Quantity) {
            continue;
        }
        let (_, post) = report
            .trace
            .steps
            .iter()
            .zip(&report.scenario.commands)
            .find(|(step, _)| {
                step.op == "post"
                    && step.status == "OK"
                    && step.posted
                    && grant.matches_revision(&step.document, step.revision)
            })
            .ok_or(INVALID)?;
        if grant.role == Role::Quantity {
            // SKU codes can repeat. Resolve the one-based position in the
            // posted command, before any grouping or sorting for reports.
            let line = grant.line.and_then(|n| n.checked_sub(1)).ok_or(INVALID)?;
            let original = post.lines.get(line).ok_or(INVALID)?;
            if original.milli == grant.new_milli.ok_or(INVALID)? {
                return Err(INVALID);
            }
        }
    }
    let identities = current.as_ref().and_then(|s| s.identities.clone());
    if identities
        .as_ref()
        .is_some_and(|map| !map.includes(&input.members))
    {
        return Err(INVALID);
    }
    let next = Summary {
        schema: if identities.is_some() {
            identities::SCHEMA
        } else {
            SCHEMA
        }
        .into(),
        warehouse,
        revision: expected.checked_add(1).ok_or(INVALID)?,
        members: input.members,
        identities,
    };
    publish(&lock, &history, current.as_ref(), &next)?;
    Ok(next)
}

pub(super) fn inspect(dir: &Path) -> Result<Summary> {
    let lock = Locked::open(dir)?;
    let history = lock.load()?;
    history.report()?;
    inspect_locked(&lock, &history)
}

pub(super) fn inspect_locked(lock: &Locked, history: &History) -> Result<Summary> {
    load(lock, history)?.ok_or("NO_ACCESS_POLICY")
}

/// One request, one directory lock and one policy snapshot. Only the kernel
/// UID selects a grant. history_uid is used for request IDs, never permissions.
pub(super) struct Peer {
    grant: Member,
    pub(super) history_uid: u32,
}
pub(super) fn resolve(lock: &Locked, history: &History, uid: u32) -> Result<Peer> {
    let policy = load(lock, history).map_err(|_| DENIED)?.ok_or(DENIED)?;
    let grant = policy
        .members
        .into_iter()
        .find(|m| m.uid == uid)
        .ok_or(DENIED)?;
    let history_uid = match policy.identities {
        Some(bindings) => bindings.resolve(uid).ok_or(DENIED)?,
        None => uid,
    };
    Ok(Peer { grant, history_uid })
}

impl Peer {
    pub(super) fn authorize(&self, write: bool) -> Result<()> {
        match self.grant.role {
            Role::Post => Ok(()),
            Role::Read if !write => Ok(()),
            _ => Err(DENIED),
        }
    }
    pub(super) fn authorize_print(&self, document: &str) -> Result<()> {
        if !valid_code(document) {
            return Err(DENIED);
        }
        let grant = &self.grant;
        match grant.role {
            Role::Read | Role::Post => Ok(()),
            Role::Print if grant.document.as_deref() == Some(document) => Ok(()),
            Role::Print | Role::Cancel | Role::Quantity => Err(DENIED),
        }
    }
    pub(super) fn authorize_cancel(&self, document: &str, expected_revision: u32) -> Result<()> {
        let grant = &self.grant;
        if grant.role == Role::Cancel && grant.matches_revision(document, expected_revision) {
            Ok(())
        } else {
            Err(DENIED)
        }
    }
    pub(super) fn authorize_quantity(
        &self,
        document: &str,
        revision: u32,
        line: usize,
        new_milli: i64,
    ) -> Result<()> {
        let grant = &self.grant;
        if grant.role == Role::Quantity
            && grant.matches_revision(document, revision)
            && grant.line == Some(line)
            && grant.new_milli == Some(new_milli)
        {
            Ok(())
        } else {
            Err(DENIED)
        }
    }
}

// Exercise mismatched warehouse snapshots as well as the actual one.
#[cfg(test)]
fn as_peer(lock: &Locked, warehouse: &str, uid: u32) -> Result<Peer> {
    let mut snapshot = lock.load()?;
    snapshot.initial.warehouse = warehouse.into();
    resolve(lock, &snapshot, uid)
}

#[cfg(test)]
mod quantity_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::journal::tests::Case;
    use serde_json::json;
    use std::os::unix::fs::symlink;
    use std::sync::Barrier;

    pub(super) const WAREHOUSE: &str = "SKLAD-01";
    const GRANT: &[u8] = br#"{"warehouse":"SKLAD-01","members":[
        {"uid":20,"role":"post"},{"role":"read","uid":10}]}"#;
    pub(super) const REVOKE: &[u8] = br#"{"warehouse":"SKLAD-01","members":[]}"#;
    const CANCEL: &[u8] = br#"{"warehouse":"SKLAD-01","members":[
        {"uid":40,"role":"cancel","document":"RN-001","document_revision":1},
        {"uid":30,"role":"print","document":"RN-001"},
        {"uid":10,"role":"read"},{"uid":20,"role":"post"}]}"#;

    pub(super) fn assert_record(dir: &Path, canonical: &str) {
        assert_eq!(
            fs::read_to_string(dir.join(NAME)).unwrap(),
            format!(
                "{{\"access\":{canonical},\"sha256\":\"{}\"}}\n",
                digest(canonical.as_bytes())
            )
        );
    }

    pub(super) fn append_steps(dir: &Path, count: usize) {
        let scenario: rentgen_posting_core::model::Scenario =
            serde_json::from_str(include_str!("../../fixtures/expense.json")).unwrap();
        for (i, command) in scenario.commands.into_iter().take(count).enumerate() {
            let operation = Operation {
                warehouse: scenario.warehouse.clone(),
                request_id: format!("STEP-{}", i + 1),
                command,
            };
            apply(dir, operation).unwrap();
        }
    }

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
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize(false)),
                Err(DENIED)
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 20).map(|p| p.history_uid),
                Err(DENIED)
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize_print("RN-001")),
                Err(DENIED)
            );
        }
        let policy = replace(&dir, OsStr::new("0"), GRANT).unwrap();
        let legacy = concat!(
            r#"{"schema":"rentgen.expense.access/1","warehouse":"SKLAD-01","revision":1,"#,
            r#""members":[{"uid":10,"role":"read"},{"uid":20,"role":"post"}]}"#
        );
        assert_record(&dir, legacy);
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
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 10).and_then(|p| p.authorize(false)),
                Ok(())
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 10).and_then(|p| p.authorize(true)),
                Err(DENIED)
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize(false)),
                Ok(())
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize(true)),
                Ok(())
            );
            assert_eq!(
                as_peer(&lock, "OTHER", 20).and_then(|p| p.authorize(false)),
                Err(DENIED)
            );
            for uid in [0, 30, 65_534, u32::MAX] {
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, uid).and_then(|p| p.authorize(false)),
                    Err(DENIED)
                );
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
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, uid).and_then(|p| p.authorize(write)),
                    Err(DENIED)
                );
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
        assert_record(
            &dir,
            concat!(
                r#"{"schema":"rentgen.expense.access/1","warehouse":"SKLAD-01","revision":1,"#,
                r#""members":[{"uid":10,"role":"read"},{"uid":20,"role":"post"},"#,
                r#"{"uid":30,"role":"print","document":"RN-001"}]}"#
            ),
        );
        let policy = serde_json::to_value(inspect(&dir).unwrap()).unwrap();
        assert_eq!(
            policy["members"],
            json!([{"uid":10,"role":"read"},{"uid":20,"role":"post"},
                   {"uid":30,"role":"print","document":"RN-001"}])
        );
        {
            let lock = Locked::open(&dir).unwrap();
            for uid in [10, 20, 30] {
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, uid).map(|p| p.history_uid),
                    Ok(uid)
                );
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, uid).and_then(|p| p.authorize_print("RN-001")),
                    Ok(())
                );
                for bad in [
                    "",
                    "rn-001",
                    "RN-001 ",
                    "RN/001",
                    "123456789012345678901234567890123",
                ] {
                    assert_eq!(
                        as_peer(&lock, WAREHOUSE, uid).and_then(|p| p.authorize_print(bad)),
                        Err(DENIED)
                    );
                }
            }
            for uid in [10, 20] {
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, uid).and_then(|p| p.authorize_print("RN-002")),
                    Ok(())
                );
            }
            for write in [false, true] {
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, 30).and_then(|p| p.authorize(write)),
                    Err(DENIED)
                );
            }
            for other in ["RN-00", "RN-0010", "RN-002"] {
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, 30).and_then(|p| p.authorize_print(other)),
                    Err(DENIED)
                );
            }
            for (warehouse, uid) in [("OTHER", 30), (WAREHOUSE, 0), (WAREHOUSE, 40)] {
                assert_eq!(
                    as_peer(&lock, warehouse, uid).map(|p| p.history_uid),
                    Err(DENIED)
                );
                assert_eq!(
                    as_peer(&lock, warehouse, uid).and_then(|p| p.authorize_print("RN-001")),
                    Err(DENIED)
                );
            }
        }
        let moved = br#"{"warehouse":"SKLAD-01","members":[
            {"uid":30,"role":"print","document":"RN-002"}]}"#;
        replace(&dir, OsStr::new("1"), moved).unwrap();
        {
            let lock = Locked::open(&dir).unwrap();
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 30).and_then(|p| p.authorize_print("RN-001")),
                Err(DENIED)
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 30).and_then(|p| p.authorize_print("RN-002")),
                Ok(())
            );
        }
        replace(&dir, OsStr::new("2"), REVOKE).unwrap();
        let lock = Locked::open(&dir).unwrap();
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 30).map(|p| p.history_uid),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 30).and_then(|p| p.authorize_print("RN-002")),
            Err(DENIED)
        );
    }

    #[test]
    fn cancellation_requires_an_exact_grant_and_confers_no_other_access() {
        let case = Case::create();
        let dir = case.store();
        append_steps(&dir, 7);
        let policy = replace(&dir, OsStr::new("0"), CANCEL).unwrap();
        assert_eq!(inspect(&dir), Ok(policy));
        assert_record(
            &dir,
            concat!(
                r#"{"schema":"rentgen.expense.access/1","warehouse":"SKLAD-01","revision":1,"#,
                r#""members":[{"uid":10,"role":"read"},{"uid":20,"role":"post"},"#,
                r#"{"uid":30,"role":"print","document":"RN-001"},"#,
                r#"{"uid":40,"role":"cancel","document":"RN-001","document_revision":1}]}"#
            ),
        );
        {
            let lock = Locked::open(&dir).unwrap();
            let cancel = |uid, code, revision| {
                as_peer(&lock, WAREHOUSE, uid).and_then(|p| p.authorize_cancel(code, revision))
            };
            assert_eq!(as_peer(&lock, WAREHOUSE, 40).map(|p| p.history_uid), Ok(40));
            assert_eq!(cancel(40, "RN-001", 1), Ok(()));
            for uid in [0, 10, 20, 30, 41, 65_534] {
                assert_eq!(cancel(uid, "RN-001", 1), Err(DENIED));
            }
            for code in ["RN-002", "RN-0010", "rn-001", ""] {
                assert_eq!(cancel(40, code, 1), Err(DENIED));
            }
            for revision in [0, 2, 3, u32::MAX] {
                assert_eq!(cancel(40, "RN-001", revision), Err(DENIED));
            }
            assert_eq!(
                as_peer(&lock, "OTHER", 40).and_then(|p| p.authorize_cancel("RN-001", 1)),
                Err(DENIED)
            );
            assert_eq!(
                as_peer(&lock, WAREHOUSE, 40).and_then(|p| p.authorize_print("RN-001")),
                Err(DENIED)
            );
            for write in [false, true] {
                assert_eq!(
                    as_peer(&lock, WAREHOUSE, 40).and_then(|p| p.authorize(write)),
                    Err(DENIED)
                );
            }
        }
        replace(&dir, OsStr::new("1"), REVOKE).unwrap();
        let lock = Locked::open(&dir).unwrap();
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 40).and_then(|p| p.authorize_cancel("RN-001", 1)),
            Err(DENIED)
        );
    }

    #[test]
    fn one_unposted_target_prevents_the_entire_policy_replacement() {
        let case = Case::create();
        let dir = case.store();
        assert_eq!(replace(&dir, OsStr::new("0"), CANCEL), Err(INVALID));
        assert_eq!(inspect(&dir), Err("NO_ACCESS_POLICY"));
        // Step 8 cancelled RN-001. Revision 2 is the cancellation itself,
        // revision 3 is still in the future. RN-002 has only revision 1.
        append_steps(&dir, 8);
        let original = replace(&dir, OsStr::new("0"), CANCEL).unwrap();
        let file_state = |name: &str| {
            let path = dir.join(name);
            (fs::metadata(&path).unwrap().ino(), fs::read(path).unwrap())
        };
        let policy = file_state(NAME);
        let history = file_state("history.json");
        for (document, revision) in [("RN-001", 2), ("RN-001", 3), ("RN-002", 2), ("NONE", 1)] {
            let raw = serde_json::to_vec(&json!({"warehouse":WAREHOUSE,"members":[
                {"uid":40,"role":"cancel","document":"RN-002","document_revision":1},
                {"uid":41,"role":"cancel","document":document,"document_revision":revision}
            ]}))
            .unwrap();
            assert_eq!(replace(&dir, OsStr::new("1"), &raw), Err(INVALID));
            assert_eq!(file_state(NAME), policy);
            assert_eq!(file_state("history.json"), history);
            assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        }
        assert_eq!(inspect(&dir), Ok(original));
    }

    #[test]
    fn restored_posting_can_be_granted_for_retry_even_after_reposting() {
        let case = Case::create();
        let dir = case.store();
        append_steps(&dir, 9);
        let file = dir.with_file_name("copy.json");
        let restored = dir.with_file_name("restored");
        backup::create(&dir, &file).unwrap();
        let pin = digest(&fs::read(&file).unwrap());
        backup::restore(&restored, &file, OsStr::new(&pin)).unwrap();
        assert_eq!(inspect(&restored), Err("NO_ACCESS_POLICY"));
        let grants = br#"{"warehouse":"SKLAD-01","members":[
            {"uid":40,"role":"cancel","document":"RN-001","document_revision":1},
            {"uid":41,"role":"cancel","document":"RN-001","document_revision":3}]}"#;
        replace(&restored, OsStr::new("0"), grants).unwrap();
        let lock = Locked::open(&restored).unwrap();
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 40).and_then(|p| p.authorize_cancel("RN-001", 1)),
            Ok(())
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 40).and_then(|p| p.authorize_cancel("RN-001", 3)),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 41).and_then(|p| p.authorize_cancel("RN-001", 3)),
            Ok(())
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 41).and_then(|p| p.authorize_cancel("RN-001", 1)),
            Err(DENIED)
        );
    }

    #[test]
    fn member_fields_are_required_or_forbidden_by_role() {
        let case = Case::create();
        let dir = case.store();
        let original = replace(&dir, OsStr::new("0"), GRANT).unwrap();
        for members in [
            r#"{"uid":1,"role":"read","document":null}"#,
            r#"{"uid":1,"role":"post","document":"RN-001"}"#,
            r#"{"uid":1,"role":"read","document_revision":null}"#,
            r#"{"uid":1,"role":"read","document_revision":1}"#,
            r#"{"uid":1,"role":"post","document_revision":null}"#,
            r#"{"uid":1,"role":"post","document_revision":1}"#,
            r#"{"uid":1,"role":"print","document":"RN-001","document_revision":null}"#,
            r#"{"uid":1,"role":"print","document":"RN-001","document_revision":1}"#,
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
            r#"{"uid":1,"role":"cancel","document_revision":1}"#,
            r#"{"uid":1,"role":"cancel","document":null,"document_revision":1}"#,
            r#"{"uid":1,"role":"cancel","document":"rn-001","document_revision":1}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001"}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":null}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":0}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":-1}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":1.0}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":"1"}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":4294967296}"#,
            r#"{"uid":1,"role":"cancel","document":"RN-001","document_revision":1,"document_revision":1}"#,
            r#"[1,"cancel","RN-001",1]"#,
        ] {
            let raw = format!(r#"{{"warehouse":"SKLAD-01","members":[{members}]}}"#);
            assert!(matches!(parse(raw.as_bytes()), Err(INVALID)), "{members}");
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
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize(false)),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize(true)),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 20).map(|p| p.history_uid),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize_print("RN-001")),
            Err(DENIED)
        );
        assert_eq!(
            as_peer(&lock, WAREHOUSE, 20).and_then(|p| p.authorize_cancel("RN-001", 1)),
            Err(DENIED)
        );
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
        policy.members[0].role = Role::Cancel;
        damaged.push(encode(&policy).unwrap());
        policy.members[0].document_revision = Some(0);
        damaged.push(encode(&policy).unwrap());
        policy.members[0].role = Role::Print;
        policy.members[0].document_revision = Some(1);
        damaged.push(encode(&policy).unwrap());
        policy.members[0].document_revision = None;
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
            assert_eq!(
                publish(&lock, &lock.load().unwrap(), expected, &next),
                Err(DAMAGED)
            );
            assert_eq!(fs::read(&path).unwrap(), unexpected);
        }
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
    }
}
