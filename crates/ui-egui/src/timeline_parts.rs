//! DM-4.4 prototype (build 8): a design with parts shows its History in one bottom panel whose
//! layout follows its height. One row tall, it is the one bar of chips with each part's label
//! inline before its run; a label strip taller, the labels sit in a strip above the bar, one per
//! run across its width; three rows tall and taller (two with two parts), each part has its own
//! row on the one shared time axis, with one marker through them all.
//!
//! The one bar is the part rows laid over each other: each part's row has its chips at their
//! places in the one history and leaves the others' places empty, so the rows together fill the
//! bar. Between the formats the rows spread apart (and the inline labels give their room back)
//! in proportion to the height, so a drag of the panel's edge moves everything smoothly, and a
//! release glides to the nearest notch (`steer`). Each row is drawn by the History bar's own code
//! (`history_bar::strip`, the same chips, spacing and marker).

use super::{
    BAR_HANDLES, BarResults, BarRows, TimelineKind, click_feature, feature_of_sel, feature_tooltip, has_warning, select_one, selected_feature_ids,
};
use crate::SolveApp;
use crate::history_bar;
use crate::ui_kit::Menu;
use egui::{FontId, Rect, Sense, Stroke, UiBuilder, pos2, vec2};
use serde_json::json;
use solidcraft_theme::Tokens;
use std::collections::HashSet;

/// One row: the History bar's height (a 28-point chip with a six-point inset each side).
pub(crate) const ROW_HEIGHT: f32 = 40.0;
/// The label strip above the one bar.
pub(crate) const LABEL_STRIP: f32 = 20.0;
/// The part labels' column beside the rows.
const LABEL_WIDTH: f32 = 150.0;
/// The widest an inline label gets.
const INLINE_MAX: f32 = 104.0;

/// The rows: each part with the features (their places in the history) that belong to it. The
/// design's own features, when it has any outside every part, come first.
pub(crate) fn rows(app: &SolveApp) -> Vec<(u64, String, Vec<bool>)> {
    let doc = &app.session.doc;
    let homes: Vec<u64> = doc.features.iter().map(|f| doc.part_of(f.component)).collect();
    doc.parts()
        .into_iter()
        .filter_map(|part| {
            let mine: Vec<bool> = homes.iter().map(|home| *home == part).collect();
            if part == 0 && !mine.contains(&true) {
                return None;
            }
            let name = if part == 0 {
                if doc.name.is_empty() { "Design".to_string() } else { doc.name.clone() }
            } else {
                doc.components.iter().find(|c| c.id == part).map_or_else(|| format!("Part {part}"), |c| c.name.clone())
            };
            Some((part, name, mine))
        })
        .collect()
}

/// The content heights the panel settles at: one row, the label strip above it, then the part
/// rows (two with two parts, three and up to every row with more). One part has no rows of its
/// own beyond the bar.
pub(crate) fn notches(rows: usize) -> Vec<f32> {
    let mut out = vec![ROW_HEIGHT, ROW_HEIGHT + LABEL_STRIP];
    if rows >= 2 {
        out.extend((rows.min(3)..=rows).map(|k| k as f32 * ROW_HEIGHT));
    }
    out
}

/// Where a design opens: with two parts the rows (both show); otherwise the label strip above the
/// one bar, and with more parts a drag up shows the rows.
pub(crate) fn default_height(rows: usize) -> f32 {
    if rows == 2 { 2.0 * ROW_HEIGHT } else { ROW_HEIGHT + LABEL_STRIP }
}

fn nearest(h: f32, notches: &[f32]) -> f32 {
    notches.iter().copied().min_by(|a, b| (a - h).abs().total_cmp(&(b - h).abs())).unwrap_or(ROW_HEIGHT)
}

/// How far the layout is between the formats: `above` 0 has the labels inline in the bar, 1 in
/// the strip above it; `spread` 0 has the rows laid over each other as the one bar, 1 each at its
/// own height.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Morph {
    above: f32,
    spread: f32,
}

fn morph(h: f32, rows: usize) -> Morph {
    let strip = ROW_HEIGHT + LABEL_STRIP;
    let above = ((h - ROW_HEIGHT) / LABEL_STRIP).clamp(0.0, 1.0);
    let spread = notches(rows).into_iter().find(|n| *n > strip + 0.5).map_or(0.0, |first| ((h - strip) / (first - strip)).clamp(0.0, 1.0));
    Morph { above, spread }
}

