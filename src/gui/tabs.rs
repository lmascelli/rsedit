//! The tab bar in the window, drawn with egui: a panel of its own under the
//! menu bar, each tab a tab with rounded top corners in the theme's faces,
//! its label and a button that closes it, and after them a button that makes
//! a tab. The editor says which tabs there are; what a click asks goes back
//! to it as a [`TabBarAction`].
//!
//! Design: `doc/architettura-editor.typ, <barra-tab>`.
use super::paint::colors;
use eframe::egui::{
    self, Color32, CornerRadius, Margin, Pos2, Rect, Sense, Stroke, TextStyle, Vec2,
};
use rsedit_core::{Face, TabBar, TabBarAction, TabBarFaces, TabLabel, Theme};

/// The room around a tab's label, across and down.
pub(super) const PADDING: Vec2 = Vec2::new(10., 4.);

/// The side of the button that closes a tab, a square.
pub(super) const CLOSE: f32 = 16.;

/// The width kept at the right of the tabs for the button that makes one.
const NEW: f32 = 28.;

/// The points of the wheel's motion that make a line, when it counts in
/// points.
const WHEEL_LINE: f32 = 20.;

/// Shows BAR in CTX, in a panel under the menu bar's, in the faces of THEME,
/// and returns what was asked of it -- a click on a tab selects it, on its ×
/// or with the middle button closes it, the + makes one, and the wheel goes
/// along the tabs -- and where each tab was drawn, the + last. WHEEL keeps
/// the wheel's motion over the bar, in lines, until a whole one moves to the
/// tab beside.
///
/// The tabs scroll, the selected one kept in sight, when they do not fit.
pub(super) fn show_tab_bar(
    ctx: &egui::Context,
    bar: &TabBar,
    theme: &Theme,
    wheel: &mut f32,
) -> (Option<TabBarAction>, Vec<Rect>) {
    let faces = TabBarFaces::of(theme);
    let default = theme.style(Face::DEFAULT);
    let (_, mut bar_bg) = colors(theme.style(faces.bar), default, theme);
    let selected = colors(theme.style(faces.selected), default, theme);
    let other = colors(theme.style(faces.other), default, theme);
    // The status lines' faces, which a theme with none for the bar gives
    // both the row and the other tabs: the row a shade darker, so that the
    // tabs stand on it.
    if other.1 == bar_bg {
        bar_bg = bar_bg.lerp_to_gamma(Color32::BLACK, 0.3);
    }
    let mut asked = None;
    let mut drawn = Vec::with_capacity(bar.tabs.len() + 1);
    let panel = egui::TopBottomPanel::top("tab-bar")
        .show_separator_line(false)
        .frame(egui::Frame::NONE.fill(bar_bg).inner_margin(Margin {
            left: 4,
            right: 4,
            top: 4,
            bottom: 0,
        }))
        .show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.;
                egui::ScrollArea::horizontal()
                    .id_salt("tabs")
                    .scroll_source(egui::scroll_area::ScrollSource::NONE)
                    .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
                    .max_width((ui.available_width() - NEW).max(0.))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.;
                            for tab in &bar.tabs {
                                let colours = if tab.selected { selected } else { other };
                                let (action, rect) = show_tab(ui, tab, colours);
                                asked = asked.or(action);
                                drawn.push(rect);
                            }
                        });
                    });
                let new = ui
                    .add(
                        egui::Button::new(egui::RichText::new("+").color(other.0).strong())
                            .frame(false),
                    )
                    .on_hover_text("New tab");
                drawn.push(new.rect);
                if new.clicked() {
                    asked = Some(TabBarAction::New);
                }
            });
        });
    let over = ctx
        .input(|i| i.pointer.hover_pos())
        .is_some_and(|at| panel.response.rect.contains(at));
    if over {
        let lines: f32 = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|event| match event {
                    egui::Event::MouseWheel { unit, delta, .. } => Some(match unit {
                        egui::MouseWheelUnit::Point => delta.y / WHEEL_LINE,
                        egui::MouseWheelUnit::Line => delta.y,
                        egui::MouseWheelUnit::Page => delta.y,
                    }),
                    _ => None,
                })
                .sum()
        });
        *wheel += lines;
        if wheel.abs() >= 1. {
            // Up goes back along the bar, as it goes back in the text.
            let step = if *wheel > 0. { -1 } else { 1 };
            *wheel = 0.;
            asked = asked.or_else(|| bar.beside(step).map(TabBarAction::Select));
        }
    } else {
        *wheel = 0.;
    }
    (asked, drawn)
}

/// Shows TAB in UI, in its foreground and background COLOURS: its label,
/// trimmed, and its button that closes it, the selected tab underlined in
/// its foreground and kept in sight; pointing at it says its name and the
/// buffer of its window with focus. Returns what a click on it asks, and
/// where it was drawn.
fn show_tab(
    ui: &mut egui::Ui,
    tab: &TabLabel,
    (fg, bg): (Color32, Color32),
) -> (Option<TabBarAction>, Rect) {
    let font = TextStyle::Button.resolve(ui.style());
    let mut job = egui::text::LayoutJob::simple_singleline(tab.text.trim().to_owned(), font, fg);
    job.wrap.max_width = (ui.clip_rect().width() - 2.5 * PADDING.x - CLOSE).clamp(32., 220.);
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    let galley = ui.painter().layout_job(job);
    let size = Vec2::new(
        PADDING.x * 2. + galley.size().x + PADDING.x / 2. + CLOSE,
        PADDING.y * 2. + galley.size().y.max(CLOSE),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    // After the tab, so that a click on the button is the button's.
    let close_rect = Rect::from_center_size(
        Pos2::new(rect.right() - PADDING.x - CLOSE / 2., rect.center().y),
        Vec2::splat(CLOSE),
    );
    let close = ui.interact(close_rect, response.id.with("close"), Sense::click());

    let hovered = response.hovered() || close.hovered();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    let fill = if !tab.selected && hovered {
        bg.lerp_to_gamma(fg, 0.12)
    } else {
        bg
    };
    let painter = ui.painter();
    let corners = CornerRadius {
        nw: 6,
        ne: 6,
        sw: 0,
        se: 0,
    };
    painter.rect_filled(rect, corners, fill);
    if tab.selected {
        let line = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - 2.), rect.right_bottom());
        painter.rect_filled(line, 0., fg);
    }
    let text_at = Pos2::new(
        rect.left() + PADDING.x,
        rect.center().y - galley.size().y / 2.,
    );
    painter.galley(text_at, galley, fg);
    if close.hovered() {
        painter.rect_filled(close_rect, 3., fg.gamma_multiply(0.2));
    }
    let mark = if tab.selected || hovered {
        fg
    } else {
        fg.gamma_multiply(0.5)
    };
    let arm = CLOSE / 4.;
    let center = close_rect.center();
    for (from, to) in [
        (Vec2::new(-arm, -arm), Vec2::new(arm, arm)),
        (Vec2::new(-arm, arm), Vec2::new(arm, -arm)),
    ] {
        painter.line_segment([center + from, center + to], Stroke::new(1.5_f32, mark));
    }

    if tab.selected {
        response.scroll_to_me(None);
    }
    let response = response.on_hover_text(format!("{}: {}", tab.name, tab.buffer));
    let close = close.on_hover_text(format!("Close tab {}", tab.name));
    let asked = if close.clicked() || close.middle_clicked() || response.middle_clicked() {
        Some(TabBarAction::Close(tab.tab))
    } else if response.clicked() {
        Some(TabBarAction::Select(tab.tab))
    } else {
        None
    };
    (asked, rect)
}
