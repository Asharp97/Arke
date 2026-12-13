//! Labels reach listings, survive settings round trips, and make contiguous tag groups.

use super::*;
use crate::explorer::groups::Row;
use crate::settings::{Settings, SettingsStore};

fn picker_folder(cx: &mut TestAppContext) -> (Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\pick",
        vec![dir("folder"), file("source.txt", 1), file("target.txt", 1)],
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\pick");
    wait_until(cx, &view, "listing", loaded(r"C:\pick"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    for (path, tags) in [
                        (r"C:\pick\folder", "work"),
                        (r"C:\pick\source.txt", "personal, urgent"),
                        (r"C:\elsewhere\file.txt", "outside"),
                        (r"C:\pick\folder\child.txt", "nested"),
                    ] {
                        s.file_tags.insert(
                            arke_core::path::key(Path::new(path)),
                            arke_core::tags::parse(tags),
                        );
                    }
                },
                cx,
            );
        });
    });
    wait_until(cx, &view, "folder tags", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.complete && m.entries.iter().any(|e| &*e.tags == "work"))
    });
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("target");
    wait_until(cx, &view, "filtered target", |v| {
        view_names(v) == ["target.txt"]
    });
    right_click(&view, cx, Some(0));
    run_command(&view, cx, MenuCommand::EditTags);
    screen::connect(cx);
    (view, cx)
}

#[gpui::test]
fn tag_picker_completes_folder_tags_and_accepts_new_labels(cx: &mut TestAppContext) {
    let (view, cx) = picker_folder(cx);
    assert_eq!(
        screen::Screen::read(cx).labels("CheckBox"),
        ["personal", "urgent", "work"]
    );
    cx.simulate_input("UR");
    assert_eq!(screen::Screen::read(cx).labels("CheckBox"), ["urgent"]);
    cx.simulate_keystrokes("enter");
    assert!(
        screen::Screen::read(cx)
            .labels("Dialog")
            .contains(&t!("tags.title").into_owned())
    );
    cx.simulate_input("wo");
    assert_eq!(screen::Screen::read(cx).labels("CheckBox"), ["work"]);
    cx.simulate_keystrokes("tab");
    cx.simulate_input("new-label");
    press_as(cx, "Button", &t!("tags.save"));
    wait_until(cx, &view, "completed labels", |v| {
        v.model.as_ref().is_some_and(|m| {
            m.complete
                && m.entries
                    .iter()
                    .any(|e| &*e.name == "target.txt" && &*e.tags == "new-label, urgent, work")
        })
    });
}

#[gpui::test]
fn tag_picker_can_select_remove_and_cancel_without_saving(cx: &mut TestAppContext) {
    let (view, cx) = picker_folder(cx);
    screen::click(cx, "work");
    screen::click(cx, "urgent");
    screen::click(cx, "work");
    press_as(cx, "Button", &t!("tags.save"));
    wait_until(cx, &view, "picked label", |v| {
        v.model.as_ref().is_some_and(|m| {
            m.complete
                && m.entries
                    .iter()
                    .any(|e| &*e.name == "target.txt" && &*e.tags == "urgent")
        })
    });
    cx.simulate_keystrokes("ctrl-e");
    screen::click(cx, "urgent");
    screen::click(cx, "personal");
    cx.simulate_keystrokes("escape");
    let saved = cx.update(|_, cx| {
        SettingsStore::global(cx)
            .read(cx)
            .settings
            .file_tags
            .clone()
    });
    assert_eq!(
        saved[&arke_core::path::key(Path::new(r"C:\pick\target.txt"))],
        ["urgent"]
    );
}

#[gpui::test]
fn tag_picker_arrows_choose_a_match_and_picking_supports_undo(cx: &mut TestAppContext) {
    let (view, cx) = picker_folder(cx);
    cx.simulate_input("r");
    assert_eq!(
        screen::Screen::read(cx).labels("CheckBox"),
        ["personal", "urgent", "work"]
    );
    cx.simulate_keystrokes("down enter ctrl-z");
    // Undo returns to the typed partial tag; picking it again restores the same suggestion.
    cx.simulate_keystrokes("down enter enter");
    wait_until(cx, &view, "arrow-picked label", |v| {
        v.model.as_ref().is_some_and(|m| {
            m.complete
                && m.entries
                    .iter()
                    .any(|e| &*e.name == "target.txt" && &*e.tags == "urgent")
        })
    });
}

