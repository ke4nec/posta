use crate::{
    fonts::{self, ResolvedFonts},
    settings::FontChoice,
};
use cpui::{Font, IconName, Key, Response, TextDirection, Ui, accesskit::Role};
use std::sync::mpsc::{self, Receiver};

fn full_name(ui: &mut Ui<'_>, target: &Response, label: &str) {
    ui.tooltip_with(target, label).children(|ui| {
        // Give CPUI a line width so even a family name without spaces wraps by grapheme.
        ui.text(label).w(300.);
    });
}

fn fitted_label(ui: &Ui<'_>, label: &str, width: f32) -> String {
    let fonts = ui.font_system();
    let font = Font::ui(ui.theme().font_size);
    if fonts.measure(font, label) <= width {
        return label.to_owned();
    }
    let end = fonts.index_at(
        font,
        label,
        TextDirection::Ltr,
        width - fonts.measure(font, "…"),
    );
    format!("{}…", &label[..end])
}

#[derive(PartialEq, Eq)]
struct OptionsKey {
    generation: u32,
    english: bool,
    extra: Option<(String, bool)>,
}

pub struct FontPicker {
    active: ResolvedFonts,
    families: Option<Vec<String>>,
    families_gen: u32,
    loading: Option<Receiver<Vec<String>>>,
    options: Vec<(FontChoice, String)>,
    options_key: Option<OptionsKey>,
    focus_select: bool,
    restored_notice: bool,
}

impl Default for FontPicker {
    fn default() -> Self {
        Self::new(ResolvedFonts::default())
    }
}

impl FontPicker {
    pub fn new(active: ResolvedFonts) -> Self {
        Self {
            active,
            families: fonts::cached_families(),
            families_gen: 0,
            loading: None,
            options: Vec::new(),
            options_key: None,
            focus_select: false,
            restored_notice: false,
        }
    }

    #[cfg(test)]
    pub fn set_test_state(&mut self, active: ResolvedFonts, families: Option<Vec<String>>) {
        self.active = active;
        self.families = families;
        self.families_gen = self.families_gen.wrapping_add(1);
        self.loading = None;
        self.options_key = None;
        self.focus_select = false;
        self.restored_notice = false;
    }

    #[cfg(test)]
    pub fn set_test_loading(&mut self, active: ResolvedFonts, rx: Receiver<Vec<String>>) {
        self.active = active;
        self.families = None;
        self.families_gen = self.families_gen.wrapping_add(1);
        self.loading = Some(rx);
        self.options_key = None;
        self.focus_select = false;
        self.restored_notice = false;
    }

    pub fn clear_notice(&mut self) {
        self.restored_notice = false;
    }

