//! Replay one recorded invocation. Two consecutive events can share a line.
use super::condition::Rule;
use rentgen_posting_core::bsl::{self, DebugEvent, DebugReport};
use rentgen_posting_core::history::MAX_COMMANDS;
use std::collections::{BTreeMap, BTreeSet};

const INVALID: &str = "DAP_INVALID_TRACE";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum Stop {
    Entry,
    Step,
    Breakpoint(usize),
    End,
}

#[derive(Debug)]
pub(super) struct Cursor {
    report: DebugReport,
    visited: BTreeSet<usize>,
    breakpoints: BTreeMap<usize, Rule>,
    position: Option<usize>,
    // Zero before start. Returning to the same event still invalidates old handles.
    epoch: usize,
}

fn validate(report: &DebugReport) -> Result<BTreeSet<usize>, &'static str> {
    let source = bsl::embedded_source().map_err(|_| INVALID)?;
    if !(1..=MAX_COMMANDS).contains(&report.step)
        || report.source.first_line != source.first_line
        || report.source.sha256 != source.sha256
        || report.source.text != source.text
        || report.events.last().map(|event| event.line) != Some(report.decision)
    {
        return Err(INVALID);
    }

    // Bind both frames to the bundled functions without hard-coding line numbers.
    let mut lines = source
        .text
        .lines()
        .enumerate()
        .map(|(index, text)| (source.first_line + index, text.trim()))
        .filter(|(_, text)| !text.is_empty() && !text.starts_with("//"));
    let (caller, _) = lines
        .find(|(_, text)| text.contains("= ПрименитьКоманду("))
        .ok_or(INVALID)?;
    lines
        .find(|(_, text)| text.starts_with("Функция ПрименитьКоманду("))
        .ok_or(INVALID)?;
    let body: BTreeMap<_, _> = lines
        .take_while(|(_, text)| *text != "КонецФункции")
        .filter(|(_, text)| !text.starts_with("Конец") && *text != "Иначе")
        .collect();
    if body.keys().next().copied() != report.events.first().map(|event| event.line) {
        return Err(INVALID);
    }

    let mut visited = BTreeSet::new();
    for (index, event) in report.events.iter().enumerate() {
        let [active, suspended] = &event.stack;
        let statement = body.get(&event.line).ok_or(INVALID)?;
        if active.function != "ПрименитьКоманду"
            || active.line != event.line
            || suspended.function != "РассчитатьШаги"
            || suspended.line != caller
            || statement.starts_with("Возврат ") != (index + 1 == report.events.len())
            || event.locals.values().any(|value| {
                !(value.is_null() || value.is_boolean() || value.is_i64() || value.is_string())
            })
        {
            return Err(INVALID);
        }
        visited.insert(event.line);
    }
    Ok(visited)
}