impl Morph {
    /// Row `k`'s top below the content's top.
    fn row_top(self, k: usize) -> f32 {
        (1.0 - self.spread) * self.above * LABEL_STRIP + self.spread * k as f32 * ROW_HEIGHT
    }
    /// The part of an inline label's room still given to it.
    fn inline_room(self) -> f32 {
        (1.0 - self.above) * (1.0 - self.spread)
    }
    fn name(self) -> &'static str {
        if self.spread >= 1.0 {
            "rows"
        } else if self.spread > 0.0 {
            "between"
        } else if self.above <= 0.0 {
            "inline"
        } else if self.above >= 1.0 {
            "above"
        } else {
            "between"
        }
    }
}

/// The panel's height as the rows panel steers it: what a design opened with, where a drag's
/// release glides to, and a height held for pictures.
#[derive(Default)]
struct Height {
    /// The design (`session.uid`) this was set for.
    doc: Option<u64>,
    /// The content height it glides to; `None`: the nearest notch.
    target: Option<f32>,
    /// The content height last frame.
    last: f32,
    /// Held here (control port) without snapping.
    pinned: Option<f32>,
    /// Frames a glide asked for a height the panel did not take; past a few it stops asking.
    stuck: u8,
    /// A height the panel would not leave: no glide from it until it changes.
    rest: Option<f32>,
    /// What the last frame laid out.
    morph: Option<Morph>,
    rows: usize,
}

thread_local! {
    static HEIGHT: std::cell::RefCell<Height> = std::cell::RefCell::new(Height::default());
    /// Each design's settled height, by its file (the user's settings folder keeps them).
    static SAVED: std::cell::RefCell<Option<std::collections::BTreeMap<String, f32>>> = const { std::cell::RefCell::new(None) };
}

/// The file in the settings folder that keeps each design's History height.
#[cfg(not(test))]
const SAVED_FILE: &str = "dm44-history-heights.json";

fn saved_height(key: &str) -> Option<f32> {
    SAVED.with(|s| {
        let mut s = s.borrow_mut();
        let map = s.get_or_insert_with(|| {
            #[cfg(not(test))]
            if let Some(dir) = solidcraft_engine::plugin::user_storage::settings_dir()
                && let Ok(text) = std::fs::read_to_string(dir.join(SAVED_FILE))
                && let Ok(map) = serde_json::from_str(&text)
            {
                return map;
            }
            std::collections::BTreeMap::new()
        });
        map.get(key).copied()
    })
}

fn save_height(key: &str, h: f32) {
    if saved_height(key).is_some_and(|old| (old - h).abs() < 0.5) {
        return;
    }
    SAVED.with(|s| {
        let mut s = s.borrow_mut();
        let map = s.get_or_insert_with(Default::default);
        map.insert(key.to_string(), h);
        #[cfg(not(test))]
        if let Some(dir) = solidcraft_engine::plugin::user_storage::settings_dir()
            && let Ok(text) = serde_json::to_string_pretty(&*map)
            && let Err(e) = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(SAVED_FILE), text))
        {
            log::warn!("could not keep the History's height: {e}");
        }
    });
}

/// Sets the rows panel's format (control port): 1 one row, 2 the label strip, 3 or more that many
/// rows (as many as there are at most). The panel glides there.
pub(crate) fn set_format(app: &SolveApp, format: usize) {
    let notches = notches(rows(app).len());
    let h = match format {
        0 | 1 => ROW_HEIGHT,
        2 => ROW_HEIGHT + LABEL_STRIP,
        k => notches.iter().copied().filter(|h| *h <= k as f32 * ROW_HEIGHT + 0.5).fold(ROW_HEIGHT, f32::max),
    };
    HEIGHT.with(|s| {
        let mut s = s.borrow_mut();
        s.target = Some(h);
        s.pinned = None;
        s.rest = None;
        s.stuck = 0;
    });
}

/// Holds the rows panel's content at `h` without snapping, or lets it go (control port: pictures
/// of the layout between the formats).
pub(crate) fn pin(h: Option<f32>) {
    HEIGHT.with(|s| {
        let mut s = s.borrow_mut();
        s.pinned = h;
        s.rest = None;
        s.stuck = 0;
        if h.is_none() {
            s.target = None;
        }
    });
}

