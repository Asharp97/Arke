//! Editing Arke labels for one or several files and folders.

use std::path::PathBuf;

use gpui::{
    App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Window,
    div, prelude::*,
};
use rust_i18n::t;

use super::{EditTags, Explorer};
use crate::components::{Button, Dialog, DialogButtons, field};
use crate::settings::SettingsStore;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

gpui::actions!(tag_editor, [CancelTags]);

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([gpui::KeyBinding::new(
        "escape",
        CancelTags,
        Some("TagEditor"),
    )]);
}

pub(super) struct TagEditor {
    paths: Vec<PathBuf>,
    input: Entity<TextInput>,
    focus: FocusHandle,
    _input: Subscription,
}

impl EventEmitter<()> for TagEditor {}

impl TagEditor {
    fn new(paths: Vec<PathBuf>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = SettingsStore::global(cx);
        let labels = &settings.read(cx).settings.file_tags;
        let common = paths
            .first()
            .and_then(|p| labels.get(&arke_core::path::key(p)))
            .filter(|tags| {
                paths
                    .iter()
                    .all(|p| labels.get(&arke_core::path::key(p)) == Some(*tags))
            })
            .map_or_default(|tags| tags.join(", "));
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t!("tags.placeholder").into_owned(), cx).key_stop();
            input.set_max_len(2048);
            input.set_text(common, cx);
            input
        });
        let subscription = cx.subscribe_in(&input, window, |this, _, event, _, cx| match event {
            InputEvent::Confirm => this.save(cx),
            InputEvent::Cancel => cx.emit(()),
            InputEvent::Changed => cx.notify(),
        });
        window.focus(&input.focus_handle(cx), cx);
        Self {
            paths,
            input,
            focus: cx.focus_handle(),
            _input: subscription,
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let labels = arke_core::tags::parse(self.input.read(cx).text());
        SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(
                |settings| {
                    for path in &self.paths {
                        let key = arke_core::path::key(path);
                        if labels.is_empty() {
                            settings.file_tags.remove(&key);
                        } else {
                            settings.file_tags.insert(key, labels.clone());
                        }
                    }
                },
                cx,
            );
        });
        cx.emit(());
    }
}

impl Render for TagEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Dialog::new("tag-editor", t!("tags.title").into_owned())
            .key_context("TagEditor")
            .focus_scope(&self.focus)
            .on_action(cx.listener(|_, _: &CancelTags, _, cx| cx.emit(())))
            .on_dismiss(cx.listener(|_, _: &gpui::MouseDownEvent, _, cx| cx.emit(())))
            .child(
                div()
                    .text_color(theme::text_muted())
                    .child(t!("tags.help").into_owned()),
            )
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::label_scope(t!("col.tags").into_owned().into()))
            })
            .child(field(&self.input, window, cx))
            .when(crate::a11y::active(), |d| {
                d.child(crate::a11y::end_label_scope())
            })
            .buttons(DialogButtons::new(
                Button::new("tags-cancel", t!("confirm.cancel").into_owned())
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| cx.emit(()))),
                Button::new("tags-save", t!("tags.save").into_owned())
                    .on_click(cx.listener(|this, _: &ClickEvent, _, cx| this.save(cx))),
            ))
    }
}

impl Explorer {
    pub(super) fn edit_selected_tags(
        &mut self,
        _: &EditTags,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tag_editor.is_none() {
            self.edit_tags(&self.menu_targets(), window, cx);
        }
    }

    pub(super) fn edit_tags(
        &mut self,
        targets: &[(PathBuf, bool)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if targets.is_empty() {
            return;
        }
        let paths = targets.iter().map(|(path, _)| path.clone()).collect();
        let editor = cx.new(|cx| TagEditor::new(paths, window, cx));
        self.tag_editor_subscription =
            Some(cx.subscribe_in(&editor, window, |this, _, (), window, cx| {
                this.tag_editor = None;
                this.tag_editor_subscription = None;
                window.focus(&this.list_focus, cx);
                cx.notify();
            }));
        self.tag_editor = Some(editor);
        cx.notify();
    }
}