#[gpui::test]
fn tag_picker_searches_beyond_the_initial_suggestion_limit(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let mut entries: Vec<_> = (0..80)
        .map(|ix| file(&format!("item-{ix:03}.txt"), 1))
        .collect();
    entries.push(file("target.txt", 1));
    fs.insert_dir(r"C:\many-tags", entries);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\many-tags");
    wait_until(cx, &view, "listing", loaded(r"C:\many-tags"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    for ix in 0..80 {
                        s.file_tags.insert(
                            arke_core::path::key(Path::new(&format!(
                                r"C:\many-tags\item-{ix:03}.txt"
                            ))),
                            vec![format!("tag-{ix:03}")],
                        );
                    }
                },
                cx,
            );
        });
    });
    wait_until(cx, &view, "folder labels", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.complete && m.entries.iter().any(|e| &*e.tags == "tag-079"))
    });
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("target");
    wait_until(cx, &view, "target only", |v| {
        view_names(v) == ["target.txt"]
    });
    right_click(&view, cx, Some(0));
    run_command(&view, cx, MenuCommand::EditTags);
    screen::connect(cx);
    assert_eq!(screen::Screen::read(cx).labels("CheckBox").len(), 64);
    cx.simulate_input("079");
    assert_eq!(screen::Screen::read(cx).labels("CheckBox"), ["tag-079"]);
    cx.simulate_keystrokes("enter enter");
    wait_until(cx, &view, "tag outside first page", |v| {
        v.model.as_ref().is_some_and(|m| {
            m.complete
                && m.entries
                    .iter()
                    .any(|e| &*e.name == "target.txt" && &*e.tags == "tag-079")
        })
    });
}

#[gpui::test]
fn ctrl_e_edits_the_selection_when_the_menu_entry_is_hidden(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\s", vec![dir("folder"), file("a.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\s");
    wait_until(cx, &view, "listing", loaded(r"C:\s"));
    let title = t!("tags.title").into_owned();
    super::screen::connect(cx);
    cx.simulate_keystrokes("escape ctrl-e");
    assert!(
        !super::screen::Screen::read(cx)
            .labels("Dialog")
            .contains(&title)
    );

    right_click(&view, cx, Some(0));
    assert_eq!(
        view.update(cx, |v, _| v
            .context_menu
            .open
            .as_ref()
            .unwrap()
            .shortcut_of(&title)),
        Some("Ctrl+E")
    );
    cx.simulate_keystrokes("escape");
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|s| s.menu_hidden.push("edit_tags".into()), cx);
        });
    });
    cx.run_until_parked();
    for row in [0, 1] {
        right_click(&view, cx, Some(row));
        assert!(!menu_labels(&view, cx).unwrap().contains(&title));
        cx.simulate_keystrokes("escape");
    }

    cx.simulate_keystrokes("ctrl-a ctrl-e");
    assert!(
        super::screen::Screen::read(cx)
            .labels("Dialog")
            .contains(&title)
    );
    cx.simulate_input("work");
    // Repeating the shortcut must preserve the open editor's unsaved text.
    cx.simulate_keystrokes("ctrl-e enter");
    wait_until(cx, &view, "labels from shortcut", |v| {
        v.model.as_ref().is_some_and(|m| {
            m.complete && m.entries.len() == 2 && m.entries.iter().all(|e| &*e.tags == "work")
        })
    });
    let saved = cx.update(|_, cx| {
        let store = SettingsStore::global(cx);
        serde_json::from_slice::<Settings>(&serde_json::to_vec(&store.read(cx).settings).unwrap())
            .unwrap()
    });
    assert!(saved.menu_hidden.iter().any(|key| key == "edit_tags"));
}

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
