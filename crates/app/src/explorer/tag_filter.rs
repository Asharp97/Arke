//! Folder-local tag facets: cached counts, multi-selection, and the checkbox flyout.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use arke_core::{Entry, Gen};
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, Focusable as _, KeyBinding,
    MouseButton, MouseDownEvent, ScrollStrategy, SharedString, Subscription, Task, Window,
    anchored, deferred, div, point, prelude::*, px,
};
use rust_i18n::t;

use super::Explorer;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, ButtonVariant, Checkbox, Segmented, field};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::theme::UiFont as _;

gpui::actions!(tag_filter, [CloseTagFilter, NextTagFilter, PrevTagFilter]);

// Counting every tag costs more than checking a file name, so hand larger folders to a worker
// sooner than the text filter does.
const INLINE_TAG_COUNT_MAX: usize = 256;

pub(super) fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("escape", CloseTagFilter, Some("TagFilter")),
        KeyBinding::new("tab", NextTagFilter, Some("TagFilter")),
        KeyBinding::new("shift-tab", PrevTagFilter, Some("TagFilter")),
    ]);
}

/// A snapshot included in asynchronous text/content filter keys, so stale results cannot win.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct TagSelection {
    selected: BTreeSet<String>,
    all: bool,
}

impl TagSelection {
    pub(super) fn active(&self) -> bool {
        !self.selected.is_empty()
    }

    pub(super) fn matches(&self, entry: &Entry) -> bool {
        if !self.active() {
            return true;
        }
        if self.all {
            self.selected
                .iter()
                .all(|selected| entry.tags.split(',').any(|tag| tag.trim() == selected))
        } else {
            entry
                .tags
                .split(',')
                .any(|tag| self.selected.contains(tag.trim()))
        }
    }
}

pub(super) struct TagCount {
    pub(super) label: String,
    pub(super) count: usize,
}

struct Catalog {
    key: (Gen, u64),
    tags: Arc<[TagCount]>,
}

impl Catalog {
    fn collect(key: (Gen, u64), entries: &[Entry]) -> Self {
        let mut counts = BTreeMap::<String, usize>::new();
        for entry in entries {
            for tag in entry
                .tags
                .split(',')
                .map(str::trim)
                .filter(|tag| !tag.is_empty())
            {
                *counts.entry(tag.to_owned()).or_default() += 1;
            }
        }
        Self {
            key,
            tags: counts
                .into_iter()
                .map(|(label, count)| TagCount { label, count })
                .collect(),
        }
    }
}

pub(super) struct TagFilter {
    pub(super) selection: TagSelection,
    catalog: Option<Catalog>,
    inflight: Option<(Gen, u64)>,
    task: Option<Task<()>>,
    open: bool,
    button: FocusHandle,
    focus: FocusHandle,
    search: Option<Entity<TextInput>>,
    search_subscription: Option<Subscription>,
    search_query: String,
}

impl TagFilter {
    pub(super) fn folder_tags(&self) -> Arc<[TagCount]> {
        self.catalog
            .as_ref()
            .map_or_else(Arc::default, |catalog| Arc::clone(&catalog.tags))
    }

    pub(super) fn new(cx: &mut App) -> Self {
        Self {
            selection: TagSelection::default(),
            catalog: None,
            inflight: None,
            task: None,
            open: false,
            button: cx.focus_handle(),
            focus: cx.focus_handle(),
            search: None,
            search_subscription: None,
            search_query: String::new(),
        }
    }

    pub(super) fn new_folder(&mut self) {
        self.selection = TagSelection::default();
        self.catalog = None;
        self.inflight = None;
        self.task = None;
        self.open = false;
        self.search = None;
        self.search_subscription = None;
        self.search_query.clear();
    }
}

impl Explorer {
    /// Count tags in the full folder, before text or tag filtering. Large folders are counted
    /// off the UI thread; renders only read the cache, keyed by the listing's content revision.
    pub(super) fn sync_tag_catalog(&mut self, cx: &mut Context<Self>) {
        let Some(model) = &self.model else { return };
        let key = (model.generation, model.version);
        if self
            .tag_filter
            .catalog
            .as_ref()
            .is_some_and(|c| c.key == key)
            || self.tag_filter.inflight == Some(key)
        {
            return;
        }
        if model.entries.len() <= INLINE_TAG_COUNT_MAX {
            let catalog = Catalog::collect(key, &model.entries);
            self.publish_tag_catalog(catalog, cx);
            self.tag_filter.inflight = None;
            self.tag_filter.task = None;
            return;
        }
        self.tag_filter.inflight = Some(key);
        let entries = Arc::clone(&model.entries);
        self.tag_filter.task = Some(cx.spawn(async move |this, cx| {
            let catalog = cx
                .background_executor()
                .spawn(async move { Catalog::collect(key, &entries) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.tag_filter.inflight != Some(key) {
                    return;
                }
                this.tag_filter.inflight = None;
                if this
                    .model
                    .as_ref()
                    .is_some_and(|m| (m.generation, m.version) == key)
                {
                    this.publish_tag_catalog(catalog, cx);
                    cx.notify();
                }
            });
        }));
    }

