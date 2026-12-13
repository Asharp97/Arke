//! Editing Arke labels for one or several files and folders.

use std::{ops::Range, path::PathBuf, sync::Arc};

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, EventEmitter, FocusHandle, Focusable,
    ScrollHandle, SharedString, Subscription, Window, div, prelude::*, px,
};
use rust_i18n::t;

use super::tag_filter::TagCount;
use super::{EditTags, Explorer};
use crate::a11y::A11yExt as _;
use crate::components::{Button, Checkbox, Dialog, DialogButtons, DialogWidth, field};
use crate::settings::SettingsStore;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

gpui::actions!(tag_editor, [CancelTags, NextTag, PreviousTag, CompleteTag]);

const SUGGESTION_LIMIT: usize = 64;

pub(super) fn bind_keys(cx: &mut App) {
    let scope = Some("TagEditor");
    cx.bind_keys([
        gpui::KeyBinding::new("escape", CancelTags, scope),
        gpui::KeyBinding::new("down", NextTag, scope),
        gpui::KeyBinding::new("up", PreviousTag, scope),
        gpui::KeyBinding::new("tab", CompleteTag, scope),
    ]);
}

pub(super) struct TagEditor {
    paths: Vec<PathBuf>,
    input: Entity<TextInput>,
    focus: FocusHandle,
    catalog: Arc<[TagCount]>,
    matching: Vec<usize>,
    matching_total: usize,
    selected: Vec<String>,
    query: String,
    active: Option<usize>,
    scroll: ScrollHandle,
    _input: Subscription,
}

impl EventEmitter<()> for TagEditor {}

