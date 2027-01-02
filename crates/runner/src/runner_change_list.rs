//! What the hub knows about the changed files of one workspace, and what to tell it next.

use std::collections::{BTreeMap, BTreeSet};

use huxflux_kernel::WorkspaceId;
use huxflux_protocol::{Change, ChangeKind, Failure, WorkspaceChanges};
use huxflux_vcs::{Revision, is_within};

/// Without ignore rules, a list could otherwise hold everything that was installed.
const LONGEST: usize = 5000;
/// Reading a few more paths costs little. With more than this, reading everything is quicker.
const MOST_RENAMES: usize = 200;

#[derive(Default)]
pub(crate) struct ChangeList {
    files: BTreeMap<String, Change>,
    /// What it is compared with. Missing until the whole list was read, and after a failure.
    base: Option<Revision>,
    was_reported: bool,
    left_out: u64,
    failure: Option<Failure>,
    delayed: Option<Failure>,
}

impl ChangeList {
    /// What to read if only these paths may have changed. `None` for everything.
    pub(crate) fn scope(&self, changed: BTreeSet<String>) -> Option<(Revision, Vec<String>)> {
        let base = self.base.clone().filter(|_| self.left_out == 0)?;
        // Each of these can become half of a renamed file, or stop being one, when the other half changes.
        let halves = self.files.values().filter(|change| {
            matches!(change.kind, ChangeKind::Added | ChangeKind::Deleted | ChangeKind::Renamed { .. })
        });
        let mut paths = changed;
        for (number, change) in halves.enumerate() {
            if number == MOST_RENAMES {
                return None;
            }
            paths.insert(change.path.clone());
            if let ChangeKind::Renamed { from } = &change.kind {
                paths.insert(from.clone());
            }
        }
        Some((base, paths.into_iter().collect()))
    }

    /// `scope` says which paths were read. Returns what is new for the hub.
    pub(crate) fn update(
        &mut self,
        workspace: WorkspaceId,
        base: Revision,
        read: Vec<Change>,
        scope: Option<&[String]>,
        delayed: Option<Failure>,
    ) -> Option<WorkspaceChanges> {
        let mut now: BTreeMap<String, Change> = match scope {
            None => BTreeMap::new(),
            Some(scope) => {
                let kept = self.files.iter().filter(|(path, _)| !is_within(path, scope));
                kept.map(|(path, change)| (path.clone(), change.clone())).collect()
            }
        };
        now.extend(read.into_iter().map(|change| (change.path.clone(), change)));
        let left_out = now.len().saturating_sub(LONGEST);
        if let Some(first) = now.keys().nth(LONGEST).cloned() {
            now.split_off(&first);
        }
        let left_out = u64::try_from(left_out).unwrap_or(u64::MAX);
        let all = !self.was_reported;
        let files: Vec<Change> =
            now.values().filter(|new| all || self.files.get(&new.path) != Some(new)).cloned().collect();
        let gone: Vec<String> = self.files.keys().filter(|path| !now.contains_key(*path)).cloned().collect();
        let is_same = files.is_empty()
            && gone.is_empty()
            && (self.left_out, &self.delayed) == (left_out, &delayed)
            && self.failure.is_none();
        *self = Self {
            files: now,
            base: Some(base),
            was_reported: true,
            left_out,
            failure: None,
            delayed: delayed.clone(),
        };
        let gone = if all { Vec::new() } else { gone };
        (all || !is_same).then_some(WorkspaceChanges {
            workspace,
            all,
            files,
            gone,
            left_out,
            failure: None,
            delayed,
        })
    }

    /// The list stays as it was. Everything is read the next time.
    pub(crate) fn fail(&mut self, workspace: WorkspaceId, failure: Failure) -> Option<WorkspaceChanges> {
        self.base = None;
        if self.failure.as_ref() == Some(&failure) {
            return None;
        }
        self.failure = Some(failure.clone());
        Some(WorkspaceChanges {
            workspace,
            all: false,
            files: Vec::new(),
            gone: Vec::new(),
            left_out: self.left_out,
            failure: Some(failure),
            delayed: self.delayed.clone(),
        })
    }

    /// The next report has the whole list.
    pub(crate) fn report_all(&mut self) {
        self.was_reported = false;
    }
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::Lines;

    use super::*;

