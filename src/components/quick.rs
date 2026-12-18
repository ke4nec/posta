use crate::{
    i18n::label,
    settings::{Choice, Language, Mode, Settings},
};
use cpui::{IconName, Key, Ui};

const THEMES: [Choice; 3] = [
    Choice::Theme(Mode::System),
    Choice::Theme(Mode::Light),
    Choice::Theme(Mode::Dark),
];
const LANGUAGES: [Choice; 2] = [
    Choice::Language(Language::Chinese),
    Choice::Language(Language::English),
];

impl Choice {
    fn name(self) -> &'static str {
        match self {
            Self::Theme(Mode::System) => label!("theme-system"),
            Self::Theme(Mode::Light) => label!("theme-light"),
            Self::Theme(Mode::Dark) => label!("theme-dark"),
            Self::Language(language) => language.name(),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Menu {
    Theme,
    Language,
}

struct Trigger {
    id: (Menu, bool),
    response: cpui::Response,
    title: &'static str,
    selected: Choice,
    choices: &'static [Choice],
}

#[derive(Default)]
pub struct QuickSettings {
    open: Option<(Menu, bool)>,
    closing: Option<(Menu, bool)>,
    pub blocked: bool,
    pub composing: bool,
    pub return_to_body: bool,
    triggers: Vec<Trigger>,
    pub selected: Option<Choice>,
    pub failed: bool,
}

impl QuickSettings {
    pub fn active(&self) -> bool {
        self.open.is_some()
    }

    pub fn title_bar(&mut self, ui: &mut Ui<'_>, settings: &Settings) {
        self.button(ui, settings, Menu::Theme, true);
        self.button(ui, settings, Menu::Language, true);
        let border = ui.theme().border;
        ui.column().w(1).h(20).bg(border).children(|_| {});
    }

    pub fn fields(&mut self, ui: &mut Ui<'_>, settings: &Settings) {
        let narrow = ui.window_size().0 < 760.;
        let layout = if narrow { ui.column() } else { ui.row() };
        layout.gap(12).w_fill().children(|ui| {
            for menu in [Menu::Theme, Menu::Language] {
                ui.column().gap(4).w_fill().children(|ui| {
                    self.button(ui, settings, menu, false);
                });
            }
        });
    }

    fn button(&mut self, ui: &mut Ui<'_>, settings: &Settings, menu: Menu, title_bar: bool) {
        let id = (menu, title_bar);
        let (title, hint, icon, selected, choices): (_, _, _, _, &'static [Choice]) = match menu {
            Menu::Theme => (
                label!("settings-theme"),
                label!("switch-theme"),
                if ui.theme().is_dark() {
                    IconName::Moon
                } else {
                    IconName::Sun
                },
                Choice::Theme(settings.mode),
                &THEMES,
            ),
            Menu::Language => (
                label!("settings-language"),
                label!("switch-language"),
                IconName::Globe,
                Choice::Language(settings.language),
                &LANGUAGES,
            ),
        };
        let state = if self.open == Some(id) {
            "menu-expanded"
        } else {
            "menu-closed"
        };
        let description = cpui::i18n::Message::new(state).arg("current", selected.name());
        ui.key(id, |ui| {
            let trigger = if title_bar {
                ui.button(hint)
                    .aria_description(description)
                    .disabled(self.blocked)
                    .ghost()
                    .icon(icon)
                    .icon_only()
                    .tooltip(hint)
                    .response()
            } else {
                ui.text(title).text_sm().muted();
                ui.button(selected.name())
                    .aria_description(description)
                    .aria_label(format!("{title} · {}", selected.name()))
                    .icon_end(IconName::ChevronDown)
                    .w_fill()
                    .response()
            };
            // In the composer, bypass the covered, virtualized message list.
            if title_bar
                && menu == Menu::Language
                && self.composing
                && trigger.focused()
                && !ui.input().shift
                && !self.active()
                && ui.take_key(Key::Tab)
            {
                self.return_to_body = true;
            }
            self.triggers.push(Trigger {
                id,
                response: trigger,
                title,
                selected,
                choices,
            });
        });
    }

    // Paint after the composer overlay so the popup also receives pointer events.
    pub fn menus(&mut self, ui: &mut Ui<'_>, cancel: bool) {
        let mut triggers = std::mem::take(&mut self.triggers);
        for Trigger {
            id,
            response: trigger,
            title,
            selected,
            choices,
        } in triggers.drain(..)
        {
            let was_open = self.open == Some(id);
            ui.key(("quick-menu", id), |ui| {
                if self.blocked {
                    self.open = None;
                    self.closing = None;
                    return;
                }
                if self.closing == Some(id) {
                    self.closing = None;
                    ui.focus(&trigger);
                    return;
                }
                if was_open && (cancel || ui.key_pressed(Key::Tab)) {
                    ui.focus(&trigger);
                    self.open = None;
                    return;
                }
                let opened = ui.dropdown_menu(&trigger).children(|ui| {
                    ui.menu_label(title);
                    let mut focus = None;
                    let mut chosen = None;
                    let first = ui.take_key(Key::Home);
                    let last = ui.take_key(Key::End);
                    for (index, &choice) in choices.iter().enumerate() {
                        let current = choice == selected;
                        let item = ui.menu_item(choice.name()).checked(current).response();
                        if item.clicked() {
                            chosen = Some(choice);
                        }
                        if (!was_open && current)
                            || (first && index == 0)
                            || (last && index + 1 == choices.len())
                        {
                            focus = Some(item);
                        }
                    }
                    (chosen, focus)
                });
                // CPUI also renders inert rows during the close animation.
                if let Some((Some(choice), _)) = opened {
                    self.selected = Some(choice);
                    self.closing = Some(id);
                    self.open = None;
                    ui.focus(&trigger);
                } else if let Some((None, focus)) = opened {
                    self.open = Some(id);
                    if let Some(item) = focus {
                        ui.focus(&item);
                    }
                } else if was_open {
                    self.open = None;
                    if ui.take_key(Key::Escape) {
                        ui.focus(&trigger);
                    }
                }
            });
        }
        self.triggers = triggers;
    }
}