impl TagEditor {
    fn new(
        paths: Vec<PathBuf>,
        catalog: Arc<[TagCount]>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
        let subscription =
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Confirm => {
                    if !this.accept_active(window, cx) {
                        this.save(cx);
                    }
                }
                InputEvent::Cancel => cx.emit(()),
                InputEvent::Changed => this.input_changed(cx),
            });
        window.focus(&input.focus_handle(cx), cx);
        let mut editor = Self {
            paths,
            input,
            focus: cx.focus_handle(),
            catalog,
            matching: Vec::new(),
            matching_total: 0,
            selected: Vec::new(),
            query: String::new(),
            active: None,
            scroll: ScrollHandle::new(),
            _input: subscription,
        };
        editor.refresh_matches(cx);
        editor
    }

    pub(super) fn set_folder_tags(&mut self, catalog: Arc<[TagCount]>, cx: &mut Context<Self>) {
        self.catalog = catalog;
        self.refresh_matches(cx);
    }

    fn input_changed(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let text = input.committed_text();
        self.query = if text == input.text() {
            text[token_range(&text, input.selection().start)]
                .trim()
                .to_lowercase()
        } else {
            String::new()
        };
        self.refresh_matches(cx);
    }

    fn refresh_matches(&mut self, cx: &mut Context<Self>) {
        let input = self.input.read(cx);
        let text = input.committed_text();
        self.selected = arke_core::tags::parse(&text);
        let others = if self.query.is_empty() {
            Vec::new()
        } else {
            let range = token_range(&text, input.selection().start);
            arke_core::tags::parse(&format!("{}{}", &text[..range.start], &text[range.end..]))
        };
        self.matching = self
            .catalog
            .iter()
            .enumerate()
            .filter_map(|(ix, tag)| {
                (tag.label.contains(&self.query) && others.binary_search(&tag.label).is_err())
                    .then_some(ix)
            })
            .collect();
        self.matching
            .sort_by_key(|ix| (!self.catalog[*ix].label.starts_with(&self.query), *ix));
        self.matching_total = self.matching.len();
        self.matching.truncate(SUGGESTION_LIMIT);
        self.active = (!self.query.is_empty()
            && !self.matching.is_empty()
            && !self
                .matching
                .iter()
                .any(|ix| self.catalog[*ix].label == self.query))
        .then_some(0);
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    fn pick_tag(
        &mut self,
        label: &str,
        checked: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = self.input.read(cx);
        let text = input.committed_text();
        let range = (!self.query.is_empty()).then(|| token_range(&text, input.selection().start));
        let draft = picked_text(&text, range, label, checked);
        self.input
            .update(cx, |input, cx| input.replace_text(draft, cx));
        self.query.clear();
        self.refresh_matches(cx);
        window.focus(&self.input.focus_handle(cx), cx);
    }

    fn accept_active(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(ix) = self.active.and_then(|at| self.matching.get(at)) else {
            return false;
        };
        let label = self.catalog[*ix].label.clone();
        let checked = !self.query.is_empty() || self.selected.binary_search(&label).is_err();
        self.pick_tag(&label, checked, window, cx);
        true
    }

    fn complete_tag(&mut self, _: &CompleteTag, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input.focus_handle(cx).is_focused(window) || !self.accept_active(window, cx) {
            cx.propagate();
        }
    }

    fn move_suggestion(&mut self, next: bool, window: &Window, cx: &mut Context<Self>) {
        if !self.input.focus_handle(cx).is_focused(window) || self.matching.is_empty() {
            cx.propagate();
            return;
        }
        let last = self.matching.len() - 1;
        self.active = Some(match self.active {
            None => {
                if next {
                    0
                } else {
                    last
                }
            }
            Some(at) => {
                if next {
                    (at + 1).min(last)
                } else {
                    at.saturating_sub(1)
                }
            }
        });
        self.scroll.scroll_to_item(self.active.unwrap_or_default());
        cx.notify();
    }

    fn picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.matching.iter().enumerate().map(|(at, ix)| {
            let tag = &self.catalog[*ix];
            let label = tag.label.clone();
            let this = cx.entity().downgrade();
            let checkbox = Checkbox::new(
                SharedString::from(format!("tag-picker:{label}")),
                label.clone(),
                self.selected.binary_search(&label).is_ok(),
            )
            .key_stop()
            .w_full()
            .px(theme::s_8())
            .py(theme::s_6())
            .child(div().flex_1().min_w_0().truncate().child(label.clone()))
            .child(theme::type_detail(div().flex_none()).child(tag.count.to_string()))
            .on_toggle(move |checked, window, cx| {
                let _ = this.update(cx, |this, cx| this.pick_tag(&label, checked, window, cx));
            });
            div()
                .rounded(theme::r_8())
                .when(self.active == Some(at), |row| row.bg(theme::wash_strong()))
                .hover(|row| row.bg(theme::wash()))
                .child(checkbox)
        });
        div()
            .id("tag-editor-picker")
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .a11y_announce(|| {
                self.active
                    .map(|at| self.catalog[self.matching[at]].label.clone())
            })
            .child(theme::type_caption(div()).child(t!("tags.available").into_owned()))
            .child(
                div()
                    .id("tag-editor-options")
                    .max_h(px(200.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .rounded(theme::r_8())
                    .border_1()
                    .border_color(theme::line())
                    .children(rows)
                    .when(self.matching.is_empty(), |list| {
                        list.child(
                            theme::type_caption(div().p(theme::s_8()))
                                .child(t!("tags.no_suggestions").into_owned()),
                        )
                    }),
            )
            .child(theme::type_caption(div()).child(t!("tags.picker_help").into_owned()))
            .when(self.matching_total > self.matching.len(), |panel| {
                panel.child(
                    theme::type_caption(div()).child(
                        t!(
                            "tags.more_suggestions",
                            shown = self.matching.len(),
                            total = self.matching_total
                        )
                        .into_owned(),
                    ),
                )
            })
            .into_any_element()
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let labels = arke_core::tags::parse(&self.input.read(cx).committed_text());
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

/// Byte range of the comma/semicolon-delimited tag under the caret.
fn token_range(text: &str, caret: usize) -> Range<usize> {
    let caret = text.floor_char_boundary(caret.min(text.len()));
    let start = text[..caret].rfind([',', ';']).map_or(0, |at| at + 1);
    let end = text[caret..]
        .find([',', ';'])
        .map_or(text.len(), |at| caret + at);
    start..end
}

fn picked_text(text: &str, range: Option<Range<usize>>, label: &str, checked: bool) -> String {
    let text = range.filter(|_| checked).map_or_else(
        || text.to_owned(),
        |range| format!("{}{}", &text[..range.start], &text[range.end..]),
    );
    let mut tags = arke_core::tags::parse(&text);
    tags.retain(|tag| tag != label);
    if checked {
        tags.push(label.to_owned());
    }
    let text = arke_core::tags::parse(&tags.join(", ")).join(", ");
    if text.is_empty() {
        text
    } else {
        format!("{text}, ")
    }
}

impl Render for TagEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        Dialog::new("tag-editor", t!("tags.title").into_owned())
            .width(DialogWidth::Form)
            .key_context("TagEditor")
            .focus_scope(&self.focus)
            .on_action(cx.listener(|_, _: &CancelTags, _, cx| cx.emit(())))
            .on_action(cx.listener(Self::complete_tag))
            .on_action(
                cx.listener(|this, _: &NextTag, window, cx| this.move_suggestion(true, window, cx)),
            )
            .on_action(cx.listener(|this, _: &PreviousTag, window, cx| {
                this.move_suggestion(false, window, cx);
            }))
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
            .child(self.picker(cx))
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
        self.sync_tag_catalog(cx);
        let paths = targets.iter().map(|(path, _)| path.clone()).collect();
        let catalog = self.tag_filter.folder_tags();
        let editor = cx.new(|cx| TagEditor::new(paths, catalog, window, cx));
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

#[cfg(test)]
mod tests {
    use super::{picked_text, token_range};

    #[test]
    fn completion_preserves_other_tokens_and_deduplicates() {
        let text = "urgent; wo, personal";
        let range = token_range(text, 10);
        assert_eq!(
            picked_text(text, Some(range), "work", true),
            "personal, urgent, work, "
        );
        assert_eq!(picked_text("work, wo", Some(5..8), "work", true), "work, ");
        assert_eq!(picked_text("work, urgent", None, "work", false), "urgent, ");
        assert_eq!(picked_text("work", None, "work", false), "");
    }

    #[test]
    fn unicode_token_ranges_are_byte_safe() {
        let text = "旅行; 仕, work";
        let range = token_range(text, "旅行; 仕".len());
        assert_eq!(&text[range.clone()], " 仕");
        assert_eq!(
            picked_text(text, Some(range), "仕事", true),
            "work, 仕事, 旅行, "
        );
    }
}