/// What the rows panel laid out last (control port).
pub(crate) fn format_state() -> serde_json::Value {
    HEIGHT.with(|s| {
        let s = s.borrow();
        let m = s.morph.unwrap_or(Morph { above: 0.0, spread: 0.0 });
        json!({
            "height": s.last,
            "layout": m.name(),
            "above": m.above,
            "spread": m.spread,
            "notches": notches(s.rows),
            "pinned": s.pinned,
            "gliding": s.target.is_some(),
        })
    })
}

/// The panel's height this frame: a design just shown opens at its kept height (or the default);
/// after a drag the panel glides to the nearest notch; nothing moves while a button is held.
fn steer(app: &SolveApp, ui: &egui::Ui, area: Rect, rows: usize) {
    let scrollbar = crate::timeline_2d::canvas::SCROLLBAR_RESERVE_HEIGHT;
    let h = content_height(ui, area);
    let beside = header_beside(ui, area);
    let notches = notches(rows);
    let down = ui.input(|i| i.pointer.any_down());
    let dt = ui.input(|i| i.stable_dt).clamp(0.001, 0.05);
    let key = app.session.path.clone();
    let ask = HEIGHT.with(|s| {
        let mut s = s.borrow_mut();
        s.rows = rows;
        if s.doc != Some(app.session.uid) {
            s.doc = Some(app.session.uid);
            s.target = Some(key.as_deref().and_then(saved_height).map_or_else(|| default_height(rows), |h| nearest(h, &notches)));
            s.rest = None;
            s.stuck = 0;
        }
        let moved = (h - s.last).abs() > 0.1;
        let last = std::mem::replace(&mut s.last, h);
        if let Some(pin) = s.pinned {
            return ((h - pin).abs() > 0.5).then_some(pin);
        }
        if down {
            // The edge is being dragged: the release glides to the notch nearest where it ends.
            if moved {
                s.target = None;
                s.rest = None;
            }
            return None;
        }
        if s.rest.is_some_and(|r| (r - h).abs() < 0.5) {
            return None;
        }
        s.rest = None;
        let goal = s.target.unwrap_or_else(|| nearest(h, &notches));
        if (h - goal).abs() <= 0.5 {
            s.target = None;
            s.stuck = 0;
            if let Some(key) = &key {
                save_height(key, goal);
            }
            return None;
        }
        // From the one row with its header beside it, the panel goes straight to the height asked
        // for: its content's height does not follow the panel's until the header is on top.
        if beside {
            s.stuck = s.stuck.saturating_add(1);
            if s.stuck > 30 {
                s.stuck = 0;
                s.target = None;
                s.rest = Some(h);
                return None;
            }
            return Some(goal);
        }
        // The panel did not take last frame's height (a window too short): stop asking.
        if (h - last).abs() < 0.1 {
            s.stuck = s.stuck.saturating_add(1);
            if s.stuck > 6 {
                s.stuck = 0;
                s.target = None;
                s.rest = Some(h);
                return None;
            }
        } else {
            s.stuck = 0;
        }
        let k = 1.0 - (-dt * 14.0).exp();
        let next = h + (goal - h) * k;
        Some(if (goal - next).abs() < 0.75 { goal } else { next })
    });
    if let Some(next) = ask {
        let t = Tokens::get();
        let chrome = crate::panel_runtime::HostMetrics::default().header_height + 2.0 * t.space_2;
        crate::parts_ui::request_rows_height(area.width().max(1.0), next + scrollbar + chrome);
        ui.ctx().request_repaint();
    }
}

/// A bottom panel this short puts its header beside its content (the host's inline header).
fn header_beside(ui: &egui::Ui, area: Rect) -> bool {
    area.height() <= solidcraft_theme::PANEL_INLINE_MAX_HEIGHT && area.left() - ui.ctx().content_rect().left() > 150.0
}

/// The content height the layout follows: the one row whenever the header sits beside it (the
/// panel is one row tall then, whatever its content's height), so crossing the host's inline
/// threshold changes the header's place only.
fn content_height(ui: &egui::Ui, area: Rect) -> f32 {
    if header_beside(ui, area) { ROW_HEIGHT } else { area.height() - crate::timeline_2d::canvas::SCROLLBAR_RESERVE_HEIGHT }
}