    fn publish_tag_catalog(&mut self, catalog: Catalog, cx: &mut Context<Self>) {
        if let Some(editor) = &self.tag_editor {
            editor.update(cx, |editor, cx| {
                editor.set_folder_tags(Arc::clone(&catalog.tags), cx);
            });
        }
        self.tag_filter.catalog = Some(catalog);
    }

    pub(super) fn close_tag_filter(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.tag_filter.open) {
            self.tag_filter.search = None;
            self.tag_filter.search_subscription = None;
            self.tag_filter.search_query.clear();
            cx.notify();
        }
    }

    fn dismiss_tag_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_tag_filter(cx);
        window.focus(&self.tag_filter.button, cx);
    }

    fn toggle_tag_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tag_filter.open {
            self.dismiss_tag_filter(window, cx);
            return;
        }
        self.close_view_options(cx);
        self.close_sort_options(cx);
        self.tag_filter.open = true;
        let input =
            cx.new(|cx| TextInput::new(t!("tag_filter.search").into_owned(), cx).key_stop());
        self.tag_filter.search_subscription = Some(cx.subscribe_in(
            &input,
            window,
            |this, input, event, window, cx| match event {
                InputEvent::Changed => {
                    this.tag_filter.search_query = input.read(cx).text().trim().to_lowercase();
                    cx.notify();
                }
                InputEvent::Cancel => this.dismiss_tag_filter(window, cx),
                InputEvent::Confirm => {
                    crate::keynav::next_within(&this.tag_filter.focus, window, cx);
                }
            },
        ));
        if self
            .tag_filter
            .catalog
            .as_ref()
            .is_some_and(|c| c.tags.len() > 8)
        {
            window.focus(&input.focus_handle(cx), cx);
        } else {
            window.focus(&self.tag_filter.focus, cx);
        }
        self.tag_filter.search = Some(input);
        cx.notify();
    }

    fn pick_tag_filter(&mut self, tag: &str, checked: bool, cx: &mut Context<Self>) {
        let changed = if checked {
            self.tag_filter.selection.selected.insert(tag.to_owned())
        } else {
            self.tag_filter.selection.selected.remove(tag)
        };
        if changed {
            self.tag_filter_changed(cx);
        }
    }

    fn clear_tag_filters(&mut self, cx: &mut Context<Self>) {
        self.tag_filter.selection.selected.clear();
        self.tag_filter_changed(cx);
    }

    fn tag_filter_changed(&mut self, cx: &mut Context<Self>) {
        self.ensure_filtered(cx);
        self.resolve_cursor();
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    pub(super) fn render_tag_filter_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.search.mode || self.model.is_none() {
            return None;
        }
        let filter = &self.tag_filter;
        if !filter.selection.active()
            && filter.catalog.as_ref().is_none_or(|c| c.tags.is_empty())
            && !filter.open
            && !filter.button.is_focused(window)
        {
            return None;
        }
        let count = filter.selection.selected.len();
        let label = if count == 0 {
            t!("col.tags").into_owned()
        } else {
            format!("{} · {count}", t!("col.tags"))
        };
        let button = Button::new("tag-filter-button", label)
            .icon(Icon::Tag)
            .variant(ButtonVariant::Quiet)
            .when(filter.open, |button| button.bg(theme::wash_strong()))
            .key_stop()
            .track_focus(&filter.button)
            .on_click(
                cx.listener(|this, _: &ClickEvent, window, cx| this.toggle_tag_filter(window, cx)),
            )
            .into_div()
            .a11y_open_close(filter.open, cx.entity().downgrade(), |this, window, cx| {
                this.toggle_tag_filter(window, cx);
            });
        let anchor = self.tag_filter_anchor(button.into_any_element(), window, cx);
        let chips = self.tag_filter_chips(cx);
        Some(
            div()
                .id("tag-filter-bar")
                .debug_selector(|| "tag-filter-bar".to_owned())
                .flex()
                .flex_wrap()
                .items_center()
                .gap(theme::s_6())
                .px(theme::s_12())
                .py(theme::s_6())
                .border_b_1()
                .border_color(theme::line())
                .child(anchor)
                .children(chips)
                .when(count > 1, |d| {
                    d.child(
                        theme::type_caption(div()).child(
                            if filter.selection.all {
                                t!("tag_filter.all")
                            } else {
                                t!("tag_filter.any")
                            }
                            .into_owned(),
                        ),
                    )
                })
                .when(count == 0, |d| {
                    d.child(theme::type_caption(div()).child(t!("tag_filter.folder").into_owned()))
                })
                .when(count > 0, |d| {
                    d.child(
                        Button::new("tag-filter-clear", t!("tag_filter.clear").into_owned())
                            .variant(ButtonVariant::Subtle)
                            .key_stop()
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                window.focus(&this.list_focus, cx);
                                this.clear_tag_filters(cx);
                            })),
                    )
                })
                .into_any_element(),
        )
    }

    fn tag_filter_anchor(
        &self,
        button: AnyElement,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut anchor = div().relative().flex_none().child(button);
        if self.tag_filter.open {
            let viewport = window.viewport_size();
            let scrim = deferred(
                anchored().position(point(px(0.), px(0.))).child(
                    div()
                        .id("tag-filter-scrim")
                        .w(viewport.width)
                        .h(viewport.height)
                        .occlude()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                this.dismiss_tag_filter(window, cx);
                            }),
                        ),
                ),
            )
            .with_priority(1);
            let panel = self.tag_filter_panel(window, cx);
            anchor = anchor.child(scrim).child(
                div()
                    .absolute()
                    .left_0()
                    .top(theme::h_ctl_sm() + theme::s_6())
                    .child(
                        deferred(
                            anchored()
                                .anchor(gpui::Anchor::TopLeft)
                                .snap_to_window_with_margin(theme::s_8())
                                .child(panel),
                        )
                        .with_priority(2),
                    ),
            );
        }
        anchor.into_any_element()
    }

    fn tag_filter_chips(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        self.tag_filter
            .selection
            .selected
            .iter()
            .map(|tag| {
                let tag = tag.clone();
                Button::new(
                    SharedString::from(format!("tag-filter-chip:{tag}")),
                    tag.clone(),
                )
                .variant(ButtonVariant::Subtle)
                .icon(Icon::Close)
                .key_stop()
                .rounded(theme::R_FULL)
                .bg(theme::signal_wash())
                .text_color(theme::text())
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    window.focus(&this.list_focus, cx);
                    this.pick_tag_filter(&tag, false, cx);
                }))
                .into_any_element()
            })
            .collect()
    }

    fn tag_filter_panel(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let filter = &self.tag_filter;
        let has_search = filter.catalog.as_ref().is_some_and(|c| c.tags.len() > 8);
        let scope = filter.focus.clone();
        let back = scope.clone();
        let mut panel = div()
            .id("tag-filter-panel")
            .debug_selector(|| "tag-filter-panel".to_owned())
            .a11y(gpui::Role::Dialog, t!("tag_filter.title"))
            .key_context("TagFilter")
            .track_focus(&filter.focus)
            .occlude()
            .on_action(cx.listener(|this, _: &CloseTagFilter, window, cx| {
                this.dismiss_tag_filter(window, cx);
            }))
            .on_action(move |_: &NextTagFilter, window, cx| {
                crate::keynav::next_within(&scope, window, cx);
            })
            .on_action(move |_: &PrevTagFilter, window, cx| {
                crate::keynav::prev_within(&back, window, cx);
            })
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .w(theme::scaled_px(320.))
            .max_w(window.viewport_size().width - theme::s_16())
            .p(theme::s_12())
            .flex()
            .flex_col()
            .gap(theme::s_8())
            .rounded(theme::r_12())
            .bg(theme::overlay())
            .shadow(theme::elev_3())
            .ui_font()
            .text_size(theme::fs_14())
            .text_color(theme::text())
            .child(theme::type_panel_label(div()).child(t!("tag_filter.title").into_owned()))
            .child(self.tag_match_modes(cx));
        if has_search && let Some(search) = &filter.search {
            panel = panel
                .when(crate::a11y::active(), |d| {
                    d.child(crate::a11y::label_scope(
                        t!("tag_filter.search").into_owned().into(),
                    ))
                })
                .child(field(search, window, cx))
                .when(crate::a11y::active(), |d| {
                    d.child(crate::a11y::end_label_scope())
                });
        }
        let rows = self.tag_filter_rows(cx);
        panel
            .child(
                div()
                    .id("tag-filter-options")
                    .max_h(theme::scaled_px(240.))
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(theme::s_2())
                    .when(rows.is_empty(), |d| {
                        d.child(
                            theme::type_caption(div().p(theme::s_8()))
                                .child(t!("tag_filter.no_tags").into_owned()),
                        )
                    })
                    .children(rows),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .pt(theme::s_4())
                    .child(
                        Button::new(
                            "tag-filter-panel-clear",
                            t!("tag_filter.clear").into_owned(),
                        )
                        .variant(ButtonVariant::Subtle)
                        .disabled(!filter.selection.active())
                        .key_stop()
                        .on_click(
                            cx.listener(|this, _: &ClickEvent, _, cx| this.clear_tag_filters(cx)),
                        ),
                    )
                    .child(
                        Button::new("tag-filter-done", t!("tag_filter.done").into_owned())
                            .variant(ButtonVariant::Primary)
                            .key_stop()
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.dismiss_tag_filter(window, cx);
                            })),
                    ),
            )
            .into_any_element()
    }

    fn tag_match_modes(&self, cx: &mut Context<Self>) -> AnyElement {
        Segmented::new()
            .w_full()
            .children([false, true].map(|all| {
                let on = self.tag_filter.selection.all == all;
                Button::new(
                    if all {
                        "tag-filter-all"
                    } else {
                        "tag-filter-any"
                    },
                    if all {
                        t!("tag_filter.all")
                    } else {
                        t!("tag_filter.any")
                    }
                    .into_owned(),
                )
                .variant(ButtonVariant::Quiet)
                .key_stop()
                .flex_1()
                .rounded(crate::components::segment_radius())
                .when(on, |button| {
                    button
                        .bg(theme::segment_thumb())
                        .shadow(theme::elev_thumb())
                        .text_color(theme::text())
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.tag_filter.selection.all = all;
                    this.tag_filter_changed(cx);
                }))
                .into_div()
                .aria_toggled(crate::a11y::toggled(on))
            }))
            .into_any_element()
    }

    fn tag_filter_rows(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(catalog) = &self.tag_filter.catalog else {
            return Vec::new();
        };
        catalog
            .tags
            .iter()
            .filter(|tag| tag.label.contains(&self.tag_filter.search_query))
            .map(|tag| {
                let label = tag.label.clone();
                let this = cx.entity().downgrade();
                let checkbox = Checkbox::new(
                    SharedString::from(format!("tag-filter-option:{label}")),
                    label.clone(),
                    self.tag_filter.selection.selected.contains(&label),
                )
                .key_stop()
                .w_full()
                .px(theme::s_8())
                .py(theme::s_6())
                .rounded(theme::r_8())
                .child(div().flex_1().min_w_0().truncate().child(label.clone()))
                .child(theme::type_detail(div().flex_none()).child(tag.count.to_string()))
                .on_toggle(move |checked, _, cx| {
                    let _ = this.update(cx, |this, cx| this.pick_tag_filter(&label, checked, cx));
                });
                div()
                    .rounded(theme::r_8())
                    .hover(|style| style.bg(theme::wash()))
                    .child(checkbox)
                    .into_any_element()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arke_core::EntryKind;

    #[test]
    fn selections_match_whole_tags_with_any_or_all_semantics() {
        let mut entry = Entry::new("report.txt", EntryKind::File, 1, None, 0);
        entry.tags = "urgent, work".into();
        let mut selection = TagSelection::default();
        assert!(selection.matches(&entry));
        selection
            .selected
            .extend(["work".into(), "personal".into()]);
        assert!(selection.matches(&entry));
        selection.all = true;
        assert!(!selection.matches(&entry));
        selection.selected.remove("personal");
        selection.selected.insert("urgent".into());
        assert!(selection.matches(&entry));
        selection.selected.insert("wor".into());
        selection.all = false;
        selection.selected.remove("work");
        selection.selected.remove("urgent");
        assert!(!selection.matches(&entry));
    }

    #[test]
    fn catalog_counts_individual_tags_in_alphabetical_order() {
        let mut a = Entry::new("a", EntryKind::File, 1, None, 0);
        let mut b = Entry::new("b", EntryKind::Dir, 0, None, 0);
        a.tags = "urgent, work".into();
        b.tags = "work".into();
        let catalog = Catalog::collect((1, 1), &[a, b]);
        assert_eq!(
            catalog
                .tags
                .iter()
                .map(|t| (t.label.as_str(), t.count))
                .collect::<Vec<_>>(),
            [("urgent", 1), ("work", 2)]
        );
    }
}
