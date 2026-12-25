use super::mail_actions::{MailAction, MailActions};
use super::{
    Artwork, Banner, FocusSource, MailLayout, Palette, account, action, remote::RemoteImages, rule,
};
use crate::mail::attachment::Attachment;
use crate::mail::{
    Letter,
    document::{Block, Image, ImageSize, TextAlign},
};
use cpui::{Align, IconName, Key, Rect, Response, Theme, Ui};
use std::collections::HashSet;
use url::Url;

/// The paragraphs of the body. Only those near view are laid out: shaping every paragraph took
/// most of each frame of a long mail. The others stand in at the height they had, so the page
/// keeps its length and the mail scrolls as it did.
#[derive(Default)]
pub(super) struct Body {
    /// The message its heights were taken at: the address and length of its bytes, its number
    /// of paragraphs, the remote images shown, the width and the zoom.
    taken: (usize, usize, usize, usize, f32, f32),
    /// What each paragraph took when it was last laid out, by its place in the document.
    heights: Vec<Option<f32>>,
    /// The scroll area of the pass before, and the offset that pass laid it out at.
    area: Option<Response>,
    offset: f32,
    /// This pass: where the top of the area is in the layout of the pass before, how tall the
    /// area is, and whether that layout was of this mail, so that it tells where its
    /// paragraphs are.
    plan: (f32, f32, bool),
}

/// The room above the mail in its scroll area.
const LEAD: f32 = 8.;

/// A mark of no size. Its rectangle is where the pass before laid out what it stands at, which
/// is what the next pass decides by: a scroll area itself has none to give.
fn mark(ui: &mut Ui<'_>) -> Response {
    ui.column().w(1).h(0).children_with_response(|_| ()).1
}

impl Body {
    /// Starts a pass over the paragraphs of `mail` in an area `width` wide at `zoom`, below
    /// `origin`, the mark at the head of the scroll area's content.
    fn start(
        &mut self,
        ui: &Ui<'_>,
        mail: &Letter,
        width: f32,
        zoom: f32,
        images: usize,
        origin: Rect,
    ) {
        let offset = self.area.map_or(0., |area| ui.scroll_offset(&area));
        let taken = (
            mail.raw.as_ptr() as usize,
            mail.raw.len(),
            mail.document.0.len(),
            images,
            width,
            zoom,
        );
        // Another mail, width or zoom lays every paragraph out again, to measure it.
        if self.taken != taken {
            self.taken = taken;
            self.heights = vec![None; mail.document.0.len()];
            self.area = None;
        }
        let room = self
            .area
            .and_then(|area| ui.scroll_metrics(&area))
            .map_or(0., |m| m.viewport);
        // The layout of the pass before tells where the paragraphs are only once the area has
        // a size. The marks are window positions, moved by what it was scrolled then.
        let (view, known) = if room > 0. {
            (origin.y - LEAD + self.offset, true)
        } else {
            (0., false)
        };
        self.offset = offset;
        self.plan = (view, room, known);
    }

