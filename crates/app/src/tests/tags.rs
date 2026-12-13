//! Labels reach listings, survive settings round trips, and make contiguous tag groups.

use super::*;
use crate::explorer::groups::Row;
use crate::settings::{Settings, SettingsStore};

#[gpui::test]
fn tags_editor_applies_to_the_whole_selection(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![dir("folder"), file("a.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\s");
    wait_until(cx, &view, "listing", loaded(r"C:\s"));
    cx.simulate_keystrokes("ctrl-a");
    right_click(&view, cx, Some(0));
    run_command(&view, cx, MenuCommand::EditTags);
    cx.simulate_input("work");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "bulk labels", |v| {
        v.model.as_ref().is_some_and(|m| {
            m.complete && m.entries.len() == 2 && m.entries.iter().all(|e| &*e.tags == "work")
        })
    });
}

#[gpui::test]
fn tags_editor_saves_cancels_and_clears(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![dir("folder"), file("a.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\s");
    wait_until(cx, &view, "listing", loaded(r"C:\s"));
    right_click(&view, cx, Some(0));
    assert!(
        menu_labels(&view, cx)
            .unwrap()
            .contains(&t!("tags.title").into_owned())
    );
    run_command(&view, cx, MenuCommand::EditTags);
    cx.simulate_input(" Work; Urgent,work ");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "edited labels", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.entries.iter().any(|e| &*e.tags == "urgent, work"))
    });
    right_click(&view, cx, Some(0));
    run_command(&view, cx, MenuCommand::EditTags);
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("discarded");
    cx.simulate_keystrokes("escape");
    let saved = cx.update(|_, cx| {
        SettingsStore::global(cx)
            .read(cx)
            .settings
            .file_tags
            .clone()
    });
    assert_eq!(saved.values().next().unwrap(), &["urgent", "work"]);
    right_click(&view, cx, Some(0));
    run_command(&view, cx, MenuCommand::EditTags);
    cx.simulate_keystrokes("ctrl-a backspace enter");
    wait_until(cx, &view, "cleared labels", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.complete && m.entries.iter().all(|e| e.tags.is_empty()))
    });
    assert!(cx.update(|_, cx| {
        SettingsStore::global(cx)
            .read(cx)
            .settings
            .file_tags
            .is_empty()
    }));
}

#[test]
fn tags_and_sort_survive_settings_round_trip() {
    let mut settings = Settings {
        sort_by: crate::settings::SortBy::Tags,
        show_tags: true,
        ..Settings::default()
    };
    settings.column_widths.tags = Some(240);
    settings.file_tags.insert(
        arke_core::path::key(Path::new(r"C:\s\a.txt")),
        vec!["work".into()],
    );
    let restored: Settings =
        serde_json::from_slice(&serde_json::to_vec(&settings).unwrap()).unwrap();
    assert_eq!(restored.file_tags, settings.file_tags);
    assert_eq!(restored.default_sort().column, SortColumn::Tags);
    assert!(restored.show_tags);
    assert_eq!(restored.column_widths.tags, Some(240));
}

#[gpui::test]
fn tags_sort_and_group_files_and_folders_then_clear(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\s",
        vec![
            dir("folder"),
            file("a.txt", 1),
            file("b.txt", 1),
            file("plain.txt", 1),
        ],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\s");
    wait_until(cx, &view, "initial listing", loaded(r"C:\s"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    for (name, tag) in
                        [("folder", "work"), ("a.txt", "work"), ("b.txt", "personal")]
                    {
                        s.file_tags.insert(
                            arke_core::path::key(&Path::new(r"C:\s").join(name)),
                            vec![tag.into()],
                        );
                    }
                    s.group_rows = true;
                },
                cx,
            );
        });
    });
    view.update(cx, |v, cx| {
        v.set_sort(SortSpec::by(SortColumn::Tags, true, false), cx);
    });
    wait_until(cx, &view, "tag order", |v| {
        names(v) == ["plain.txt", "b.txt", "a.txt", "folder"]
            && v.model.as_ref().is_some_and(|m| {
                m.entries
                    .iter()
                    .find(|e| &*e.name == "folder")
                    .is_some_and(|e| &*e.tags == "work")
            })
    });
    let groups = view.update(cx, |v, _| v.groups().unwrap());
    let headers: Vec<_> = groups
        .rows
        .iter()
        .filter_map(|r| match r {
            Row::Header { label, count, .. } => Some((label.to_string(), *count)),
            Row::Item(_) => None,
        })
        .collect();
    assert_eq!(
        headers,
        [
            (t!("group.untagged").into_owned(), 1),
            ("personal".into(), 1),
            ("work".into(), 2)
        ]
    );
    view.update(cx, |v, cx| {
        v.set_sort(SortSpec::by(SortColumn::Tags, false, false), cx);
    });
    wait_until(cx, &view, "descending tags", |v| {
        names(v) == ["folder", "a.txt", "b.txt", "plain.txt"]
    });
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| store.update(|s| s.file_tags.clear(), cx));
    });
    wait_until(cx, &view, "labels cleared", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.complete && m.entries.iter().all(|e| e.tags.is_empty()))
    });
}
