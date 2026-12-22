use super::{Palette, action};
use crate::sync::Record;
use cpui::{IconName as Icon, Key, Response, Shortcut, Ui};

#[derive(Clone, Copy, PartialEq)]
pub enum MailAction {
    Reply,
    ReplyAll,
    Forward,
    Read(bool),
    Star(bool),
    Remind,
    CompleteReminder(i64),
    Tags,
    Organize,
    Contacts,
    Files,
    Pin(bool),
    PinFirst,
    Archive,
    Restore,
    Trash,
    Delete,
    Junk,
}

#[derive(Clone, Copy)]
pub struct MailActions<'a> {
    pub record: &'a Record,
    pub pinned: bool,
    pub due: Option<&'a crate::reminders::Reminder>,
}

pub(super) fn filled_star(fill: cpui::Color, stroke: cpui::Color) -> cpui::Bitmap {
    thread_local! {
        static CACHE: std::cell::RefCell<Option<((cpui::Color, cpui::Color), cpui::Bitmap)>> = const { std::cell::RefCell::new(None) };
    }
    CACHE.with_borrow_mut(|cached| {
        if let Some((colors, bitmap)) = cached
            && *colors == (fill, stroke)
        {
            return bitmap.clone();
        }
        // Sample the 24-unit star from the design at 2x, matching stroke-width: 2 and
        // paint-order: stroke fill with rounded joins.
        let points = [
            (12.0_f64, 2.0),
            (15.1, 8.4),
            (22.2, 9.4),
            (17.1, 14.4),
            (18.3, 21.4),
            (12., 18.),
            (5.7, 21.4),
            (6.9, 14.4),
            (1.8, 9.4),
            (8.9, 8.4),
            (12., 2.),
        ];
        let to_rgb = |c: cpui::Color| [c.r, c.g, c.b].map(f64::from);
        let fill_rgb = to_rgb(fill);
        let stroke_rgb = to_rgb(stroke);
        let stroke_radius = 1.0_f64;
        let aa = 0.5_f64;
        let mut pixels = Vec::with_capacity(48 * 48 * 4);
        for row in 0..48 {
            let y = (f64::from(row) + 0.5) / 2.;
            for column in 0..48 {
                let x = (f64::from(column) + 0.5) / 2.;
                let mut inside = false;
                let mut min_dist_sq = f64::INFINITY;
                for edge in points.windows(2) {
                    let (x1, y1) = edge[0];
                    let (x2, y2) = edge[1];
                    if (y1 > y) != (y2 > y) && x < x1 + (x2 - x1) * (y - y1) / (y2 - y1) {
                        inside = !inside;
                    }
                    let dx = x2 - x1;
                    let dy = y2 - y1;
                    let t = (((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    let px = x1 + t * dx - x;
                    let py = y1 + t * dy - y;
                    min_dist_sq = min_dist_sq.min(px * px + py * py);
                }
                let signed = if inside {
                    -min_dist_sq.sqrt()
                } else {
                    min_dist_sq.sqrt()
                };
                let fill_a = ((0. - signed) / aa + 0.5).clamp(0., 1.);
                let outer_a = ((stroke_radius - signed) / aa + 0.5).clamp(0., 1.);
                let out_a = fill_a + outer_a * (1. - fill_a);
                if out_a <= 0. {
                    pixels.extend_from_slice(&[0, 0, 0, 0]);
                    continue;
                }
                for channel in 0..3 {
                    let premul =
                        fill_rgb[channel] * fill_a + stroke_rgb[channel] * outer_a * (1. - fill_a);
                    pixels.push(((premul / out_a) * 255.).round().clamp(0., 255.) as u8);
                }
                pixels.push((out_a * 255.).round().clamp(0., 255.) as u8);
            }
        }
        let bitmap = cpui::Bitmap::from_rgba(48, 48, pixels).expect("48 by 48 RGBA");
        *cached = Some(((fill, stroke), bitmap.clone()));
        bitmap
    })
}

const STAR_POP_SECONDS: f32 = 0.22;

fn star_scale(progress: f32) -> f32 {
    let p = progress.clamp(0.0, 1.0);
    if p < 0.45 {
        let t = p / 0.45;
        let eased = 1.0 - (1.0 - t) * (1.0 - t);
        0.80 + 0.36 * eased
    } else {
        let t = (p - 0.45) / 0.55;
        let eased = 1.0 - (1.0 - t) * (1.0 - t);
        1.16 - 0.16 * eased
    }
}

fn transparent_icon() -> cpui::Bitmap {
    thread_local! {
        static BLANK: cpui::Bitmap = cpui::Bitmap::from_rgba(1, 1, vec![0; 4]).expect("1 by 1 RGBA");
    }
    BLANK.with(Clone::clone)
}

pub(super) fn star_button(
    ui: &mut Ui<'_>,
    key: Option<i64>,
    starred: bool,
    writable: bool,
    small: bool,
) -> bool {
    let mut theme = ui.theme();
    let palette = Palette::for_theme(theme);
    let (slot, font, base) = if small {
        (18., 14., 16.)
    } else {
        (30., 19., 21.)
    };
    // Key by message id when a container is reused (as in the reader), so switching from an
    // unstarred message to a starred one starts at rest instead of replaying the pop.
    let motion = cpui::Motion::new(if starred { STAR_POP_SECONDS } else { 0. }).linear();
    let progress = ui.animate_with(("star-pop", key), if starred { 1. } else { 0. }, motion);
    let scale = if starred { star_scale(progress) } else { 1. };
    let draw = base * scale;
    // CPUI sizes the icon two logical pixels above the button font.
    if small {
        theme.control_height_sm = slot;
        theme.font_size_sm = font;
    } else {
        theme.control_height = slot;
        theme.font_size = font;
    }
    let icon: cpui::IconSource = if starred {
        cpui::IconSource::Bitmap(transparent_icon())
    } else {
        theme.foreground = theme.muted_foreground;
        Icon::Star.into()
    };
    let label = if !writable {
        crate::i18n::label!("star-locked")
    } else if starred {
        crate::i18n::label!("remove-star")
    } else {
        crate::i18n::label!("add-star")
    };
    ui.stack().w(slot).h(slot).center().children(|ui| {
        if starred {
            let star = filled_star(palette.star, palette.star_stroke);
            // CPUI clamps negative free space in a stack to 0, so shift oversized frames back
            // by half the overflow to keep the pop centered without widening the slot.
            let shift = (slot - draw).min(0.) * 0.5;
            let alpha = if writable { 1. } else { theme.disabled_opacity };
            ui.row()
                .size(draw, draw)
                .offset(shift, shift)
                .opacity(alpha)
                .children(|ui| {
                    ui.image(&star).size(draw, draw);
                });
            // Keep the button on top so clicks and tooltips always hit it; use a translucent
            // hover/press fill so the filled star remains vivid underneath.
            theme.muted = theme.foreground.alpha(0.06);
        }
        ui.with_theme(theme, |ui| {
            let button = ui
                .button(label)
                .icon(icon)
                .icon_only()
                .ghost()
                .disabled(!writable)
                .tooltip(label);
            let button = if small { button.small() } else { button };
            button.clicked()
        })
    })
}

impl MailActions<'_> {
    pub fn headline(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let r = self.record;
        let palette = Palette::for_theme(ui.theme());
        if star_button(ui, Some(r.key), r.starred, r.star_writable, false) {
            return Some(MailAction::Star(!r.starred));
        }
        if !r.junk && !r.trash {
            let mut theme = ui.theme();
            if r.reminder.is_some() {
                theme.foreground = palette.accent;
            }
            if ui.with_theme(theme, |ui| {
                action(ui, Icon::Bell, crate::i18n::label!("remind-later"))
            }) {
                return Some(MailAction::Remind);
            }
        }
        None
    }

    pub fn filing(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let r = self.record;
        let restore = r.junk || r.trash;
        let (icon, label) = if restore {
            (
                Icon::Inbox,
                if r.junk {
                    crate::i18n::label!("not-junk")
                } else {
                    crate::i18n::label!("restore-mail")
                },
            )
        } else {
            (Icon::Archive, crate::i18n::label!("archive"))
        };
        let mut chosen = None;
        if !(restore && r.restoring) && action(ui, icon, label) {
            chosen = Some(if restore {
                MailAction::Restore
            } else {
                MailAction::Archive
            });
        }
        if action(
            ui,
            Icon::Trash,
            if r.trash {
                crate::i18n::label!("delete-permanently")
            } else {
                crate::i18n::label!("move-to-trash")
            },
        ) {
            chosen = Some(if r.trash {
                MailAction::Delete
            } else {
                MailAction::Trash
            });
        }
        chosen
    }

    pub fn organize(self, ui: &mut Ui<'_>) -> Option<MailAction> {
        let trigger = ui
            .button(crate::i18n::label!("organize"))
            .ghost()
            .icon(Icon::Tag)
            .icon_only()
            .tooltip(crate::i18n::label!("organize"))
            .response();
        ui.dropdown_menu(&trigger)
            .children(|ui| self.items(ui, false, false))
            .flatten()
    }

    pub fn context(self, ui: &mut Ui<'_>, row: &Response) -> Option<MailAction> {
        let popup = ("mail-actions", self.record.key);
        if row.focused()
            && ui.input().preedit.is_empty()
            && ui.shortcut_pressed(Shortcut::new(Key::F10).shift())
        {
            ui.open_dialog(popup);
        }
        if ui.is_dialog_open(popup) {
            return ui
                .dialog(popup)
                .title(crate::i18n::label!("message-actions"))
                .children(|ui| {
                    let selected = ui
                        .scroll()
                        .w_fill()
                        .max_h(390)
                        .gap(2)
                        .children(|ui| self.items(ui, true, true));
                    if selected.is_some() {
                        ui.close_dialog(popup);
                    }
                    selected
                })
                .flatten();
        }
        ui.context_menu(row)
            .children(|ui| self.items(ui, true, false))
            .flatten()
    }

    fn items(self, ui: &mut Ui<'_>, context: bool, keyboard: bool) -> Option<MailAction> {
        use MailAction::*;
        let mut selected = None;
        let r = self.record;
        let separator = |ui: &mut Ui<'_>| {
            if keyboard {
                ui.row().w_fill().py(2).children(super::rule);
            } else {
                ui.menu_separator();
            }
        };
        let mut item = |ui: &mut Ui<'_>, label: &str, act| {
            let locked = matches!(act, Star(_)) && !r.star_writable;
            let label = if locked {
                crate::i18n::label!("star-locked")
            } else {
                label
            };
            let clicked = if keyboard {
                ui.button(label)
                    .small()
                    .ghost()
                    .w_fill()
                    .disabled(locked)
                    .clicked()
            } else {
                ui.menu_item(label).disabled(locked).clicked()
            };
            if clicked {
                selected = Some(act);
            }
        };
        if context {
            item(ui, crate::i18n::label!("reply"), Reply);
            item(ui, crate::i18n::label!("reply-all"), ReplyAll);
            item(ui, crate::i18n::label!("forward"), Forward);
            separator(ui);
            item(
                ui,
                if r.unread {
                    crate::i18n::label!("mark-as-read")
                } else {
                    crate::i18n::label!("mark-as-unread")
                },
                Read(r.unread),
            );
            item(
                ui,
                if r.starred {
                    crate::i18n::label!("remove-star")
                } else {
                    crate::i18n::label!("add-star")
                },
                Star(!r.starred),
            );
            if !r.junk && !r.trash {
                item(ui, crate::i18n::label!("remind-later"), Remind);
            }
            separator(ui);
        }
        item(ui, crate::i18n::label!("tags-priority"), Tags);
        item(ui, crate::i18n::label!("move-bulk-actions"), Organize);
        separator(ui);
        item(ui, crate::i18n::label!("contact-mail"), Contacts);
        item(ui, crate::i18n::label!("contact-files"), Files);
        if !context {
            separator(ui);
            item(
                ui,
                if self.pinned {
                    crate::i18n::label!("unpin")
                } else {
                    crate::i18n::label!("pin-favorite")
                },
                Pin(!self.pinned),
            );
            if self.pinned {
                item(ui, crate::i18n::label!("pin-to-top"), PinFirst);
            }
        } else {
            separator(ui);
            if !r.trash && !r.junk {
                item(ui, crate::i18n::label!("archive"), Archive);
            } else if !r.restoring {
                item(ui, crate::i18n::label!("move-to-inbox"), Restore);
            }
            if r.trash {
                item(ui, crate::i18n::label!("delete-permanently"), Delete);
            } else {
                item(ui, crate::i18n::label!("move-to-trash"), Trash);
            }
        }
        selected
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui::App;
    use cpui_test::{Harness, Role, Setup};
    use std::time::Duration;

    fn rgb_hex(bitmap: &cpui::Bitmap, x: u32, y: u32) -> ([u8; 3], u8) {
        let (width, _) = bitmap.size();
        let offset = ((y * width + x) * 4) as usize;
        let px = &bitmap.rgba()[offset..offset + 4];
        ([px[0], px[1], px[2]], px[3])
    }

    struct StarFixture {
        key: Option<i64>,
        starred: bool,
        writable: bool,
        small: bool,
    }

    impl App for StarFixture {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            ui.row().p(16).children(|ui| {
                if star_button(ui, self.key, self.starred, self.writable, self.small) {
                    self.starred = !self.starred;
                }
            });
        }
    }

    fn star_bounds(h: &Harness<StarFixture>) -> Option<(usize, usize, usize, usize, usize)> {
        let frame = h.snapshot();
        let (mut min_x, mut max_x, mut min_y, mut max_y) = (usize::MAX, 0usize, usize::MAX, 0usize);
        let mut area = 0usize;
        for y in 0..frame.height as usize {
            for x in 0..frame.width as usize {
                let p = frame.pixels[y * frame.width as usize + x] & 0xffffff;
                let (r, g, b) = ((p >> 16) & 0xff, (p >> 8) & 0xff, p & 0xff);
                // Detect star fill/rim pixels (#f5c518 / #b47b00) against the white background.
                if r > b + 25 && g > b + 18 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                    area += 1;
                }
            }
        }
        (area > 0).then_some((min_x, max_x, min_y, max_y, area))
    }

    fn bounds_size(bounds: (usize, usize, usize, usize, usize)) -> (usize, usize, usize) {
        (bounds.1 - bounds.0 + 1, bounds.3 - bounds.2 + 1, bounds.4)
    }

    #[test]
    fn star_scale_curve_starts_small_peaks_and_settles() {
        assert!((star_scale(-1.0) - 0.80).abs() < 1e-4);
        assert!((star_scale(0.0) - 0.80).abs() < 1e-4);
        assert!((star_scale(0.45) - 1.16).abs() < 1e-4);
        assert!((star_scale(1.0) - 1.00).abs() < 1e-4);
        assert!((star_scale(2.0) - 1.00).abs() < 1e-4);
    }

    #[test]
    fn star_button_pops_on_star_keeps_slot_and_skips_initial_or_switched_messages() {
        for small in [true, false] {
            let slot = if small { 18.0 } else { 30.0 };
            let mut h = Harness::with(
                Setup::new()
                    .size(80, 80)
                    .motion(true)
                    .theme(Palette::theme(false)),
                StarFixture {
                    key: Some(1),
                    starred: false,
                    writable: true,
                    small,
                },
            );
            h.settle();
            let initial_rect = h.get(Role::Button, crate::i18n::label!("add-star")).rect();
            assert_eq!((initial_rect.w, initial_rect.h), (slot, slot));
            assert!(star_bounds(&h).is_none());

            let out = h.click(Role::Button, crate::i18n::label!("add-star"));
            assert!(h.app.starred);
            assert!(out.repaint, "starring should start pop animation");
            let start_rect = h
                .get(Role::Button, crate::i18n::label!("remove-star"))
                .rect();
            assert_eq!(start_rect, initial_rect);
            let start = star_bounds(&h).expect("filled star visible at start");

            let _ = h.advance(Duration::from_millis(99));
            let peak_rect = h
                .get(Role::Button, crate::i18n::label!("remove-star"))
                .rect();
            assert_eq!(peak_rect, initial_rect);
            let peak = star_bounds(&h).expect("filled star visible at peak");
            // Centered even when the peak slightly overflows the small 18x18 slot.
            let slot_cx = initial_rect.x + initial_rect.w * 0.5;
            let slot_cy = initial_rect.y + initial_rect.h * 0.5;
            let peak_cx = (peak.0 + peak.1 + 1) as f32 * 0.5;
            let peak_cy = (peak.2 + peak.3 + 1) as f32 * 0.5;
            assert!(
                (peak_cx - slot_cx).abs() <= 1.0 && (peak_cy - slot_cy).abs() <= 1.0,
                "peak star should stay centered: slot=({slot_cx},{slot_cy}), star=({peak_cx},{peak_cy})"
            );

            let settled = h.settle();
            assert!(!settled.repaint);
            let rest = star_bounds(&h).expect("filled star visible at rest");
            let (start_w, start_h, start_area) = bounds_size(start);
            let (peak_w, peak_h, peak_area) = bounds_size(peak);
            let (rest_w, rest_h, rest_area) = bounds_size(rest);
            assert!(
                start_w < rest_w && start_h < rest_h && start_area < rest_area,
                "expected shrink at start: {start:?} vs {rest:?}"
            );
            assert!(
                peak_w >= rest_w && peak_h >= rest_h && peak_area > rest_area,
                "expected overshoot at peak: {peak:?} vs {rest:?}"
            );
            if !small {
                assert!(
                    peak_w > rest_w && peak_h > rest_h,
                    "expected larger headline star at peak: {peak:?} vs {rest:?}"
                );
            }

            // Clicking directly on the filled star unstars immediately without reverse animation.
            h.click_at((
                initial_rect.x + initial_rect.w * 0.5,
                initial_rect.y + initial_rect.h * 0.5,
            ));
            assert!(!h.app.starred);
            assert!(star_bounds(&h).is_none());
            // Let the button's own hover fade settle before checking message-switch repaint.
            h.settle();

            // Switching to a different already-starred message skips the pop animation.
            h.app.key = Some(2);
            h.app.starred = true;
            let switched = h.frame();
            assert!(!switched.repaint, "message switch must not animate");
            assert_eq!(bounds_size(star_bounds(&h).unwrap()), bounds_size(rest));
        }
    }

    #[test]
    fn star_button_respects_reduced_motion_and_disabled_dimming() {
        let mut reduced = Palette::theme(false);
        reduced.motion = 0.0;
        let mut h = Harness::with(
            Setup::new().size(80, 80).motion(true).theme(reduced),
            StarFixture {
                key: Some(7),
                starred: false,
                writable: true,
                small: false,
            },
        );
        h.settle();
        let out = h.click(Role::Button, crate::i18n::label!("add-star"));
        assert!(h.app.starred);
        assert!(!out.repaint, "reduced motion must not animate");
        let rest = star_bounds(&h).expect("filled star visible");
        assert!(bounds_size(rest).0 >= 18);

        // Disabled starred message dims the star bitmap and ignores clicks.
        let mut h_locked = Harness::with(
            Setup::new().size(80, 80).theme(Palette::theme(false)),
            StarFixture {
                key: Some(8),
                starred: true,
                writable: false,
                small: true,
            },
        );
        h_locked.settle();
        let frame = h_locked.snapshot();
        let has_full_yellow = frame.pixels.iter().any(|&p| (p & 0xffffff) == 0xf5c518);
        assert!(!has_full_yellow, "read-only starred icon should be dimmed");
        assert!(
            h_locked
                .get(Role::Button, crate::i18n::label!("star-locked"))
                .node
                .is_disabled()
        );
    }

    #[test]
    fn filled_star_matches_light_dark_and_cache_key() {
        let light = Palette::for_theme(Palette::theme(false));
        let dark = Palette::for_theme(Palette::theme(true));
        assert_eq!(light.star, cpui::Color::hex(0xf5c518));
        assert_eq!(light.star_stroke, cpui::Color::hex(0xb47b00));
        assert_eq!(dark.star, cpui::Color::hex(0xffd43b));
        assert_eq!(dark.star_stroke, cpui::Color::hex(0xffd43b));

        let light_star = filled_star(light.star, light.star_stroke);
        assert_eq!(rgb_hex(&light_star, 0, 0).1, 0);
        assert_eq!(rgb_hex(&light_star, 24, 24), ([0xf5, 0xc5, 0x18], 255));
        let has_light_stroke = light_star
            .rgba()
            .chunks_exact(4)
            .any(|p| p[3] == 255 && p[0] == 0xb4 && p[1] == 0x7b && p[2] == 0x00);
        assert!(has_light_stroke, "light star should include #b47b00 rim");

        let dark_star = filled_star(dark.star, dark.star_stroke);
        assert_eq!(rgb_hex(&dark_star, 24, 24), ([0xff, 0xd4, 0x3b], 255));
        let has_only_yellow_opaque = dark_star
            .rgba()
            .chunks_exact(4)
            .all(|p| p[3] == 0 || (p[0] == 0xff && p[1] == 0xd4 && p[2] == 0x3b));
        assert!(
            has_only_yellow_opaque,
            "dark star should use uniform #ffd43b fill and stroke"
        );

        let same_fill_other_stroke = filled_star(light.star, cpui::Color::hex(0x000000));
        assert_ne!(light_star, same_fill_other_stroke);
    }
}