    /// Places the paragraph `index`: laid out where it is near view, and as room of its own
    /// height elsewhere.
    pub(super) fn paragraph(
        &mut self,
        ui: &mut Ui<'_>,
        index: usize,
        render: impl FnOnce(&mut Ui<'_>),
    ) {
        let (view, room, known) = self.plan;
        let height = self.heights[index];
        ui.key(("paragraph", index), |ui| {
            ui.column().w_fill().children(|ui| {
                let top = ui.key("top", mark).rect();
                // A screen beyond the area is laid out too, for the scroll to come into.
                let near = |h: f32| top.y < view + room * 2. && top.y + h > view - room;
                // A paragraph the pass before did not lay out has no place yet, and one never
                // laid out has no height: one in a quote just opened, or of a mail just shown.
                // It is laid out.
                let stands = height.filter(|h| known && top.w == 1. && !near(*h));
                if let Some(h) = stands {
                    ui.row().w_fill().h(h);
                } else {
                    render(ui);
                }
                let bottom = ui.key("bottom", mark).rect();
                // Room is not measured. Far from view the difference of its marks wavers by a
                // hair from one pass to the next, and each change would lay the area out again.
                if known && stands.is_none() && top.w == 1. && bottom.w == 1. {
                    self.heights[index] = Some(bottom.y - top.y);
                }
            });
        });
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum FindOrigin {
    Search,
    List,
    Toolbar,
}

#[derive(Default)]
enum FindState {
    #[default]
    Closed,
    Open(FindOrigin),
    Restoring(FindOrigin, FocusSource),
}

#[derive(Default)]
pub struct Reader {
    details: bool,
    pub focus_summary: bool,
    pub more_open: bool,
    pub no_accounts: bool,
    raw: bool,
    find_state: FindState,
    focus_find: bool,
    find_editing: bool,
    query: String,
    hit: usize,
    jump_to_hit: bool,
    pub zoom: i32,
    remote: RemoteImages,
    junk: bool,
    block_remote: bool,
    expanded_quotes: HashSet<usize>,
    plain: bool,
    destination: Option<Url>,
    body: Body,
}

pub enum Command {
    Mail(MailAction),
    Back,
    Reply,
    ReplyAll,
    Forward,
    DownloadComplete,
    Visit(Url),
    Save(Vec<Attachment>),
    Open(Attachment),
}

fn luminance(color: cpui::Color) -> f32 {
    let linear = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    linear(color.r) * 0.2126 + linear(color.g) * 0.7152 + linear(color.b) * 0.0722
}

fn contrast(a: cpui::Color, b: cpui::Color) -> f32 {
    let la = luminance(a);
    let lb = luminance(b);
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn ink_for(bg: cpui::Color, theme: cpui::Theme) -> cpui::Color {
    if contrast(theme.foreground, bg) >= 4.5 {
        return theme.foreground;
    }
    let dark = cpui::Color::hex(0x1f2328);
    let light = cpui::Color::hex(0xf8fafc);
    if contrast(dark, bg) >= contrast(light, bg) {
        dark
    } else {
        light
    }
}

fn readable_on(rgb: u32, bg: cpui::Color, fallback: cpui::Color) -> cpui::Color {
    let color = cpui::Color::hex(rgb);
    if contrast(color, bg) >= 4.5 {
        color
    } else {
        fallback
    }
}

fn fit_image((bw, bh): (u32, u32), spec: ImageSize, avail: f32) -> (f32, f32) {
    if bw == 0 || bh == 0 || avail <= 0.0 {
        return (0.0, 0.0);
    }
    let (bw, bh) = (bw as f32, bh as f32);
    let (mut w, mut h) = match (spec.width, spec.height) {
        (Some(w), Some(h)) => (w, h),
        (Some(w), None) => (w, w * bh / bw),
        (None, Some(h)) => (h * bw / bh, h),
        (None, None) => (bw, bh),
    };
    if let Some(mw) = spec.max_width
        && w > mw
        && w > 0.0
    {
        let scale = mw / w;
        w *= scale;
        h *= scale;
    }
    if let Some(mh) = spec.max_height
        && h > mh
        && h > 0.0
    {
        let scale = mh / h;
        w *= scale;
        h *= scale;
    }
    if w > avail && w > 0.0 {
        let scale = avail / w;
        w *= scale;
        h *= scale;
    }
    (w.max(0.0), h.max(0.0))
}

fn recipient_summary(mail: &Letter) -> String {
    let mut summary = if mail.recipient.is_empty() {
        crate::i18n::label!("details").to_owned()
    } else if mail.cc.is_empty()
        && !mail.recipient.contains(", ")
        && mail.recipient.chars().count() <= 18
    {
        format!("{}  {}", crate::i18n::label!("to"), mail.recipient)
    } else {
        crate::i18n::message("recipients-summary")
            .arg("label", crate::i18n::label!("to"))
            .arg("count", mail.recipient.split(", ").count())
            .to_string()
    };
    if !mail.cc.is_empty() {
        summary.push_str(" · ");
        summary.push_str(
            &crate::i18n::message("recipients-summary")
                .arg("label", crate::i18n::label!("cc"))
                .arg("count", mail.cc.split(", ").count())
                .to_string(),
        );
    }
    summary
}

fn contact_menu(ui: &mut Ui<'_>, address: &str) -> Option<MailAction> {
    let contact = ui
        .button(crate::i18n::label!("contact-menu"))
        .small()
        .ghost()
        .icon(IconName::ChevronDown)
        .icon_only()
        .tooltip(crate::i18n::label!("contact-menu"))
        .response();
    let mut action = None;
    ui.dropdown_menu(&contact).children(|ui| {
        if ui.menu_item(crate::i18n::label!("contact-mail")).clicked() {
            action = Some(MailAction::Contacts);
        }
        if ui.menu_item(crate::i18n::label!("contact-files")).clicked() {
            action = Some(MailAction::Files);
        }
        if ui.menu_item(crate::i18n::label!("copy-address")).clicked() {
            ui.copy_text(address);
        }
    });
    action
}

fn sender_line(
    ui: &mut Ui<'_>,
    mail: &Letter,
    width: f32,
    with_contact: bool,
) -> Option<MailAction> {
    const TIME_GAP: f32 = 8.;
    const GAP: f32 = 7.;
    let theme = ui.theme();
    let time = mail
        .date
        .split_whitespace()
        .nth(4)
        .map(|t| t.get(..5).unwrap_or(t));
    let time_width = time.map_or(0., |t| {
        ui.font_system()
            .measure(cpui::Font::ui(theme.text_size(11.5)), t)
            .ceil()
            + TIME_GAP
    });
    let available = width - time_width;
    let has_name = !mail.name.is_empty() && mail.name != mail.address;
    let mut action = None;
    ui.row()
        .w_fill()
        .items_start()
        .gap(TIME_GAP)
        .children(|ui| {
            ui.flow()
                .w_fill()
                .gap_x(GAP)
                .gap_y(2)
                .items_center()
                .children(|ui| {
                    // Give unbroken names and addresses an explicit width so CPUI can wrap them.
                    let title_font =
                        cpui::Font::ui(theme.text_size(14)).weight(cpui::FontWeight::SEMIBOLD);
                    if has_name {
                        let name_width = ui.font_system().measure(title_font, &mail.name).ceil();
                        ui.text(&mail.name)
                            .w(name_width.min(available))
                            .font_semibold()
                            .text_size(14)
                            .tooltip(&mail.name);
                    }
                    if mail.address.is_empty() {
                        return;
                    }
                    let menu_width = if with_contact {
                        theme.control_height_sm + GAP
                    } else {
                        0.
                    };
                    let max_width = available - menu_width;
                    ui.row().gap(GAP).items_center().children(|ui| {
                        if has_name {
                            let address = format!("<{}>", mail.address);
                            let font = cpui::Font::ui(theme.text_size(12));
                            let width = ui.font_system().measure(font, &address).ceil();
                            ui.text(address)
                                .w(width.min(max_width))
                                .text_size(12)
                                .muted()
                                .selectable();
                        } else {
                            let width = ui.font_system().measure(title_font, &mail.address).ceil();
                            ui.text(&mail.address)
                                .w(width.min(max_width))
                                .font_semibold()
                                .text_size(14)
                                .selectable();
                        }
                        if with_contact {
                            action = contact_menu(ui, &mail.address);
                        }
                    });
                });
            if let Some(time) = time {
                ui.text(time).muted().text_size(11.5).tooltip(&mail.date);
            }
        });
    action
}

fn header_fields(ui: &mut Ui<'_>, mail: &Letter, width: f32) {
    const LABEL: f32 = 51.;
    const GAP: f32 = 10.;
    let palette = Palette::for_theme(ui.theme());
    ui.column().w_fill().pt(4).gap(1).children(|ui| {
        for (label, value) in [
            (crate::i18n::label!("to"), &mail.recipient),
            (crate::i18n::label!("cc"), &mail.cc),
            (crate::i18n::label!("reply-to"), &mail.reply_to),
            (crate::i18n::label!("sent-at"), &mail.date),
        ] {
            let reply = label == crate::i18n::label!("reply-to");
            if value.is_empty() || (reply && value.eq_ignore_ascii_case(&mail.address)) {
                continue;
            }
            ui.row().w_fill().items_start().gap(GAP).children(|ui| {
                ui.text(label)
                    .w(LABEL)
                    .text_size(12)
                    .line_height(19)
                    .muted();
                ui.text(value)
                    .w(width - LABEL - GAP)
                    .text_size(12)
                    .line_height(19)
                    .when(reply, |text| text.text_color(palette.warning))
                    .selectable();
            });
        }
    });
}

impl Reader {
    fn recipient_line(
        &mut self,
        ui: &mut Ui<'_>,
        mail: &Letter,
        width: f32,
        origin: Option<(Option<usize>, usize, &str)>,
    ) {
        let theme = ui.theme();
        ui.flow()
            .w_fill()
            .gap_x(14)
            .gap_y(2)
            .items_center()
            .children(|ui| {
                let summary = super::keyboard_target(
                    ui,
                    cpui::Style::row().rounded(theme.radius),
                    std::mem::take(&mut self.focus_summary).then_some(FocusSource::Keyboard),
                    |ui| {
                        ui.button(recipient_summary(mail))
                            .small()
                            .ghost()
                            .icon_end(if self.details {
                                IconName::ChevronUp
                            } else {
                                IconName::ChevronDown
                            })
                            .aria_label(crate::i18n::label!("details"))
                            .response()
                    },
                );
                if summary.clicked() {
                    self.details = !self.details;
                }
                if let Some((_, index, label)) = origin {
                    let caption = crate::i18n::label!("folder-account");
                    let caption_width = ui
                        .font_system()
                        .measure(cpui::Font::ui(theme.text_size(11.0)), caption)
                        .ceil();
                    ui.row().items_center().gap(5).children(|ui| {
                        ui.text(caption).text_size(11.0).muted();
                        account(ui, index, label, width - caption_width - 5., 11.0, None);
                    });
                }
            });
        if self.details {
            header_fields(ui, mail, width);
        }
    }

    pub fn new(settings: &crate::settings::Settings) -> Self {
        Self {
            zoom: settings.zoom,
            plain: settings.prefer_plain,
            block_remote: settings.block_remote,
            ..Self::default()
        }
    }

    pub fn set_block_remote(&mut self, block_remote: bool) {
        self.set_remote_policy(self.junk, block_remote);
    }

    pub fn set_remote_policy(&mut self, junk: bool, block_remote: bool) {
        if self.junk != junk || self.block_remote != block_remote {
            self.remote = RemoteImages::default();
            self.junk = junk;
            self.block_remote = block_remote;
        }
    }

    fn remote_notice(&mut self, ui: &mut Ui<'_>, mail: &Letter) {
        if self.plain
            || self.raw
            || (self.find_visible() && !self.query.is_empty())
            || mail.missing == Some(crate::cache::Missing::Body)
            || !self
                .remote
                .has_unloaded(&mail.document, &self.expanded_quotes)
        {
            return;
        }
        if !self.block_remote && !self.remote.failed && !self.remote.pending() {
            self.remote.allow(&mail.document, &self.expanded_quotes);
            ui.request_repaint();
        }
        if self.remote.pending() {
            Banner::Info.show(ui, crate::i18n::label!("loading-images"), None);
            return;
        }
        let (tone, status) = if self.remote.failed {
            (Banner::Warning, crate::i18n::label!("image-failed"))
        } else {
            (Banner::Info, crate::i18n::label!("remote"))
        };
        if tone.show(ui, status, Some(crate::i18n::label!("load-images"))) {
            self.remote.allow(&mail.document, &self.expanded_quotes);
            ui.request_repaint();
        }
    }

    pub fn set_plain(&mut self, plain: bool) {
        self.raw = false;
        self.plain = plain;
        self.hit = 0;
        self.jump_to_hit = self.find_visible();
    }

    fn find_visible(&self) -> bool {
        matches!(self.find_state, FindState::Open(_))
    }

    pub fn editing_find(&self) -> bool {
        self.find_visible() && self.find_editing
    }

    pub fn restore_after_find(&mut self, origin: FindOrigin) -> Option<FocusSource> {
        if let FindState::Restoring(target, source) = self.find_state
            && target == origin
        {
            self.find_state = FindState::Closed;
            return Some(source);
        }
        None
    }

    fn close_find(&mut self, source: FocusSource) -> bool {
        let FindState::Open(origin) = self.find_state else {
            return false;
        };
        self.find_state = FindState::Restoring(origin, source);
        true
    }

    pub fn find(&mut self, origin: FindOrigin) {
        if !self.find_visible() {
            self.find_state = FindState::Open(origin);
        }
        self.focus_find = true;
        self.jump_to_hit = true;
        self.raw = false;
    }

    pub fn dismiss(&mut self) -> bool {
        if self.destination.take().is_some() {
            return true;
        }
        if self.close_find(FocusSource::Keyboard) {
            return true;
        }
        if self.raw {
            self.raw = false;
            return true;
        }
        std::mem::take(&mut self.details)
    }

    fn find_bar(&mut self, ui: &mut Ui<'_>, content: &str) {
        ui.row()
            .w_fill()
            .px(12)
            .gap(4)
            .items_center()
            .children(|ui| {
                let input = ui
                    .text_input(&mut self.query)
                    .placeholder(crate::i18n::label!("find"))
                    .aria_label(crate::i18n::label!("find"))
                    .icon(IconName::Search)
                    .w_fill()
                    .response();
                self.find_editing = input.focused();
                if self.focus_find {
                    ui.focus(&input);
                    self.focus_find = false;
                }
                if input.changed() {
                    self.hit = 0;
                    self.jump_to_hit = true;
                }
                let count = if self.query.is_empty() {
                    0
                } else {
                    content.matches(&self.query).count()
                };
                ui.text(format_args!(
                    "{} / {}",
                    if count > 0 { self.hit + 1 } else { 0 },
                    count
                ))
                .text_sm()
                .muted();
                let submitted = input.submitted() && ui.input().preedit.is_empty();
                let previous = action(ui, IconName::ChevronUp, crate::i18n::label!("previous"))
                    || (submitted && ui.input().shift);
                let next = action(ui, IconName::ChevronDown, crate::i18n::label!("next"))
                    || (submitted && !ui.input().shift);
                if count > 0 && (previous || next) {
                    self.hit = if previous {
                        (self.hit + count - 1) % count
                    } else {
                        (self.hit + 1) % count
                    };
                    self.jump_to_hit = true;
                }
                if action(ui, IconName::Close, crate::i18n::label!("close")) {
                    self.close_find(FocusSource::current(ui));
                }
            });
    }

    fn matches(&self, ui: &mut Ui<'_>, text: &str, size: f32) {
        let current = ui.theme();
        let palette = Palette::for_theme(current);
        let mut number = 0;
        for line in text.lines() {
            let first = number;
            let response = ui
                .rich_text::<()>(|rich| {
                    let mut last = 0;
                    let hits = line
                        .match_indices(&self.query)
                        .map(|(start, part)| start..start + part.len());
                    for (span, count) in super::highlight::highlights(line, hits) {
                        if last < span.start {
                            rich.text(&line[last..span.start]);
                        }
                        let (background, ink) = if (number..number + count).contains(&self.hit) {
                            (palette.current_mark, palette.current_ink)
                        } else {
                            (palette.mark, palette.mark_ink)
                        };
                        last = span.end;
                        rich.text(&line[span]).bg(background).text_color(ink);
                        number += count;
                    }
                    if last < line.len() || line.is_empty() {
                        rich.text(&line[last..]).text_color(current.foreground);
                    }
                })
                .w_fill()
                .text_size(size)
                .line_height(size * 1.68)
                .selectable()
                .response();
            if self.jump_to_hit && (first..number).contains(&self.hit) {
                ui.scroll_into_view(&response);
            }
        }
    }

    pub fn page(ui: &mut Ui<'_>, area: &Response) {
        let direction = if ui.key_pressed(Key::PageDown) {
            1.
        } else if ui.key_pressed(Key::PageUp) {
            -1.
        } else {
            return;
        };
        if let Some(metrics) = ui.scroll_metrics(area) {
            // Leave a few lines in view so the reader can resume mid-paragraph.
            let step = metrics.viewport * 0.9;
            ui.set_scroll_offset(area, metrics.offset + direction * step);
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui<'_>,
        art: &Artwork,
        mail: &Letter,
        origin: Option<(Option<usize>, usize, &str)>,
        narrow: bool,
        actions: Option<MailActions<'_>>,
    ) -> (Option<Command>, Response) {
        self.remote.update(ui);
        let mut command = None;
        let scale = 1.0 + self.zoom as f32 / 10.0;
        let width = ui.available_width();
        let window = ui.window_size().0;
        let single = window < MailLayout::TWO_PANE_WIDTH;
        let compact = window < MailLayout::SIDEBAR_WIDTH || width < 460.0;
        let small_toolbar = window <= 1220.0;
        let reply_all_in_menu = small_toolbar || width < 560.0;
        let theme = ui.theme();
        let palette = Palette::for_theme(theme);
        let inset = if single {
            8
        } else if small_toolbar {
            10
        } else {
            14
        };
        let mut toolbar_theme = theme;
        toolbar_theme.font_size = theme.text_size(12.5);
        toolbar_theme.control_height =
            (theme.control_height - 2.0).max(toolbar_theme.font_size + 10.0);
        let icon_theme = Theme {
            control_height: (theme.control_height - 4.0).max(toolbar_theme.font_size + 8.0),
            ..toolbar_theme
        };
        let more = ui.with_theme(toolbar_theme, |ui| {
            ui.row()
                .w_fill()
                .px(inset)
                .h(if narrow { 45 } else { 42 })
                .gap(2)
                .items_center()
                .children(|ui| {
                    if (narrow || origin.is_none())
                        && ui.with_theme(icon_theme, |ui| {
                            action(ui, IconName::ArrowLeft, crate::i18n::label!("back"))
                        })
                    {
                        command = Some(Command::Back);
                    }
                    let mail_button = |ui: &mut Ui<'_>, label: &str, icon| {
                        if self.no_accounts {
                            let button = ui
                                .button(label)
                                .icon(icon)
                                .ghost()
                                .disabled(true)
                                .tooltip(crate::i18n::label!("add-to-reply"));
                            if compact {
                                button.icon_only();
                            }
                            return false;
                        }
                        if !compact {
                            return ui.button(label).ghost().icon(icon).clicked();
                        }
                        // CPUI makes icon-only buttons square using the theme control height.
                        let mut button_theme = theme;
                        if single {
                            button_theme.control_height =
                                (theme.control_height - 3.0).max(theme.font_size + 9.0);
                        }
                        ui.with_theme(button_theme, |ui| action(ui, icon, label))
                    };
                    if mail_button(ui, crate::i18n::label!("reply"), IconName::Undo) {
                        command = Some(Command::Reply);
                    }
                    if !reply_all_in_menu {
                        let reply_all = ui.button(crate::i18n::label!("reply-all")).ghost();
                        if self.no_accounts {
                            reply_all
                                .disabled(true)
                                .tooltip(crate::i18n::label!("add-to-reply"));
                        } else if reply_all.clicked() {
                            command = Some(Command::ReplyAll);
                        }
                    }
                    if mail_button(ui, crate::i18n::label!("forward"), IconName::Redo) {
                        command = Some(Command::Forward);
                    }
                    if let Some(actions) = actions {
                        ui.column().w(1).h(18).mx(5).bg(palette.line);
                        if let Some(a) = ui.with_theme(icon_theme, |ui| actions.filing(ui)) {
                            command = Some(Command::Mail(a));
                        }
                    }
                    ui.spacer();
                    if let Some(actions) = actions {
                        if let Some(a) = ui.with_theme(icon_theme, |ui| actions.organize(ui)) {
                            command = Some(Command::Mail(a));
                        }
                    } else if mail.missing.is_none()
                        && ui.with_theme(icon_theme, |ui| {
                            action(ui, IconName::Download, crate::i18n::label!("export"))
                        })
                    {
                        command = Some(Command::Save(vec![Attachment::eml(
                            &mail.subject,
                            mail.raw.clone(),
                        )]));
                    }
                    let more = ui.with_theme(icon_theme, |ui| {
                        ui.button(crate::i18n::label!("more"))
                            .ghost()
                            .icon(IconName::More)
                            .icon_only()
                            .tooltip(crate::i18n::label!("more"))
                            .response()
                    });
                    if self.restore_after_find(FindOrigin::Toolbar).is_some()
                        || (narrow && self.restore_after_find(FindOrigin::List).is_some())
                    {
                        ui.focus(&more);
                    }
                    more
                })
        });
        self.more_open = ui
            .dropdown_menu(&more)
            .children(|ui| {
                if reply_all_in_menu {
                    let reply_all = ui.menu_item(crate::i18n::label!("reply-all"));
                    if self.no_accounts {
                        reply_all
                            .disabled(true)
                            .tooltip(crate::i18n::label!("add-to-reply"));
                    } else if reply_all.clicked() {
                        command = Some(Command::ReplyAll);
                    }
                }
                if ui.menu_item(crate::i18n::label!("copy")).clicked() {
                    if self.plain {
                        ui.copy_text(&mail.plain);
                    } else {
                        ui.copy_text(mail.document.text(|p| p.visible(&self.expanded_quotes)));
                    }
                }
                if ui
                    .menu_item(if self.plain {
                        crate::i18n::label!("rich")
                    } else {
                        crate::i18n::label!("source")
                    })
                    .clicked()
                {
                    self.set_plain(!self.plain);
                }
                if ui.menu_item(crate::i18n::label!("find")).clicked() {
                    self.find(FindOrigin::Toolbar);
                }
                if mail.missing.is_none() && ui.menu_item(crate::i18n::label!("raw")).clicked() {
                    self.raw = !self.raw;
                    self.close_find(FocusSource::current(ui));
                }
                if mail.missing.is_none() && ui.menu_item(crate::i18n::label!("export")).clicked() {
                    command = Some(Command::Save(vec![Attachment::eml(
                        &mail.subject,
                        mail.raw.clone(),
                    )]));
                }
                if let Some(actions) = actions {
                    if !actions.record.junk
                        && !actions.record.trash
                        && ui.menu_item(crate::i18n::label!("mark-as-junk")).clicked()
                    {
                        command = Some(Command::Mail(MailAction::Junk));
                    }
                    if !actions.record.trash
                        && ui
                            .menu_item(crate::i18n::label!("delete-permanently"))
                            .danger()
                            .clicked()
                    {
                        command = Some(Command::Mail(MailAction::Delete));
                    }
                }
                if ui
                    .menu_item(crate::i18n::label!("zoom-in"))
                    .disabled(self.zoom >= 6)
                    .clicked()
                {
                    self.zoom += 1;
                }
                if ui
                    .menu_item(crate::i18n::label!("zoom-out"))
                    .disabled(self.zoom <= -2)
                    .clicked()
                {
                    self.zoom -= 1;
                }
            })
            .is_some();
        rule(ui);
        let content = if self.plain {
            &mail.plain
        } else {
            &mail.html_text
        };
        if self.find_visible() {
            self.find_bar(ui, content);
        }
        if let Some(url) = self.destination.clone() {
            ui.column().w_fill().p(12).bg(palette.tint).children(|ui| {
                ui.text(url.as_str()).w_fill().selectable();
                ui.row().gap(8).children(|ui| {
                    if ui
                        .button(crate::i18n::label!("open-link"))
                        .primary()
                        .clicked()
                    {
                        command = Some(Command::Visit(url));
                        self.destination = None;
                    }
                    if ui.button(crate::i18n::label!("cancel")).clicked() {
                        self.destination = None;
                    }
                });
            });
        }
        let pad = if single {
            18.0
        } else if window < MailLayout::SIDEBAR_WIDTH {
            20.0
        } else {
            (window * 0.028).clamp(24.0, 48.0)
        };
        let content_width = (width - 2. * pad).clamp(200., 620.);
        let sender_width = content_width - 34. - 9.;
        let (_, area) = ui
            .scroll()
            .fill()
            .px(pad)
            .pt(LEAD)
            .pb(20)
            .items_center()
            .children_with_response(|ui| {
                let head = ui.key("head", mark).rect();
                ui.column().w_fill().max_w(620).children(|ui| {
                    let restoring = actions.is_some_and(|a| a.record.restoring);
                    let folder_notice = if self.junk {
                        Some((
                            crate::i18n::label!("junk-blocked"),
                            crate::i18n::label!("not-junk"),
                        ))
                    } else if let Some(a) = actions
                        && a.record.trash
                    {
                        let message = if a.record.reminder.is_some() {
                            crate::i18n::label!("trash-paused")
                        } else {
                            crate::i18n::label!("trash-folder")
                        };
                        Some((message, crate::i18n::label!("restore-mail")))
                    } else {
                        None
                    };
                    if let Some((message, label)) = folder_notice {
                        let action = (actions.is_some() && !restoring).then_some(label);
                        if Banner::Warning.show(ui, message, action) {
                            command = Some(Command::Mail(MailAction::Restore));
                        }
                        if restoring {
                            ui.text(crate::i18n::label!("restore-pending"))
                                .text_sm()
                                .muted();
                        }
                    } else if let Some(due) = actions.and_then(|a| a.due) {
                        let message = format!(
                            "{} · {}",
                            crate::i18n::label!("reminder-due"),
                            due.display()
                        );
                        Banner::Warning.with_actions(ui, &message, |ui| {
                            if ui
                                .button(crate::i18n::label!("snooze"))
                                .small()
                                .ghost()
                                .clicked()
                            {
                                command = Some(Command::Mail(MailAction::Remind));
                            }
                            if ui
                                .button(crate::i18n::label!("complete"))
                                .small()
                                .ghost()
                                .clicked()
                            {
                                command =
                                    Some(Command::Mail(MailAction::CompleteReminder(due.due())));
                            }
                        });
                    }
                    if !self.junk {
                        self.remote_notice(ui, mail);
                    }
                    ui.row().w_fill().h(if single { 2 } else { 6 });
                    if origin.is_none() {
                        ui.text(crate::i18n::label!("local"))
                            .text_sm()
                            .text_color(palette.accent);
                    }
                    ui.row().w_fill().items_start().gap(4).children(|ui| {
                        ui.text(crate::zh::subject(&mail.subject))
                            .text_size(if single { 20 } else { 22 })
                            .line_height(if single { 26 } else { 29 })
                            .font_semibold()
                            .w_fill()
                            .selectable();
                        if let Some(a) = actions.and_then(|a| a.headline(ui)) {
                            command = Some(Command::Mail(a));
                        }
                    });
                    ui.row()
                        .w_fill()
                        .pt(10)
                        .pb(9)
                        .gap(9)
                        .items_start()
                        .children(|ui| {
                            art.portrait(ui, origin.and_then(|o| o.0), &mail.name, 34);
                            ui.column().w_fill().gap(2).children(|ui| {
                                if let Some(action) =
                                    sender_line(ui, mail, sender_width, actions.is_some())
                                {
                                    command = Some(Command::Mail(action));
                                }
                                self.recipient_line(ui, mail, sender_width, origin);
                            });
                        });
                    rule(ui);
                    if mail.suspicious_sender {
                        ui.column()
                            .w_fill()
                            .p(10)
                            .rounded_md()
                            .bg(theme.muted)
                            .children(|ui| {
                                ui.text(crate::i18n::label!("warning"))
                                    .text_color(palette.warning)
                                    .font_semibold();
                                ui.text(&mail.address).w(content_width - 20.).selectable();
                                if !mail.reply_to.is_empty() {
                                    ui.text(format_args!(
                                        "{}  {}",
                                        crate::i18n::label!("reply-to"),
                                        mail.reply_to
                                    ))
                                    .w(content_width - 20.)
                                    .text_color(palette.warning)
                                    .selectable();
                                }
                                if !self.details
                                    && ui
                                        .button(crate::i18n::label!("show-headers"))
                                        .small()
                                        .ghost()
                                        .clicked()
                                {
                                    self.details = true;
                                    ui.request_repaint();
                                }
                            });
                    }
                    if let Some(missing) = mail.missing {
                        ui.row().w_fill().items_center().gap(8).children(|ui| {
                            ui.text(match missing {
                                crate::cache::Missing::Body => crate::i18n::label!("missing-body"),
                                crate::cache::Missing::Attachments => {
                                    crate::i18n::label!("missing-files")
                                }
                            })
                            .w_fill()
                            .muted()
                            .text_sm();
                            if ui
                                .button(crate::i18n::label!("download-complete"))
                                .small()
                                .clicked()
                            {
                                command = Some(Command::DownloadComplete);
                            }
                        });
                    }
                    ui.column().pt(12).w_fill().gap(10).children(|ui| {
                        if mail.missing == Some(crate::cache::Missing::Body) {
                            return;
                        }
                        if self.raw && mail.missing.is_none() {
                            ui.text(String::from_utf8_lossy(&mail.raw))
                                .w_fill()
                                .mono()
                                .selectable();
                            return;
                        }
                        if self.find_visible() && !self.query.is_empty() {
                            self.matches(ui, content, 16.0 * scale);
                            self.jump_to_hit = false;
                            return;
                        }
                        if self.plain {
                            ui.text(&mail.plain)
                                .text_size(16.0 * scale)
                                .line_height(26.88 * scale)
                                .w_fill()
                                .selectable();
                            return;
                        }
                        self.body.start(
                            ui,
                            mail,
                            content_width,
                            scale,
                            self.remote.loaded.len(),
                            head,
                        );
                        super::quotes::show(
                            ui,
                            &mail.document.0,
                            0,
                            &mut self.expanded_quotes,
                            0,
                            &mut self.body,
                            &mut |ui, paragraph| match &paragraph.block {
                                Block::Table(table) => super::mail_table::show(ui, table, scale),
                                Block::Rule => {
                                    ui.column().w_fill().py(4).children(rule);
                                }
                                Block::Text {
                                    heading,
                                    layout,
                                    runs,
                                } => {
                                    let align = match layout.align {
                                        TextAlign::Start => Align::Start,
                                        TextAlign::Center => Align::Center,
                                        TextAlign::End => Align::End,
                                    };
                                    let base_size = layout.font_size.unwrap_or(match heading {
                                        0 if layout.pre => 13.5,
                                        0 => 16.0,
                                        1 => 22.0,
                                        2 => 20.0,
                                        _ => 18.0,
                                    });
                                    let line_height =
                                        (base_size * if layout.pre { 1.5 } else { 1.68 }).max(18.0)
                                            * scale;
                                    let block_bg = if layout.pre {
                                        Some(layout.bg.map(cpui::Color::hex).unwrap_or(theme.muted))
                                    } else {
                                        layout.bg.map(cpui::Color::hex)
                                    };
                                    let block_border = if layout.pre {
                                        Some(
                                            layout
                                                .border
                                                .map(cpui::Color::hex)
                                                .unwrap_or(palette.line),
                                        )
                                    } else {
                                        layout.border.map(cpui::Color::hex)
                                    };
                                    let has_box = layout.has_box() || layout.pre;
                                    let is_cta = runs.len() == 1
                                        && runs[0].style.link.is_some()
                                        && runs[0].style.bg.is_some()
                                        && !layout.pre;
                                    let mut render_runs =
                                        |ui: &mut Ui<'_>, base_bg: cpui::Color, is_pill: bool| {
                                            let base_ink = ink_for(base_bg, theme);
                                            let (clicked, response) = ui
                                                .rich_text(|rich| {
                                                    for (i, run) in runs.iter().enumerate() {
                                                        let mut span = if run.style.link.is_some() {
                                                            let link = rich.link(&run.text, i);
                                                            if is_pill {
                                                                let fg = run.style.color.map_or(
                                                                    base_ink,
                                                                    |rgb| {
                                                                        readable_on(
                                                                            rgb, base_bg, base_ink,
                                                                        )
                                                                    },
                                                                );
                                                                link.text_color(fg)
                                                            } else if let Some(bg_rgb) =
                                                                run.style.bg
                                                            {
                                                                let bg = cpui::Color::hex(bg_rgb);
                                                                let ink = ink_for(bg, theme);
                                                                let fg = run
                                                                    .style
                                                                    .color
                                                                    .map_or(ink, |rgb| {
                                                                        readable_on(rgb, bg, ink)
                                                                    });
                                                                link.bg(bg).text_color(fg)
                                                            } else {
                                                                let accent = if contrast(
                                                                    palette.accent,
                                                                    base_bg,
                                                                ) >= 4.5
                                                                {
                                                                    palette.accent
                                                                } else {
                                                                    base_ink
                                                                };
                                                                link.text_color(accent).underline()
                                                            }
                                                        } else if run.style.code
                                                            && run.style.bg.is_none()
                                                        {
                                                            let mut code = rich.code(&run.text);
                                                            if let Some(rgb) = run.style.color {
                                                                code =
                                                                    code.text_color(readable_on(
                                                                        rgb,
                                                                        theme.muted,
                                                                        ink_for(theme.muted, theme),
                                                                    ));
                                                            }
                                                            code
                                                        } else {
                                                            let mut text = rich.text(&run.text);
                                                            if let Some(bg_rgb) = run.style.bg {
                                                                let bg = cpui::Color::hex(bg_rgb);
                                                                let ink = ink_for(bg, theme);
                                                                let fg = run
                                                                    .style
                                                                    .color
                                                                    .map_or(ink, |rgb| {
                                                                        readable_on(rgb, bg, ink)
                                                                    });
                                                                text = text.bg(bg).text_color(fg);
                                                            } else if let Some(rgb) =
                                                                run.style.color
                                                            {
                                                                text =
                                                                    text.text_color(readable_on(
                                                                        rgb, base_bg, base_ink,
                                                                    ));
                                                            } else if block_bg.is_some() {
                                                                text = text.text_color(base_ink);
                                                            }
                                                            text
                                                        };
                                                        if run.style.bold {
                                                            span = span.font_bold();
                                                        }
                                                        if run.style.italic {
                                                            span = span.italic();
                                                        }
                                                        if run.style.underline {
                                                            span = span.underline();
                                                        }
                                                        if run.style.strikethrough {
                                                            span = span.line_through();
                                                        }
                                                        if run.style.mono && !run.style.code {
                                                            span = span.mono();
                                                        }
                                                        if !paragraph.quotes.is_empty()
                                                            && block_bg.is_none()
                                                            && run.style.bg.is_none()
                                                        {
                                                            span.muted();
                                                        }
                                                    }
                                                })
                                                .text_size(base_size * scale)
                                                .line_height(line_height)
                                                .when(!is_pill, |text| {
                                                    text.w_fill().text_align(align)
                                                })
                                                .selectable()
                                                .key_with_response();
                                            if let Some(i) = clicked {
                                                self.destination = runs[i].style.link.clone();
                                            }
                                            if response.hovered() {
                                                let urls: Vec<_> = runs
                                                    .iter()
                                                    .filter_map(|r| {
                                                        r.style.link.as_ref().map(Url::as_str)
                                                    })
                                                    .collect();
                                                if !urls.is_empty() {
                                                    ui.tooltip(&response, urls.join("\n"));
                                                }
                                            }
                                        };
                                    if has_box {
                                        let [pt, pr, pb, pl] =
                                            layout.padding.unwrap_or(if layout.pre {
                                                [10.0, 12.0, 10.0, 12.0]
                                            } else {
                                                [8.0, 12.0, 8.0, 12.0]
                                            });
                                        let radius = layout.radius.unwrap_or(6.0);
                                        let base_bg = block_bg.unwrap_or(theme.background);
                                        let mut box_ui = ui
                                            .column()
                                            .w_fill()
                                            .pt(pt)
                                            .pr(pr)
                                            .pb(pb)
                                            .pl(pl)
                                            .rounded(radius);
                                        if let Some(bg) = block_bg {
                                            box_ui = box_ui.bg(bg);
                                        }
                                        if let Some(border) = block_border {
                                            box_ui = box_ui.border(1, border);
                                        }
                                        if is_cta && let Some(bg_rgb) = runs[0].style.bg {
                                            let pill_bg = cpui::Color::hex(bg_rgb);
                                            box_ui.children(|ui| {
                                                let mut row = ui.row().w_fill();
                                                row = match layout.align {
                                                    TextAlign::Center => row.justify_center(),
                                                    TextAlign::End => row.justify_end(),
                                                    TextAlign::Start => row,
                                                };
                                                row.children(|ui| {
                                                    ui.column()
                                                        .px(16)
                                                        .py(8)
                                                        .rounded(6)
                                                        .bg(pill_bg)
                                                        .children(|ui| {
                                                            render_runs(ui, pill_bg, true)
                                                        });
                                                });
                                            });
                                        } else {
                                            box_ui.children(|ui| render_runs(ui, base_bg, false));
                                        }
                                    } else if is_cta && let Some(bg_rgb) = runs[0].style.bg {
                                        let bg = cpui::Color::hex(bg_rgb);
                                        let radius = layout.radius.unwrap_or(6.0);
                                        let mut row = ui.row().w_fill();
                                        row = match layout.align {
                                            TextAlign::Center => row.justify_center(),
                                            TextAlign::End => row.justify_end(),
                                            TextAlign::Start => row,
                                        };
                                        row.children(|ui| {
                                            ui.column()
                                                .px(16)
                                                .py(8)
                                                .rounded(radius)
                                                .bg(bg)
                                                .children(|ui| render_runs(ui, bg, true));
                                        });
                                    } else {
                                        ui.column().w_fill().children(|ui| {
                                            render_runs(ui, theme.background, false);
                                        });
                                    }
                                }
                                Block::Picture {
                                    source,
                                    alt,
                                    size,
                                    align,
                                } => {
                                    let show_image = |ui: &mut Ui<'_>, bitmap: &cpui::Bitmap| {
                                        let (w, h) =
                                            fit_image(bitmap.size(), *size, ui.available_width());
                                        let mut row = ui.row().w_fill();
                                        row = match align {
                                            TextAlign::Center => row.justify_center(),
                                            TextAlign::End => row.justify_end(),
                                            TextAlign::Start => row,
                                        };
                                        row.children(|ui| {
                                            ui.image(bitmap).size(w, h).alt(alt);
                                        });
                                    };
                                    match source {
                                        Image::Embedded(id) => {
                                            if let Some(bitmap) = mail.images.get(id) {
                                                show_image(ui, bitmap);
                                            } else {
                                                ui.text(alt).muted();
                                            }
                                        }
                                        Image::Remote(url) => {
                                            if let Some(bitmap) = self.remote.loaded.get(url) {
                                                show_image(ui, bitmap);
                                            } else if !alt.is_empty() {
                                                ui.text(alt).muted().w_fill().tooltip(url.as_str());
                                            }
                                        }
                                    }
                                }
                            },
                        );
                    });
                    if !mail.attachments.is_empty() {
                        ui.column().w_fill().pt(14).gap(9).children(|ui| {
                            rule(ui);
                            if mail.attachments.len() > 1
                                && ui
                                    .button(crate::i18n::label!("save-all"))
                                    .ghost()
                                    .icon(IconName::Download)
                                    .clicked()
                            {
                                command = Some(Command::Save(mail.attachments.clone()));
                            }
                            for file in &mail.attachments {
                                ui.row()
                                    .w_fill()
                                    .items_center()
                                    .px(10)
                                    .py(8)
                                    .gap(9)
                                    .rounded(9)
                                    .bg(theme.surface.mix(theme.muted, 0.58))
                                    .border(1, palette.line)
                                    .hover(|s| s.bg(theme.muted).border(1, theme.border))
                                    .children(|ui| {
                                        ui.icon(IconName::FileText)
                                            .size(26)
                                            .text_color(theme.danger);
                                        ui.column().w_fill().gap(2).children(|ui| {
                                            ui.text(file.display_name())
                                                .w_fill()
                                                .truncate()
                                                .tooltip(file.display_name());
                                            ui.text(format_args!("{} B", file.data.len()))
                                                .text_sm()
                                                .muted();
                                            if file.disguised {
                                                ui.text(crate::i18n::label!("disguised"))
                                                    .text_sm()
                                                    .text_color(theme.danger);
                                            }
                                            if !file.can_open() {
                                                ui.text(crate::i18n::label!("risk"))
                                                    .text_sm()
                                                    .text_color(theme.danger);
                                            }
                                        });
                                        if file.can_open()
                                            && action(
                                                ui,
                                                IconName::ExternalLink,
                                                crate::i18n::label!("open-file"),
                                            )
                                        {
                                            command = Some(Command::Open(file.clone()));
                                        }
                                        if action(
                                            ui,
                                            IconName::Download,
                                            crate::i18n::label!("save"),
                                        ) {
                                            command = Some(Command::Save(vec![file.clone()]));
                                        }
                                    });
                            }
                        });
                    }
                });
            });
        self.body.area = Some(area);
        (command, area)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_image_respects_html_and_css_constraints_without_distorting_aspect() {
        // Retina 2x icon constrained by HTML width="40".
        assert_eq!(
            fit_image(
                (160, 160),
                ImageSize {
                    width: Some(40.0),
                    ..Default::default()
                },
                620.0
            ),
            (40.0, 40.0)
        );
        // Large promo banner constrained by enclosing container max-width: 360px.
        assert_eq!(
            fit_image(
                (1080, 720),
                ImageSize {
                    max_width: Some(360.0),
                    ..Default::default()
                },
                620.0
            ),
            (360.0, 240.0)
        );
        // Explicit dimensions scaled down proportionally when wider than available area.
        assert_eq!(
            fit_image(
                (1200, 600),
                ImageSize {
                    width: Some(800.0),
                    height: Some(400.0),
                    ..Default::default()
                },
                400.0
            ),
            (400.0, 200.0)
        );
        // Height-only constraint preserves aspect ratio.
        assert_eq!(
            fit_image(
                (200, 100),
                ImageSize {
                    height: Some(32.0),
                    ..Default::default()
                },
                620.0
            ),
            (64.0, 32.0)
        );
    }
}