/// One run: consecutive features of one part (its row), first to last place.
struct Run {
    row: usize,
    first: usize,
    last: usize,
    text: String,
    /// The part's tag alone, shown where the whole text has no room.
    tag: String,
    /// Its inline label's full room.
    room: f32,
}

/// Where the first row drew each place and each inline label's room, for the labels.
struct Places {
    /// Each feature's place, left and right.
    xs: Vec<(f32, f32)>,
    /// Where each run's inline room starts.
    gaps: Vec<f32>,
}

/// Draws the part rows into the panel's area, laid out for its height.
pub(crate) fn part_rows(app: &mut SolveApp, ui: &mut egui::Ui) {
    crate::browser::sync_reveals(app);
    let t = Tokens::get();
    let rows = rows(app);
    let area = ui.max_rect();
    steer(app, ui, area, rows.len());
    // Held at a height (control port), the layout is that height's even before the panel takes it.
    let pinned = HEIGHT.with(|s| s.borrow().pinned);
    let h = pinned.unwrap_or_else(|| content_height(ui, area)).max(ROW_HEIGHT);
    let m = morph(h, rows.len());
    HEIGHT.with(|s| s.borrow_mut().morph = Some(m));
    let n = app.session.doc.features.len();
    let marker = app.session.doc.marker.unwrap_or(n).min(n);
    let accent = crate::workspace::tab_accent(&t, &app.ui.tab);
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let cues = crate::parts_ui::Cues::of(app, pointer);
    let tags: Vec<String> = rows.iter().map(|(part, ..)| crate::parts_ui::tag(app, *part)).collect();
    // The runs, and their labels' text and room.
    let label_font = FontId::proportional(t.font_micro);
    let mut runs: Vec<Run> = Vec::new();
    for i in 0..n {
        let Some(row) = rows.iter().position(|r| r.2.get(i).copied().unwrap_or(false)) else { continue };
        match runs.last_mut() {
            Some(run) if run.row == row && run.last + 1 == i => run.last = i,
            _ => {
                let text = format!("{} {}", tags[row], rows[row].1);
                let width = ui.painter().layout_no_wrap(text.clone(), label_font.clone(), t.text).size().x;
                runs.push(Run { row, first: i, last: i, text, tag: tags[row].clone(), room: width.min(INLINE_MAX) + 16.0 });
            }
        }
    }
    let room = m.inline_room();
    let gaps: Vec<(usize, f32)> = runs.iter().map(|r| (r.first, r.room * room)).collect();
    let label_width = m.spread * LABEL_WIDTH;
    let total = (0..rows.len()).map(|k| m.row_top(k)).fold(0.0, f32::max) + ROW_HEIGHT;
    let bar = history_bar::Bar {
        marker_tip: solidcraft_ui_text::tr("ui.history_marker_tip"),
        accent,
        drag_accent: crate::workspace::tab_accent(&t, "SKETCH"),
        marker,
        steps: n,
        floating: true,
        reorder: true,
        handles: BAR_HANDLES,
        paint_marker: false,
    };
    let from_view = super::from_view(app);
    let doc = &app.session.doc;
    let feature_of = |selection: &solidcraft_engine::Sel| feature_of_sel(doc, selection);
    let picked: HashSet<u64> = app
        .session
        .selection
        .iter()
        .filter_map(feature_of)
        .chain(app.dialog.as_ref().map(|dialog| dialog.items()).unwrap_or_default().iter().filter_map(feature_of))
        .collect();
    let bar_rows = BarRows::cached(app, ui);
    let mut actions = Vec::new();
    let mut hovered = None;
    let mut label_hover = None;
    egui::ScrollArea::vertical().id_salt("dm44_part_rows").auto_shrink([false, false]).show(ui, |ui| {
        let top = ui.max_rect().top();
        let (all, _) = ui.allocate_exact_size(vec2(area.width(), total), Sense::hover());
        // The rows' labels, coming in from the left as the rows spread.
        if m.spread > 0.01 {
            let column = Rect::from_min_size(pos2(all.left(), top), vec2(label_width, total));
            ui.scope_builder(UiBuilder::new().max_rect(column), |ui| {
                ui.set_clip_rect(column.intersect(ui.clip_rect()));
                ui.set_opacity(m.spread);
                for (k, (part, name, _)) in rows.iter().enumerate() {
                    let rect = Rect::from_min_size(pos2(column.right() - LABEL_WIDTH, top + m.row_top(k)), vec2(LABEL_WIDTH, ROW_HEIGHT));
                    if label(app, ui, rect, *part, name, &tags[k], &cues) {
                        label_hover = Some(*part);
                    }
                }
            });
            let x = all.left() + label_width;
            ui.painter().line_segment([pos2(x, all.top()), pos2(x, all.bottom())], Stroke::new(1.0, t.border.gamma_multiply(0.5 * m.spread)));
        }
        let strips = Rect::from_min_max(pos2(all.left() + label_width, all.top()), all.right_bottom());
        ui.scope_builder(UiBuilder::new().max_rect(strips), |ui| {
            // A plain wheel scrolls the bar sideways while there are no rows to scroll.
            ui.style_mut().always_scroll_the_only_direction = true;
            egui::ScrollArea::horizontal().id_salt("dm44_part_strips").auto_shrink([false, false]).show(ui, |ui| {
                let left = ui.max_rect().left();
                let gap_sum: f32 = gaps.iter().map(|g| g.1).sum();
                let joints = if crate::parts_ui::show_joints(app) { app.session.doc.assembly.joints.len() } else { 0 };
                let joint_room = if joints > 0 { 18.0 + joints as f32 * 32.0 } else { 0.0 };
                let width = (2.0 * t.space_16 + n as f32 * 32.0 + gap_sum + t.space_12 + joint_room).max(ui.max_rect().width());
                let (content, _) = ui.allocate_exact_size(vec2(width, total), Sense::hover());
                let mut places = Places { xs: vec![(0.0, 0.0); n], gaps: vec![0.0; runs.len()] };
                let mut marker_x = None;
                for (k, (part, _, mine)) in rows.iter().enumerate() {
                    let row = Rect::from_min_size(pos2(left, content.top() + m.row_top(k)), vec2(width, ROW_HEIGHT));
                    if k > 0 && m.spread > 0.01 {
                        ui.painter().line_segment([row.left_top(), row.right_top()], Stroke::new(1.0, t.border.gamma_multiply(0.25 * m.spread)));
                    }
                    let mut steps = PartSteps {
                        app: &*app,
                        rows: &bar_rows,
                        part: *part,
                        mine,
                        marker,
                        from_view,
                        picked: &picked,
                        cues: &cues,
                        gaps: &gaps,
                        places: (k == 0).then_some(&mut places),
                    };
                    let out = history_bar::strip(ui, &bar, row, row, ("dm44_strip", *part), &mut steps);
                    hovered = hovered.or(out.hovered);
                    marker_x = marker_x.or(out.marker.map(|m| m.center().x));
                    actions.extend(out.actions);
                }
                // One marker through every row, as the bar draws its own.
                if let Some(x) = marker_x {
                    let rect = Rect::from_min_max(
                        pos2(x - t.space_12 / 2.0, content.top() + m.row_top(0) + 5.0),
                        pos2(x + t.space_12 / 2.0, content.bottom() - 5.0),
                    );
                    crate::ui_kit::history_marker(ui.painter(), rect, false, accent);
                }
                // Shown joints follow the last feature in the top row, as the plain History bar has them.
                if joints > 0 {
                    let end = places.xs.iter().map(|x| x.1).fold(left + t.space_16, f32::max);
                    let row = Rect::from_min_size(pos2(left, content.top() + m.row_top(0)), vec2(width, ROW_HEIGHT));
                    let p = ui.painter().clone();
                    crate::dialogs_assembly::timeline_joints(app, ui, &p, end + 10.0, row, &HashSet::new());
                }
                // The runs' labels: inline in the bar, rising into the strip above it, fading as
                // the rows spread and their own labels come in.
                if m.spread < 0.99 {
                    let bar_top = content.top() + m.row_top(0);
                    for (j, run) in runs.iter().enumerate() {
                        let part = rows[run.row].0;
                        let (l, r) = (places.xs[run.first].0, places.xs[run.last].1);
                        let inline = Rect::from_min_size(pos2(places.gaps[j] + 4.0, bar_top + 12.0), vec2(run.room - 8.0, 16.0));
                        let above = Rect::from_min_max(pos2(l, bar_top - LABEL_STRIP + 2.0), pos2(r.max(l + 20.0), bar_top - 1.0));
                        let rect = Rect::from_min_max(inline.min.lerp(above.min, m.above), inline.max.lerp(above.max, m.above));
                        if run_label(ui, rect, run, part, m, &cues) {
                            label_hover = Some(part);
                        }
                    }
                }
            });
        });
    });
    crate::semantic_content::set_timeline_feature_hover(app, hovered);
    // A hovered chip or label lights its part in the Browser and the view.
    let chip_part = hovered.and_then(|id| app.session.doc.feature(id)).map(|f| app.session.doc.part_of(f.component));
    crate::parts_ui::chip_hover(app, chip_part.or(label_hover));
    let order: Vec<u64> = bar_rows.features.iter().map(|f| f.0).collect();
    for action in actions {
        match action {
            history_bar::Action::Select { step, modifiers } => click_feature(app, &order, step, modifiers),
            history_bar::Action::Edit(id) => app.edit_feature(id),
            history_bar::Action::Menu { step, at } => {
                if !selected_feature_ids(app).contains(&step) {
                    select_one(app, step);
                }
                crate::context_menu::open_for(app, at, crate::context_menu::Target::Timeline { feature: step });
            }
            history_bar::Action::Seek { slot, .. } => {
                let _ = app.run_heavy("timeline.roll_to", if slot >= n { json!({}) } else { json!({ "position": slot }) });
            }
            history_bar::Action::Reorder { step, slot, before } => {
                let from = app.session.doc.feature_index(step).unwrap_or(0);
                let to = if slot > from { slot - 1 } else { slot };
                if to != from || before != (from < marker) {
                    let _ = app.run_heavy("timeline.reorder", json!({ "feature": step, "position": to, "active": before }));
                }
            }
        }
    }
}

