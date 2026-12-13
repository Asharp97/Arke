//! The folder's tag checkboxes are operated through their real UI handlers.

use super::*;
use crate::settings::SettingsStore;

fn click(cx: &mut VisualTestContext, id: &'static str) {
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let bounds = cx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("{id} should be drawn"));
    cx.simulate_click(bounds.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

fn tagged_folder(cx: &mut TestAppContext) -> (Entity<Explorer>, &mut VisualTestContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\tags",
        vec![
            dir("folder"),
            file("invoice.txt", 1),
            file("photo.jpg", 1),
            file("plain.txt", 1),
        ],
    );
    fs.insert_dir(r"C:\other", vec![file("saved.txt", 1)]);
    fs.set_content(r"C:\tags\invoice.txt", b"invoice number 42\n".to_vec());
    fs.set_content(r"C:\tags\plain.txt", b"invoice copy\n".to_vec());
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\tags");
    wait_until(cx, &view, "folder loaded", loaded(r"C:\tags"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    for (path, tags) in [
                        (r"C:\tags\folder", "work"),
                        (r"C:\tags\invoice.txt", "urgent, work"),
                        (r"C:\tags\photo.jpg", "personal"),
                        (r"C:\other\saved.txt", "archive"),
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
    wait_until(cx, &view, "tags loaded", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.complete && m.entries.iter().any(|e| &*e.tags == "work"))
    });
    screen::connect(cx);
    (view, cx)
}

#[gpui::test]
fn checkboxes_combine_tags_and_keep_the_folders_choices_available(cx: &mut TestAppContext) {
    let (view, cx) = tagged_folder(cx);
    click(cx, "tag-filter-button");
    assert_eq!(
        screen::Screen::read(cx).labels("CheckBox"),
        ["personal", "urgent", "work"]
    );
    screen::click(cx, "work");
    wait_until(cx, &view, "work", |v| {
        view_names(v) == ["folder", "invoice.txt"]
    });
    screen::click(cx, "personal");
    wait_until(cx, &view, "any tag", |v| {
        view_names(v) == ["folder", "invoice.txt", "photo.jpg"]
    });
    assert_eq!(
        screen::Screen::read(cx).labels("CheckBox"),
        ["personal", "urgent", "work"]
    );
    click(cx, "tag-filter-all");
    wait_until(cx, &view, "all tags", |v| view_names(v).is_empty());
    screen::click(cx, "personal");
    screen::click(cx, "urgent");
    wait_until(cx, &view, "work and urgent", |v| {
        view_names(v) == ["invoice.txt"]
    });
    click(cx, "tag-filter-done");
    assert!(cx.debug_bounds("tag-filter-panel").is_none());
    click(cx, "tag-filter-chip:urgent");
    wait_until(cx, &view, "one chip removed", |v| {
        view_names(v) == ["folder", "invoice.txt"]
    });
    click(cx, "tag-filter-clear");
    wait_until(cx, &view, "cleared", |v| view_names(v).len() == 4);
}

#[gpui::test]
fn tag_selection_survives_refresh_and_clears_in_another_folder(cx: &mut TestAppContext) {
    let (view, cx) = tagged_folder(cx);
    click(cx, "tag-filter-button");
    screen::click(cx, "work");
    click(cx, "tag-filter-done");
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\tags"), NavKind::Refresh, cx);
    });
    wait_until(cx, &view, "refresh keeps tags", |v| {
        loaded(r"C:\tags")(v) && view_names(v) == ["folder", "invoice.txt"]
    });
    view.update(cx, |v, cx| {
        v.navigate(PathBuf::from(r"C:\other"), NavKind::New, cx);
    });
    wait_until(cx, &view, "other folder", loaded(r"C:\other"));
    assert_eq!(view.update(cx, |v, _| view_names(v)), ["saved.txt"]);
    click(cx, "tag-filter-button");
    assert_eq!(screen::Screen::read(cx).labels("CheckBox"), ["archive"]);
}

#[gpui::test]
fn name_and_tag_filters_intersect_without_overwriting_the_name_query(cx: &mut TestAppContext) {
    let (view, cx) = tagged_folder(cx);
    click(cx, "tag-filter-button");
    screen::click(cx, "work");
    click(cx, "tag-filter-done");
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("photo");
    wait_until(cx, &view, "combined filters", |v| view_names(v).is_empty());
    click(cx, "tag-filter-clear");
    wait_until(cx, &view, "name filter stays", |v| {
        view_names(v) == ["photo.jpg"]
    });
    assert_eq!(view.update(cx, |v, _| v.query.clone()), "photo");
}

#[gpui::test]
fn content_search_also_requires_the_selected_tags(cx: &mut TestAppContext) {
    let (view, cx) = tagged_folder(cx);
    click(cx, "tag-filter-button");
    screen::click(cx, "work");
    click(cx, "tag-filter-done");
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("invoice");
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.toggle_contents(window, cx);
        });
    });
    wait_until_ticking(cx, &view, "tagged content match", |v| {
        view_names(v) == ["invoice.txt"] && !v.content_searching()
    });
    screen::click(cx, &t!("tag_filter.clear"));
    wait_until_ticking(cx, &view, "content matches without tags", |v| {
        view_names(v) == ["invoice.txt", "plain.txt"] && !v.content_searching()
    });
}

#[gpui::test]
fn tag_options_can_be_searched_and_dismissed_with_escape(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\many", vec![file("report.txt", 1)]);
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\many");
    wait_until(cx, &view, "folder", loaded(r"C:\many"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    s.file_tags.insert(
                        arke_core::path::key(Path::new(r"C:\many\report.txt")),
                        (0..12).map(|i| format!("tag-{i:02}")).collect(),
                    );
                },
                cx,
            );
        });
    });
    wait_until(cx, &view, "many tags", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.entries.iter().any(|e| !e.tags.is_empty()))
    });
    screen::connect(cx);
    click(cx, "tag-filter-button");
    cx.simulate_input("TAG-07");
    assert_eq!(screen::Screen::read(cx).labels("CheckBox"), ["tag-07"]);
    screen::click(cx, "tag-07");
    cx.simulate_keystrokes("escape");
    assert!(cx.debug_bounds("tag-filter-panel").is_none());
    assert_eq!(view.update(cx, |v, _| view_names(v)), ["report.txt"]);
}

#[gpui::test]
fn a_large_folder_filters_in_the_background(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    fs.insert_dir(
        r"C:\large",
        (0..6000)
            .map(|i| Entry::new(format!("{i}.txt"), EntryKind::File, 1, None, 0))
            .collect(),
    );
    let (view, cx) = setup(cx, fs, Arc::default(), r"C:\large");
    wait_until(cx, &view, "large folder", loaded(r"C:\large"));
    cx.update(|_, cx| {
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |s| {
                    s.file_tags.insert(
                        arke_core::path::key(Path::new(r"C:\large\5.txt")),
                        vec!["chosen".into()],
                    );
                },
                cx,
            );
        });
    });
    wait_until(cx, &view, "large folder tags", |v| {
        v.model
            .as_ref()
            .is_some_and(|m| m.entries.iter().any(|e| !e.tags.is_empty()))
    });
    screen::connect(cx);
    click(cx, "tag-filter-button");
    screen::click(cx, "chosen");
    wait_until(cx, &view, "background tag filter", |v| {
        view_names(v) == ["5.txt"]
    });
    click(cx, "tag-filter-done");
    click(cx, "tag-filter-clear");
    wait_until(cx, &view, "clear large folder filter", |v| {
        view_names(v).len() == 6000
    });
}