impl Cursor {
    pub(super) fn new(report: DebugReport) -> Result<Self, &'static str> {
        Ok(Self {
            visited: validate(&report)?,
            report,
            breakpoints: BTreeMap::new(),
            position: None,
            epoch: 0,
        })
    }

    pub(super) fn report(&self) -> &DebugReport {
        &self.report
    }

    pub(super) fn executable(&self, line: usize) -> bool {
        self.visited.contains(&line)
    }

    pub(super) fn replace_breakpoints(&mut self, mut points: BTreeMap<usize, Rule>) {
        points.retain(|line, _| self.executable(*line));
        self.breakpoints = points;
    }

    fn hit(&self, index: usize) -> bool {
        self.breakpoints
            .get(&self.report.events[index].line)
            .is_some_and(|rule| rule.hit(index))
    }

    pub(super) fn current(&self) -> Option<&DebugEvent> {
        self.position.map(|index| &self.report.events[index])
    }

    pub(super) fn epoch(&self) -> usize {
        self.epoch
    }

    pub(super) fn start(&mut self, stop_on_entry: bool) -> Result<Stop, &'static str> {
        if self.epoch != 0 {
            return Err("DAP_ALREADY_STARTED");
        }
        let target = if stop_on_entry {
            Some(0)
        } else {
            self.find_breakpoint(0..self.report.events.len())
        };
        self.stop_at(target, stop_on_entry)
    }

    pub(super) fn resume(&mut self, command: &str) -> Result<Stop, &'static str> {
        let index = self.position.ok_or("DAP_NOT_STOPPED")?;
        let len = self.report.events.len();
        let target = match command {
            "continue" => self.find_breakpoint(index + 1..len),
            "next" | "stepIn" => (index + 1 < len).then_some(index + 1),
            "stepOut" => None,
            "stepBack" => Some(index.saturating_sub(1)),
            "reverseContinue" => self.find_breakpoint((0..index).rev()).or(Some(0)),
            _ => return Err("DAP_UNSUPPORTED"),
        };
        self.stop_at(target, index == 0 && target == Some(0))
    }

    fn find_breakpoint(&self, mut indices: impl Iterator<Item = usize>) -> Option<usize> {
        indices.find(|&index| self.hit(index))
    }

    fn stop_at(&mut self, target: Option<usize>, force_entry: bool) -> Result<Stop, &'static str> {
        self.epoch = self.epoch.checked_add(1).ok_or("DAP_LIMIT")?;
        self.position = target;
        Ok(match self.current() {
            None => Stop::End,
            Some(_) if force_entry => Stop::Entry,
            Some(event) if target.is_some_and(|index| self.hit(index)) => {
                Stop::Breakpoint(event.line)
            }
            Some(_) if target == Some(0) => Stop::Entry,
            Some(_) => Stop::Step,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::Stop::*;
    use super::*;

    const INPUT: &[u8] = include_bytes!("../../fixtures/expense.json");

    fn lines(selected: &[usize]) -> BTreeMap<usize, Rule> {
        selected.iter().map(|&n| (n, Rule::Always)).collect()
    }

    fn refusal() -> Cursor {
        Cursor::new(bsl::debug(INPUT, 6).unwrap()).unwrap()
    }

    #[test]
    fn replay_keeps_distinct_visits_in_both_directions() {
        let mut cursor = refusal();
        assert_eq!(cursor.report().decision, 93);
        cursor.replace_breakpoints(lines(&[89, 92, 93]));
        assert_eq!(cursor.start(false), Ok(Breakpoint(89)));
        assert_eq!(cursor.current().unwrap().locals["Позиция.sku"], "SWITCH");
        for sum in [0, 60_000] {
            assert_eq!(cursor.resume("continue"), Ok(Breakpoint(89)));
            assert_eq!(cursor.current().unwrap().locals["Позиция.sku"], "CABLE");
            assert_eq!(cursor.current().unwrap().locals["Сумма"], sum);
        }
        assert_eq!(cursor.resume("continue"), Ok(Breakpoint(92)));
        assert_eq!(cursor.current().unwrap().locals["Пара.Ключ"], "SWITCH");
        assert_eq!(cursor.resume("next"), Ok(Breakpoint(92)));
        assert_eq!(cursor.current().unwrap().locals["Пара.Ключ"], "CABLE");
        assert_eq!(cursor.resume("stepIn"), Ok(Breakpoint(93)));
        assert_eq!(cursor.current().unwrap().locals["Пара.Значение"], 110_000);
        assert_eq!(cursor.resume("stepBack"), Ok(Breakpoint(92)));
        assert_eq!(cursor.current().unwrap().locals["Пара.Ключ"], "CABLE");
        assert_eq!(cursor.resume("reverseContinue"), Ok(Breakpoint(92)));
        assert_eq!(cursor.current().unwrap().locals["Пара.Ключ"], "SWITCH");
        assert_eq!(cursor.resume("reverseContinue"), Ok(Breakpoint(89)));
        assert_eq!(cursor.current().unwrap().locals["Сумма"], 60_000);
        assert_eq!(cursor.epoch(), 9);
    }

    #[test]
    fn replacing_breakpoints_only_keeps_lines_visited_by_this_command() {
        let mut cursor = refusal();
        for line in [0, 48, 68, 105, usize::MAX] {
            assert!(!cursor.executable(line));
        }
        cursor.replace_breakpoints(lines(&[0, 48, 67, 89, 89, 105, usize::MAX]));
        assert_eq!(
            cursor.breakpoints.keys().copied().collect::<Vec<_>>(),
            vec![67, 89]
        );
        assert_eq!(cursor.start(false), Ok(Breakpoint(67)));
        assert_eq!(cursor.resume("continue"), Ok(Breakpoint(89)));
        cursor.replace_breakpoints(lines(&[92]));
        assert_eq!(cursor.resume("continue"), Ok(Breakpoint(92)));
        cursor.replace_breakpoints(lines(&[]));
        assert_eq!(cursor.resume("reverseContinue"), Ok(Entry));
        assert_eq!(cursor.current().unwrap().line, 67);
        assert_eq!(cursor.resume("continue"), Ok(End));
    }

    #[test]
    fn each_stop_has_a_fresh_epoch_and_errors_leave_the_cursor_unchanged() {
        let mut cursor = refusal();
        assert_eq!(cursor.resume("next"), Err("DAP_NOT_STOPPED"));
        assert!(cursor.current().is_none());
        assert_eq!(cursor.epoch(), 0);
        cursor.replace_breakpoints(lines(&[67, 89]));
        assert_eq!(cursor.start(true), Ok(Entry));
        assert_eq!(cursor.start(false), Err("DAP_ALREADY_STARTED"));
        assert_eq!(cursor.resume("jump"), Err("DAP_UNSUPPORTED"));
        assert_eq!(cursor.epoch(), 1);
        assert_eq!(cursor.resume("stepBack"), Ok(Entry));
        assert_eq!(cursor.resume("reverseContinue"), Ok(Entry));
        assert_eq!(cursor.epoch(), 3);
        assert_eq!(cursor.resume("stepIn"), Ok(Step));
        assert_eq!(cursor.current().unwrap().line, 71);
        assert_eq!(cursor.resume("stepBack"), Ok(Breakpoint(67)));
        assert_eq!(cursor.resume("stepOut"), Ok(End));
        assert!(cursor.current().is_none());
        assert_eq!(cursor.resume("stepBack"), Err("DAP_NOT_STOPPED"));
        assert_eq!(cursor.start(true), Err("DAP_ALREADY_STARTED"));
        assert_eq!(cursor.epoch(), 6);
    }

    #[test]
    fn no_breakpoints_runs_to_end_and_overflow_never_reuses_a_handle() {
        let mut finished = refusal();
        assert_eq!(finished.start(false), Ok(End));
        assert!(finished.current().is_none());
        assert_eq!(finished.resume("continue"), Err("DAP_NOT_STOPPED"));
        let mut cursor = refusal();
        assert_eq!(cursor.start(true), Ok(Entry));
        cursor.epoch = usize::MAX;
        assert_eq!(cursor.resume("next"), Err("DAP_LIMIT"));
        assert_eq!(cursor.current().unwrap().line, 67);
        assert_eq!(cursor.epoch(), usize::MAX);
    }

    #[test]
    fn every_recorded_branch_reaches_its_own_return() {
        for step in 1..=10 {
            let mut cursor = Cursor::new(bsl::debug(INPUT, step).unwrap()).unwrap();
            assert_eq!(cursor.start(true), Ok(Entry));
            for _ in 1..cursor.report().events.len() {
                assert_eq!(cursor.resume("next"), Ok(Step));
            }
            assert_eq!(cursor.current().unwrap().line, cursor.report().decision);
            assert_eq!(cursor.resume("next"), Ok(End));
        }
    }

    #[test]
    fn malformed_source_positions_and_frames_are_rejected_before_start() {
        fn reject(change: impl FnOnce(&mut DebugReport)) {
            let mut report = bsl::debug(INPUT, 6).unwrap();
            change(&mut report);
            assert_eq!(Cursor::new(report).unwrap_err(), INVALID);
        }
        reject(|r| r.events.clear());
        reject(|r| r.step = 0);
        reject(|r| r.decision = 92);
        reject(|r| r.source.first_line += 1);
        reject(|r| r.source.text.push(' '));
        reject(|r| r.source.sha256.clear());
        reject(|r| r.events[1].stack[0].line += 1);
        reject(|r| r.events[1].stack[0].function = "РассчитатьШаги");
        reject(|r| r.events[1].stack[1].line += 1);
        reject(|r| r.events[1].stack[1].function = "ПрименитьКоманду");
        reject(|r| {
            r.events[1]
                .locals
                .insert("nested".into(), serde_json::json!([]));
        });
        for line in [0, 48, 68, 79, usize::MAX] {
            reject(|r| {
                r.events[1].line = line;
                r.events[1].stack[0].line = line;
            });
        }
    }
}