/// A run's label at `rect`: a tab inline in the bar (`above` 0), turning into a name over the run
/// with a line across its width (`above` 1); faded as the rows spread. Returns whether it is
/// hovered.
fn run_label(ui: &mut egui::Ui, rect: Rect, run: &Run, part: u64, m: Morph, cues: &crate::parts_ui::Cues) -> bool {
    let t = Tokens::get();
    let fade = 1.0 - m.spread;
    let p = ui.painter().clone();
    let dim = cues.dims(part);
    let lit = cues.lit(part) || crate::parts_ui::chip_hover_part() == Some(part);
    let ink = if dim { t.text_dim } else { t.text }.gamma_multiply(fade);
    let tab = 1.0 - m.above;
    if tab > 0.01 {
        p.rect_filled(rect, 3.0, t.panel.gamma_multiply(fade * tab));
        let edge = if lit {
            t.accent
        } else if dim {
            t.border
        } else {
            t.text_dim
        };
        p.rect_stroke(rect, 3.0, Stroke::new(1.0, edge.gamma_multiply(fade * tab)), egui::StrokeKind::Inside);
    }
    if m.above > 0.01 {
        // The run's span: a line under the name from its first chip to its last.
        let y = rect.bottom();
        let line = if lit { t.accent } else { t.text_dim.gamma_multiply(if dim { 0.45 } else { 0.8 }) };
        let stroke = Stroke::new(1.0, line.gamma_multiply(fade * m.above));
        p.line_segment([pos2(rect.left() + 2.0, y), pos2(rect.right() - 2.0, y)], stroke);
        p.line_segment([pos2(rect.left() + 2.0, y), pos2(rect.left() + 2.0, y - 4.0)], stroke);
        p.line_segment([pos2(rect.right() - 2.0, y), pos2(rect.right() - 2.0, y - 4.0)], stroke);
    }
    let font = FontId::proportional(t.font_micro);
    // The tag always shows whole; the name follows where there is room for it.
    let room = (rect.width() - 8.0).max(8.0);
    let whole = p.layout_no_wrap(run.text.clone(), font.clone(), ink).size().x;
    let tag = p.layout_no_wrap(run.tag.clone(), font.clone(), ink).size().x;
    let text = if whole <= room { run.text.clone() } else { run.tag.clone() };
    let mut job = egui::text::LayoutJob::simple(text, font, ink, room.max(tag + 1.0));
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = p.layout_job(job);
    let text_y = rect.center().y - galley.size().y / 2.0 - m.above * 2.0;
    p.galley(pos2(rect.left() + 4.0, text_y), galley, ink);
    crate::scenario::publish_handle(&format!("dm44_run:{}", run.text), rect.center());
    if fade < 0.5 {
        return false;
    }
    let response = ui.interact(rect, ui.scope_id().with(("dm44_run", run.first)), Sense::hover());
    let hovered = response.hovered();
    response.on_hover_text(format!("Part: {}", run.text));
    hovered
}

