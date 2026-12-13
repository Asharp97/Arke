//! Arke labels, kept separately from files and attached to listings on background threads.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::Path;
use std::sync::{Arc, OnceLock};

use parking_lot::RwLock;

use crate::Entry;

/// Saved labels by normalized absolute path. No file metadata is changed.
pub type Labels = BTreeMap<String, Vec<String>>;

/// Shares the empty label across untagged entries instead of allocating once per file.
pub(crate) fn empty() -> Arc<str> {
    static EMPTY: OnceLock<Arc<str>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(Arc::default))
}

/// Parses comma or semicolon separated labels, ignoring case, blanks and duplicates.
pub fn parse(text: &str) -> Vec<String> {
    text.split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// A thread-safe snapshot shared by the settings store and directory services.
#[derive(Default)]
pub struct TagStore {
    labels: RwLock<Arc<HashMap<String, Arc<str>>>>,
}

impl TagStore {
    /// Replaces the in-memory snapshot. The app persists the original labels with its settings.
    pub fn replace(&self, labels: &Labels) {
        let snapshot = labels
            .iter()
            .map(|(path, tags)| {
                (
                    crate::path::key(Path::new(path)),
                    Arc::from(parse(&tags.join(",")).join(", ")),
                )
            })
            .collect();
        *self.labels.write() = Arc::new(snapshot);
    }

    /// Attaches the labels for `dir` to its entries, without file system access.
    pub fn decorate(&self, dir: &Path, entries: &mut [Entry]) {
        // Keep the read lock only while taking the snapshot; a large listing must not hold up
        // a settings change on the UI thread.
        let labels = Arc::clone(&self.labels.read());
        if labels.is_empty() {
            for entry in entries {
                if !entry.tags.is_empty() {
                    entry.tags = empty();
                }
            }
            return;
        }
        for entry in entries {
            entry.tags = labels
                .get(&crate::path::key(&dir.join(&*entry.name)))
                .cloned()
                .unwrap_or_else(empty);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntryKind, SortColumn, SortSpec};

    #[test]
    fn labels_are_normalized_and_deduplicated() {
        assert_eq!(parse(" Work; urgent,work, ;URGENT "), ["urgent", "work"]);
    }

    #[test]
    fn tags_sort_files_and_folders_in_both_directions() {
        let store = TagStore::default();
        let dir = Path::new("C:/labels");
        let mut labels = Labels::new();
        labels.insert(crate::path::key(&dir.join("folder")), vec!["work".into()]);
        labels.insert(
            crate::path::key(&dir.join("file.txt")),
            vec!["personal".into()],
        );
        store.replace(&labels);
        let mut entries = vec![
            Entry::new("folder", EntryKind::Dir, 0, None, 0),
            Entry::new("file.txt", EntryKind::File, 0, None, 0),
        ];
        store.decorate(dir, &mut entries);
        SortSpec::by(SortColumn::Tags, true, false).sort(&mut entries);
        assert_eq!(&*entries[0].name, "file.txt");
        SortSpec::by(SortColumn::Tags, false, false).sort(&mut entries);
        assert_eq!(&*entries[0].name, "folder");
        store.replace(&Labels::new());
        store.decorate(dir, &mut entries);
        assert!(entries.iter().all(|e| e.tags.is_empty()));
    }
}