    pub fn poll(&mut self) -> bool {
        let Some(rx) = &self.loading else {
            return false;
        };
        match rx.try_recv() {
            Ok(families) => {
                self.families = Some(families);
                self.families_gen = self.families_gen.wrapping_add(1);
                self.loading = None;
                true
            }
            Err(mpsc::TryRecvError::Empty) => false,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.families = Some(Vec::new());
                self.families_gen = self.families_gen.wrapping_add(1);
                self.loading = None;
                true
            }
        }
    }

    fn ensure_loaded(&mut self, ui: &Ui<'_>) {
        if self.families.is_some() || self.loading.is_some() {
            return;
        }
        if let Some(cached) = fonts::cached_families() {
            self.families = Some(cached);
            self.families_gen = self.families_gen.wrapping_add(1);
            return;
        }
        let (tx, rx) = mpsc::channel();
        let waker = ui.waker();
        self.loading = Some(rx);
        std::thread::spawn(move || {
            let list = fonts::installed_families().to_vec();
            let _ = tx.send(list);
            waker.wake();
        });
    }

    fn missing_family(&self, canonical: &FontChoice) -> Option<String> {
        let FontChoice::Family(name) = canonical else {
            return None;
        };
        let missing = match self.families.as_deref() {
            Some(list) => fonts::find_exact(list, name).is_none(),
            None => self.active.unavailable.as_deref() == Some(name.as_str()),
        };
        missing.then(|| name.clone())
    }

    fn sync_options(&mut self, selected: &FontChoice) {
        let missing = self.missing_family(selected);
        let extra = if let Some(name) = missing {
            Some((name, true))
        } else if self.families.is_none()
            && let FontChoice::Family(saved) = selected
        {
            Some((saved.clone(), false))
        } else {
            None
        };
        let key = OptionsKey {
            generation: self.families_gen,
            english: crate::i18n::english(),
            extra,
        };
        if self.options_key.as_ref() == Some(&key) {
            return;
        }
        self.options.clear();
        self.options.push((
            FontChoice::Recommended,
            crate::i18n::label!("font-recommended").to_owned(),
        ));
        self.options.push((
            FontChoice::System,
            crate::i18n::label!("font-system-native").to_owned(),
        ));
        if let Some((name, unavailable)) = &key.extra {
            let label = if *unavailable {
                crate::i18n::message("font-unavailable-option")
                    .arg("family", name.as_str())
                    .to_string()
            } else {
                name.clone()
            };
            self.options.push((FontChoice::Family(name.clone()), label));
        }
        if let Some(list) = &self.families {
            for family in list {
                self.options
                    .push((FontChoice::Family(family.clone()), family.clone()));
            }
        }
        self.options_key = Some(key);
    }

    fn select(&self, ui: &mut Ui<'_>, selected: &FontChoice) -> (Response, Option<usize>) {
        let current = self
            .options
            .iter()
            .position(|(value, _)| value == selected)
            .expect("sync_options includes the selected family");
        let label = &self.options[current].1;
        let width = ui.available_width();
        let caption = fitted_label(ui, label, width - 60.);
        let trigger = ui
            .button(&caption)
            .w_fill()
            .icon_end(IconName::ChevronDown)
            .aria_role(Role::ComboBox)
            .aria_label(crate::i18n::label!("settings-font"))
            .aria_value(label)
            .response();
        if caption != *label {
            full_name(ui, &trigger, label);
        }

        let len = self.options.len();
        let opened = ui.popover(&trigger).w(trigger.rect().w).children(|ui| {
            let height = ui.theme().row_height;
            let mut chosen = None;
            let list = ui
                .list(len)
                .row_height(height)
                .w(cpui::Sizing::FILL)
                .h(height * len.min(8) as f32)
                .scrollbar_gutter()
                .show(|ui, index| {
                    let label = &self.options[index].1;
                    let text = fitted_label(ui, label, width - 80.);
                    let item = ui
                        .menu_item(&text)
                        .checked(index == current)
                        .aria_role(Role::ListBoxOption)
                        .aria_label(label)
                        .response();
                    if text != *label {
                        full_name(ui, &item, label);
                    }
                    if item.clicked() {
                        chosen = Some(index);
                    }
                });
            if trigger.clicked() {
                ui.scroll_to_row(&list, current);
            }
            if chosen.is_some() {
                ui.close_popover();
                ui.focus(&trigger);
            }
            chosen
        });
        let choice = match opened {
            Some(index) => index,
            None if trigger.focused() && ui.take_key(Key::Down) => Some((current + 1) % len),
            None if trigger.focused() && ui.take_key(Key::Up) => Some((current + len - 1) % len),
            None => None,
        };
        (trigger, choice)
    }

    pub fn show(&mut self, ui: &mut Ui<'_>, choice: &mut FontChoice) {
        self.poll();
        self.ensure_loaded(ui);

        let selected = fonts::canonical_choice(choice, self.families.as_deref());
        self.sync_options(&selected);
        let show_reset = selected != FontChoice::Recommended;
        let narrow = ui.window_size().0 < 560.;
        let mut reset_clicked = false;
        let mut select_response = None;

        ui.column().w_fill().gap(8).children(|ui| {
            ui.text(crate::i18n::label!("settings-font"))
                .text_sm()
                .muted();
            let layout = if narrow {
                ui.column()
            } else {
                ui.row().items_center()
            };
            layout.w_fill().gap(8).children(|ui| {
                select_response = Some(
                    ui.column()
                        .w_fill()
                        .children(|ui| ui.key("font-select", |ui| self.select(ui, &selected))),
                );
                if show_reset {
                    let button = ui.button(crate::i18n::label!("font-reset")).ghost();
                    let clicked = if narrow {
                        button.small().clicked()
                    } else {
                        button.clicked()
                    };
                    if clicked {
                        reset_clicked = true;
                    }
                }
            });

            if let Some((response, next)) = select_response {
                if let Some(index) = next {
                    *choice = self.options[index].0.clone();
                    self.restored_notice = false;
                    ui.request_repaint();
                }
                if reset_clicked {
                    *choice = FontChoice::Recommended;
                    self.restored_notice = true;
                    self.focus_select = true;
                    ui.focus(&response);
                    ui.request_repaint();
                } else if std::mem::take(&mut self.focus_select) {
                    ui.focus(&response);
                }
            }

            if self.families.is_none() {
                ui.text(crate::i18n::label!("font-loading"))
                    .w_fill()
                    .text_sm()
                    .muted();
            }

            ui.text(crate::i18n::label!("font-policy"))
                .w_fill()
                .text_sm()
                .muted();

            // Preview card renders using the startup active font set (CPUI 0.3.0 baseline)
            // and clearly separates the currently active font from any pending next-launch choice.
            let theme = ui.theme();
            let card_bg = if theme.foreground == theme.muted_foreground {
                theme.background
            } else {
                theme.muted
            };
            let active_summary = self.active.active_summary();
            let active_label = if active_summary.is_empty() {
                crate::i18n::label!("font-system-fallback")
            } else {
                &active_summary
            };
            let active_text = crate::i18n::message("font-active-current")
                .arg("font", active_label)
                .to_string();

            ui.column()
                .w_fill()
                .gap(6)
                .px(13)
                .py(11)
                .rounded(9)
                .border(1, theme.border)
                .bg(card_bg)
                .children(|ui| {
                    if narrow {
                        ui.column().w_fill().gap(2).children(|ui| {
                            ui.text(crate::i18n::label!("font-preview"))
                                .text_sm()
                                .muted();
                            ui.text(&active_text)
                                .w_fill()
                                .text_sm()
                                .muted()
                                .tooltip(active_text.clone());
                        });
                    } else {
                        ui.row().w_fill().items_center().gap(10).children(|ui| {
                            ui.text(crate::i18n::label!("font-preview"))
                                .text_sm()
                                .muted();
                            ui.spacer();
                            ui.text(&active_text)
                                .text_sm()
                                .muted()
                                .truncate()
                                .tooltip(active_text.clone());
                        });
                    }
                    ui.text("早上好，林夏 · Good morning")
                        .text_size(17.)
                        .w_fill();
                    ui.text("The quick brown fox jumps over 13 lazy dogs. · 1234567890")
                        .text_size(12.5)
                        .muted()
                        .w_fill();
                });

            let installed = self.families.as_deref();
            let current_choice = fonts::canonical_choice(choice, installed);
            if let Some(missing) = self.missing_family(&current_choice) {
                ui.text(
                    crate::i18n::message("font-unavailable-notice").arg("family", missing.as_str()),
                )
                .w_fill()
                .text_sm();
            }

            if !self.active.same_choice(choice, installed) {
                let target_label = match &current_choice {
                    FontChoice::Recommended => crate::i18n::label!("font-recommended").to_owned(),
                    FontChoice::System => crate::i18n::label!("font-system-native").to_owned(),
                    FontChoice::Family(name) => name.clone(),
                };
                ui.text(
                    crate::i18n::message("font-pending-next-launch")
                        .arg("font", target_label.as_str()),
                )
                .w_fill()
                .text_sm();
            }

            if self.restored_notice {
                ui.text(crate::i18n::label!("font-restored"))
                    .w_fill()
                    .text_sm()
                    .muted();
            }
        });
    }
}