/// A part's label beside its row: its active radio, its tag and name, and its eye. A click
/// activates the part; the menu renames it or shows or hides it. Returns whether it is hovered.
fn label(app: &mut SolveApp, ui: &mut egui::Ui, rect: Rect, part: u64, name: &str, tag: &str, cues: &crate::parts_ui::Cues) -> bool {
    let t = Tokens::get();
    let p = ui.painter().clone();
    let active = part == app.session.active_component;
    let first_path = app.session.doc.first_path(part);
    let bodies = crate::browser::bodies_of_component(app, part);
    let visible = if part != 0 && !first_path.is_empty() {
        !app.session.occurrence_hidden(&first_path)
    } else {
        bodies.is_empty() || bodies.iter().any(|b| !app.session.visibility.hidden_bodies.contains(b))
    };
    let eye = Rect::from_center_size(pos2(rect.right() - 14.0, rect.center().y), vec2(22.0, ROW_HEIGHT));
    let resp = ui.interact(rect, ui.scope_id().with(("dm44_part_label", part)), Sense::click());
    let eye_resp = ui.interact(eye, ui.scope_id().with(("dm44_part_eye", part)), Sense::click());
    crate::scenario::publish_handle(&format!("part_row:{name}"), rect.center());
    let toggle = |app: &mut SolveApp| {
        if part != 0 && !first_path.is_empty() {
            let _ = app.run("browser.visibility", json!({ "visible": !visible, "paths": [first_path.clone()] }));
        } else if !bodies.is_empty() {
            let _ = app.run("browser.visibility", json!({ "items": bodies.clone(), "visible": !visible }));
        }
    };
    if eye_resp.clicked() {
        toggle(app);
    } else if resp.clicked() && !active {
        let _ = app.run("component.activate", json!({ "component": part }));
    }
    let hovered = resp.hovered() || eye_resp.hovered();
    if hovered || cues.lit(part) || crate::parts_ui::chip_hover_part() == Some(part) {
        p.rect_filled(rect, 0.0, t.hover);
    } else if active {
        p.rect_filled(rect, 0.0, t.accent.gamma_multiply(0.08));
    }
    let eye_resp = eye_resp.on_hover_text(solidcraft_ui_text::tr(if visible { "ui.hide" } else { "ui.show" }));
    let _ = eye_resp;
    let resp = resp.on_hover_text(if active { format!("{tag} {name} (active)") } else { format!("Click to activate {tag} {name}") });
    let at = resp.interact_pointer_pos().unwrap_or(rect.left_bottom());
    Menu::context(&resp, |ui| {
        if part != 0 && crate::ui_kit::menu::button(ui, solidcraft_ui_text::tr_label("Rename Component"), "rename").clicked() {
            crate::context_menu::start_rename(app, crate::context_menu::RenameWhat::Component(part), at);
            ui.close();
        }
        if crate::ui_kit::menu::button(ui, solidcraft_ui_text::tr_label("Show/Hide"), if visible { "eye" } else { "suppress" }).clicked() {
            toggle(app);
            ui.close();
        }
    });
    // The active radio, as the Browser draws it.
    let dot = pos2(rect.left() + 12.0, rect.center().y);
    p.circle_stroke(dot, 5.0, Stroke::new(1.2, if active { t.accent } else { t.text_dim }));
    if active {
        p.circle_filled(dot, 2.8, t.accent);
    }
    let color = if !visible || cues.dims(part) {
        t.text_dim.gamma_multiply(0.7)
    } else if active {
        t.text
    } else {
        t.text_dim
    };
    let left = rect.left() + 23.0;
    let right = eye.left() - 2.0;
    let mut job = egui::text::LayoutJob::default();
    job.append(tag, 0.0, egui::TextFormat::simple(FontId::monospace(t.font_small), color));
    job.append(name, 6.0, egui::TextFormat::simple(FontId::proportional(t.font_small), color));
    // A copied part edited here, or kept local, says so (DM-4.4 sync).
    if let Some(status) = crate::part_sync::status(app, part) {
        job.append(status, 6.0, egui::TextFormat::simple(FontId::proportional(t.font_micro), t.warning));
    }
    job.wrap.max_width = (right - left).max(10.0);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    job.wrap.overflow_character = Some('\u{2026}');
    let galley = p.layout_job(job);
    p.galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, color);
    let icon = Rect::from_center_size(eye.center(), vec2(14.0, 14.0));
    crate::icons::paint_icon(&p, icon, if visible { "eye" } else { "suppress" }, if visible { 0.85 } else { 0.4 });
    hovered
}