    fn edited(path: &str, added: u64) -> Change {
        let lines = Some(Lines { added, removed: 0 });
        Change { path: path.into(), kind: ChangeKind::Edited, lines }
    }

    fn base() -> Revision {
        Revision("base".into())
    }

    fn of(path: &str, kind: ChangeKind) -> Change {
        Change { path: path.into(), kind, lines: None }
    }

    fn told(report: Option<WorkspaceChanges>) -> (bool, Vec<String>, Vec<String>) {
        let report = report.unwrap();
        (report.all, report.files.into_iter().map(|file| file.path).collect(), report.gone)
    }

    fn texts<const N: usize>(paths: [&str; N]) -> Vec<String> {
        paths.map(ToOwned::to_owned).to_vec()
    }

    #[test]
    fn only_what_is_new_is_reported() {
        let (id, mut list) = (WorkspaceId::generate(), ChangeList::default());
        let first = list.update(id, base(), vec![edited("a/b.txt", 1), edited("a-b.txt", 1)], None, None);
        assert_eq!(told(first), (true, texts(["a-b.txt", "a/b.txt"]), vec![]));
        assert_eq!(
            list.update(id, base(), vec![edited("a/b.txt", 1), edited("a-b.txt", 1)], None, None),
            None
        );
        let part = list.update(id, base(), vec![edited("a/c.txt", 1)], Some(&texts(["a"])), None);
        assert_eq!(told(part), (false, texts(["a/c.txt"]), texts(["a/b.txt"])));
        let all = list.update(id, base(), vec![edited("a/c.txt", 2)], None, None);
        assert_eq!(told(all), (false, texts(["a/c.txt"]), texts(["a-b.txt"])));
        list.report_all();
        assert_eq!(
            told(list.update(id, base(), vec![], Some(&[]), None)),
            (true, texts(["a/c.txt"]), vec![])
        );
    }

    #[test]
    fn a_failure_is_told_once_and_ends_with_the_next_list() {
        let (id, mut list) = (WorkspaceId::generate(), ChangeList::default());
        let failure = Failure { code: "x".into(), message: String::new() };
        list.update(id, base(), vec![edited("a", 1)], None, None).unwrap();
        let failed = list.fail(id, failure.clone()).unwrap();
        assert_eq!((failed.files.len(), failed.gone.len(), failed.failure), (0, 0, Some(failure.clone())));
        assert_eq!(list.fail(id, failure), None);
        assert_eq!(list.scope(BTreeSet::from(["a".into()])), None, "everything is read again");
        let again = list.update(id, base(), vec![edited("a", 1)], None, None).unwrap();
        assert_eq!((again.files.len(), again.failure), (0, None));
    }

    #[test]
    fn both_halves_of_a_renamed_file_are_read_together() {
        let (id, mut list) = (WorkspaceId::generate(), ChangeList::default());
        assert_eq!(list.scope(BTreeSet::new()), None, "nothing is known yet");
        let renamed = ChangeKind::Renamed { from: "old".into() };
        list.update(
            id,
            base(),
            vec![edited("same", 1), of("new", renamed), of("d", ChangeKind::Deleted)],
            None,
            None,
        );
        let (_, scope) = list.scope(BTreeSet::from(["same".into()])).unwrap();
        assert_eq!(scope, ["d", "new", "old", "same"]);
        let many = (0..=MOST_RENAMES).map(|number| of(&number.to_string(), ChangeKind::Added));
        list.update(id, base(), many.collect(), None, None);
        assert_eq!(list.scope(BTreeSet::new()), None);
    }

    #[test]
    fn a_very_long_list_is_cut_and_says_so() {
        let (id, mut list) = (WorkspaceId::generate(), ChangeList::default());
        let many = |count: usize| (0..count).map(|number| edited(&format!("{number:05}"), 1)).collect();
        let report = list.update(id, base(), many(LONGEST + 7), None, None).unwrap();
        assert_eq!((report.files.len(), report.left_out), (LONGEST, 7));
        assert_eq!(list.scope(BTreeSet::new()), None, "what is left out isn't known");
        assert_eq!(list.update(id, base(), many(LONGEST + 8), None, None).unwrap().left_out, 8);
        assert_eq!(list.update(id, base(), many(LONGEST), None, None).unwrap().left_out, 0);
    }
}
