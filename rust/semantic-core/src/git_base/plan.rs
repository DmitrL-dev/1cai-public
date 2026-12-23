//! Dry-run over three complete admitted inventories. Never read a working copy.
//! Keep content digests and Git modes, release each snapshot before opening the next.
use super::{tree::MISMATCH, INVALID};
pub(super) use files::COLLISION;
use rentgen_workbench_runtime::{
    git_binding::files::{self, Action, PAGE, PATHS},
    semantic::hex,
};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) const CURSOR: &str = "GIT_PLAN_CURSOR_INVALID";
pub(super) const LIMIT: &str = "GIT_PLAN_LIMIT";
const NAME_BYTES: usize = 64 * 1024 * 1024;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    sha256: [u8; 32],
    size_bytes: u64,
    executable: bool,
}
type Sides = [Option<Stamp>; 3];

impl Stamp {
    fn describe(self) -> Value {
        json!({"sha256":hex(self.sha256),
            "size_bytes":self.size_bytes,"mode":if self.executable {"100755"} else {"100644"}})
    }
}

#[derive(Default)]
pub(super) struct Inventory {
    paths: BTreeMap<String, Sides>,
    bytes: usize,
}

impl Inventory {
    pub(super) fn record(
        &mut self,
        slot: usize,
        path: &str,
        executable: bool,
        raw: &[u8],
    ) -> Result<()> {
        let side = match slot {
            1 => 0, // base
            3 => 1, // current
            2 => 2, // upstream head
            _ => return Err(INVALID),
        };
        let data = if let Some(row) = self.paths.get_mut(path) {
            row
        } else {
            self.bytes = self.bytes.checked_add(path.len()).ok_or(LIMIT)?;
            if self.paths.len() >= PATHS || self.bytes > NAME_BYTES {
                return Err(LIMIT);
            }
            self.paths.entry(path.to_owned()).or_default()
        };
        if data[side].is_some() {
            return Err(MISMATCH);
        }
        data[side] = Some(Stamp {
            sha256: Sha256::digest(raw).into(),
            size_bytes: raw.len() as u64,
            executable,
        });
        Ok(())
    }

    fn check_paths(&self) -> Result<()> {
        files::check_paths(self.paths.keys().map(String::as_str))
    }