/// One part's row: its features at their places in the history, the other places left empty, with
/// each run's inline label room before it (the same in every row, so the rows line up).
struct PartSteps<'a> {
    app: &'a SolveApp,
    rows: &'a BarRows,
    part: u64,
    /// Which of the history's features are this part's.
    mine: &'a [bool],
    marker: usize,
    from_view: [Option<u64>; 2],
    picked: &'a HashSet<u64>,
    cues: &'a crate::parts_ui::Cues,
    /// Each run's first place and the room its inline label has now.
    gaps: &'a [(usize, f32)],
    /// The first row records where it drew each place and each label's room.
    places: Option<&'a mut Places>,
}

impl history_bar::Contents for PartSteps<'_> {
    fn entries(&mut self, s: &mut history_bar::Strip<'_, '_>) {
        let t = Tokens::get();
        let app = self.app;
        let sketch_states = crate::sketch_state::SketchStates::of(app);
        let results = BarResults::of(&self.rows.features, self.rows.unique_ids, &app.session.model.results);
        let lit = self.cues.lit(self.part) || crate::parts_ui::chip_hover_part() == Some(self.part);
        for at in 0..self.rows.features.len() {
            if let Some(j) = self.gaps.iter().position(|g| g.0 == at) {
                let room = self.gaps[j].1;
                let mut start = 0.0;
                s.inline(|_, _, x, _| {
                    start = x;
                    x + room
                });
                if let Some(places) = self.places.as_deref_mut() {
                    places.gaps[j] = start;
                }
            }
            let Some(feature) = self.rows.features.get(at) else { continue };
            let rect = if !self.mine.get(at).copied().unwrap_or(false) {
                // Another part's place: the same width as a chip, nothing drawn.
                s.chip(at, at + 1, false, 0, |_, _, _| 28.0)
            } else {
                let (id, name, icon, suppressed, ty, kind) = feature;
                let sketch_state = matches!(kind, TimelineKind::Sketch).then(|| sketch_states.get(*id)).flatten();
                let res = results.get(&app.session.model, at, *id);
                let rolled = at >= self.marker;
                let numbered = format!("#{} {name}", at + 1);
                let tip = || feature_tooltip(&numbered, ty, res, rolled, sketch_state);
                let rect = s.step(&history_bar::Step {
                    id: *id,
                    slot: at,
                    label: name,
                    icon,
                    icon_accent: self.rows.accents.get(at).copied().flatten(),
                    state: history_bar::StepState {
                        selected: self.picked.contains(id),
                        highlighted: self.from_view.contains(&Some(*id)) || lit,
                        rolled_back: rolled,
                        suppressed: *suppressed,
                        last_done: at + 1 == self.marker,
                    },
                    error: res.is_some_and(|r| r.error.is_some()),
                    warning: res.is_some_and(has_warning),
                    ink: sketch_state.and_then(|state| state.ink(&t)),
                    tip: &tip,
                    handle: self.rows.handles.get(at),
                });
                self.cues.after(s.painter(), rect, self.part);
                rect
            };
            if let Some(places) = self.places.as_deref_mut() {
                places.xs[at] = (rect.left(), rect.right());
            }
        }
    }
}

/// The one bar (DM-4.4) where the History bar itself shows a design with parts (docked at the
/// bottom from the left): every part's features, at their places.
pub(crate) fn one_bar(app: &SolveApp) -> bool {
    app.session.doc.has_parts()
}