    #[cfg(test)]
    fn page(self, evidence: &Value, cursor: Option<&str>) -> Result<Value> {
        self.page_with_moves(evidence, cursor, &[]).map(|v| v.0)
    }
    pub(super) fn page_with_moves(
        self,
        evidence: &Value,
        cursor: Option<&str>,
        related: &[String],
    ) -> Result<(Value, Vec<Value>)> {
        if related.len() > 2 {
            return Err(INVALID);
        }
        let mut witnesses = Vec::new();
        self.check_paths()?;
        let mut digest = Sha256::new()
            .chain_update(b"retained-git-plan-v3\0")
            .chain_update(evidence.to_string().as_bytes());
        let mut counts = [0usize; 5];
        for (path, sides) in &self.paths {
            let action = Action::decide(sides);
            counts[action as usize] += 1;
            digest.update((path.len() as u64).to_be_bytes());
            digest.update(path);
            for side in sides {
                if let Some(stamp) = side {
                    digest.update([1, u8::from(stamp.executable)]);
                    digest.update(stamp.size_bytes.to_be_bytes());
                    digest.update(stamp.sha256);
                } else {
                    digest.update([0]);
                }
            }
        }
        let inventory_id = format!("{:x}", digest.finalize());
        let changed = self.paths.len() - counts[Action::Unchanged as usize];
        let mut offset = 0_usize;
        if let Some(token) = cursor {
            let (_, start) = token.split_once(':').ok_or(CURSOR)?;
            offset = start.parse::<usize>().map_err(|_| CURSOR)?;
            if offset == 0 || offset >= changed || !offset.is_multiple_of(PAGE) {
                return Err(CURSOR);
            }
        }
        let mut totals = json!({});
        for action in Action::ALL {
            totals[action.name()] = json!(counts[action as usize]);
        }
        let conflicted = counts[Action::Conflict as usize] != 0;
        let mut page_hashes = Vec::with_capacity(changed.div_ceil(PAGE));
        let mut rows = Vec::with_capacity(PAGE);
        let mut items = Vec::new();
        let mut emitted = 0;
        for (path, sides) in &self.paths {
            let action = Action::decide(sides);
            if action == Action::Unchanged {
                continue;
            }
            let [base, current, upstream] = sides;
            rows.push(
                json!({"path":path,"action":action.name(),"base":base.map(Stamp::describe),
                "current":current.map(Stamp::describe),"upstream":upstream.map(Stamp::describe)}),
            );
            emitted += 1;
            if rows.len() == PAGE || emitted == changed {
                page_hashes.push(files::page_hash(&rows));
                if emitted - rows.len() == offset {
                    std::mem::swap(&mut items, &mut rows);
                } else if !related.is_empty()
                    && rows
                        .iter()
                        .any(|row| related.iter().any(|path| row["path"] == *path))
                {
                    witnesses.push(json!({"offset":emitted-rows.len(),"items":rows}));
                }
                rows.clear();
            }
        }
        let id = files::identifier(evidence, &inventory_id, &totals, &page_hashes);
        if cursor.is_some_and(|token| token != format!("{id}:{offset}")) {
            return Err(CURSOR);
        }
        let next = offset + items.len();
        Ok((
            json!({"plan_id":id,"inventory_id":inventory_id,"page_hashes":page_hashes,
            "total_paths":self.paths.len(),"changed_paths":changed,
            "status":if conflicted {"conflict"} else {"review"},"counts":totals,
            "items":items,"offset":offset,"next_cursor":(next<changed).then(||format!("{id}:{next}"))}),
            witnesses,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bytes_deletions_additions_and_mode_changes_use_the_same_rules() {
        let stamp = Stamp {
            sha256: [1; 32],
            size_bytes: 0,
            executable: false,
        };
        let executable = Stamp {
            executable: true,
            ..stamp
        };
        let content = Stamp {
            sha256: [2; 32],
            ..stamp
        };
        let cases = [None, Some(stamp), Some(executable), Some(content)];
        let mut counts = [0usize; 5];
        for base in cases {
            for current in cases {
                for upstream in cases {
                    let action = Action::decide(&[base, current, upstream]);
                    counts[action as usize] += 1;
                    match action {
                        Action::Unchanged => assert!(base == current && current == upstream),
                        Action::SameChange => assert!(base != current && current == upstream),
                        Action::KeepCurrent => assert!(base != current && base == upstream),
                        Action::TakeUpstream => assert!(base == current && base != upstream),
                        Action::Conflict => {
                            assert!(base != current && base != upstream && current != upstream)
                        }
                    }
                }
            }
        }
        assert_eq!(counts, [4, 12, 12, 12, 24]);
    }

    #[test]
    fn directory_aliases_are_checked_across_sides_at_every_depth() {
        for (x, y) in [
            ("Общее/а.bsl", "ОБЩЕЕ/b.bsl"),
            ("ß/A/b", "SS/A/c"),
            ("dir/é/x", "dir/e\u{301}/y"),
            ("a", "A/child"),
            ("a/b", "A/B"),
            ("src/abc/d/e", "src/ABC/d/f"),
        ] {
            let mut plan = Inventory::default();
            for (slot, path) in [(1, x), (2, "a.txt"), (3, y)] {
                plan.record(slot, path, false, b"").unwrap();
            }
            assert_eq!(plan.check_paths(), Err(COLLISION), "{x} {y}");
        }
        let mut plan = Inventory::default();
        for path in ["src/a/b", "src/a/c", "src/abc", "src/a.txt", "srC.doc"] {
            plan.record(1, path, false, b"").unwrap();
        }
        assert!(plan.check_paths().is_ok());
    }

    #[test]
    fn a_plan_page_retains_global_conflicts_and_rejects_swapped_or_stale_pages() {
        let input = json!({"project_id":"p","head":{"revision":1}});
        let build = |different| {
            let mut plan = Inventory::default();
            for i in (0..PAGE).rev() {
                plan.record(2, &format!("added/{i:03}"), false, b"added")
                    .unwrap();
            }
            for slot in [1, 2, 3] {
                plan.record(
                    slot,
                    "unchanged",
                    false,
                    if different { b"after" } else { b"before" },
                )
                .unwrap();
            }
            plan.record(3, "z", false, b"mine").unwrap();
            plan.record(2, "z", false, b"upstream").unwrap();
            plan
        };
        let page = build(false).page(&input, None).unwrap();
        let cursor = page["next_cursor"].as_str();
        assert!(cursor.is_some());
        assert_eq!(page["status"], "conflict");
        assert_eq!(page["counts"]["conflict"], 1);
        assert_eq!(page["items"].as_array().unwrap().len(), PAGE);
        assert!(page["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|r| r["action"] == "take_upstream"));
        let last = build(false).page(&input, cursor).unwrap();
        assert_eq!(last["plan_id"], page["plan_id"]);
        assert_eq!(last["offset"], PAGE);
        assert_eq!(last["items"][0]["action"], "conflict");
        assert!(last["next_cursor"].is_null());
        assert_eq!(build(true).page(&input, cursor), Err(CURSOR));
        assert_eq!(
            build(false).page(&json!({"head":{"revision":2}}), cursor),
            Err(CURSOR)
        );
        for offset in ["+128", "00128", "1", "0", "256", "-1"] {
            let key = format!("{}:{offset}", page["plan_id"].as_str().unwrap());
            assert_eq!(build(false).page(&input, Some(&key)), Err(CURSOR));
        }
    }

    #[test]
    fn limits_apply_to_new_paths_only_and_duplicate_rows_never_overwrite() {
        let mut plan = Inventory::default();
        plan.record(3, "one", false, b"old").unwrap();
        assert_eq!(plan.record(3, "one", true, b"new"), Err(MISMATCH));
        plan.bytes = NAME_BYTES;
        assert!(plan.record(2, "one", false, b"old").is_ok());
        assert_eq!(plan.record(1, "two", false, b""), Err(LIMIT));
        assert_eq!(plan.record(4, "one", false, b""), Err(INVALID));
    }
}
