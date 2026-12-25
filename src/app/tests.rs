use super::*;
use cpui_test::{Harness, Role, Setup};

mod acceptance;

#[test]
fn recipient_chips_keep_mixed_addresses_and_narrow_actions_accessible() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("work@example.org");
    account.paused = true;
    account.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.resize(480, 600);
    h.settle();
    h.shortcut(Shortcut::command('n'));
    h.settle();
    let editor = h.app.editor.as_mut().unwrap();
    let address =
        "a.long.address.with.several.dots.that.exceeds.the.chip.width@department.example.org";
    editor.to = address.into();
    editor.cc = "alex@example.org; broken@; taylor@example.org".into();
    h.settle();
    h.click(Role::TextInput, zh::SUBJECT);
    h.settle();
    capture(&h, "recipient-chips-480");
    for name in [address, "alex@example.org", "broken@", "taylor@example.org"] {
        let rect = h.get(Role::Button, name).rect();
        assert!(
            rect.x >= 0. && rect.right() <= 480. - 18.,
            "{name}: {rect:?}"
        );
    }
    let remove = format!("{} {address}", zh::REMOVE_ADDRESS);
    assert!(h.get(Role::Button, &remove).rect().right() < 480.);
    let wrapped = h.get(Role::Button, address).rect();
    assert!(wrapped.h >= 36., "long address must wrap: {wrapped:?}");
    h.click_at((wrapped.x + 15., wrapped.bottom() - 7.));
    h.settle();
    assert!(h.find(Role::MenuItem, "移动到密送").is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.editor.as_ref().unwrap().collapsed);
    assert_eq!(h.focused().unwrap().name(), Some(address));
    h.key(Key::Enter);
    h.settle();
    assert!(
        h.find(Role::MenuItem, "移动到抄送").is_some(),
        "keyboard menu"
    );
    h.key(Key::Escape);
    h.settle();
    h.key(Key::Space);
    h.settle();
    assert!(h.find(Role::MenuItem, "移动到密送").is_some(), "Space menu");
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "taylor@example.org");
    h.settle();
    capture(&h, "recipient-move-480");
    h.click(Role::MenuItem, "移动到密送");
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.cc, "alex@example.org, broken@");
    assert_eq!(editor.bcc, "taylor@example.org");
    h.click(Role::Button, "broken@");
    h.settle();
    h.key(Key::Down);
    h.key(Key::Enter);
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert!(!editor.cc.contains("broken@"));
    assert!(editor.to.contains("broken@") || editor.bcc.contains("broken@"));
    h.click(Role::Button, "移除地址 broken@");
    h.settle();
    assert_eq!(h.app.editor.as_ref().unwrap().cc, "alex@example.org");
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.to, address);
    assert_eq!(editor.bcc, "taylor@example.org");
    h.resize(1280, 800);
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.settle();
    let wide = h.get(Role::Button, address).rect();
    assert!(wide.h < wrapped.h, "chip must shrink with reflow: {wide:?}");
    capture(&h, "recipient-chips-1280-dark");
    h.resize(480, 600);
    h.settle();
    let edit = h
        .all(Role::Button)
        .into_iter()
        .find(|n| n.name() == Some(zh::EDIT_ADDRESS))
        .unwrap()
        .rect();
    h.click_at((edit.x + 12., edit.y + 12.));
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::TO));
    h.shortcut(Shortcut::command('a'));
    h.type_text("\"陈, 霞\" <chen@example.org>；broken@, jane@example.org");
    h.settle();
    capture(&h, "recipient-edit-480");
    h.click(Role::TextInput, zh::SUBJECT);
    h.settle();
    assert!(
        h.find(Role::Button, "\"陈, 霞\" <chen@example.org>")
            .is_some()
    );
    let (light, dark) = Palette::themes(crate::platform::VisualPreferences {
        contrast: Some(crate::platform::ContrastColors {
            background: cpui::Color::hex(0x000000),
            text: cpui::Color::hex(0xffffff),
            highlight: cpui::Color::hex(0xffff00),
            highlighted_text: cpui::Color::hex(0x000000),
        }),
        ..Default::default()
    });
    h.ctx.set_themes(light, dark);
    h.settle();
    capture(&h, "recipient-contrast-480");
    h.click(Role::Button, "\"陈, 霞\" <chen@example.org>");
    h.settle();
    h.click(Role::MenuItem, "移动到抄送");
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.to, "broken@, jane@example.org");
    assert_eq!(editor.cc, "alex@example.org, \"陈, 霞\" <chen@example.org>");
}

#[test]
fn title_and_panes_follow_the_window() {
    assert_eq!(crate::components::MailLayout::TITLE_BAR_HEIGHT, 48.0);
    let mut h = window(1080);
    h.settle();
    let check_bounds = |h: &Harness<Posta>, width: f32| {
        let body = h
            .all(Role::Label)
            .into_iter()
            .find(|e| e.name().is_some_and(|n| n.contains("天气不错")))
            .expect("显示骑行邮件正文")
            .rect();
        for rect in [
            h.get(Role::Button, zh::CLOSE).rect(),
            h.ctx.maximize_button().unwrap(),
            h.get(Role::Button, zh::MORE).rect(),
            h.get(Role::Button, zh::DETAILS).rect(),
            body,
        ] {
            assert!(rect.w > 0. && rect.right() <= width, "{width} {rect:?}");
        }
    };
    check_bounds(&h, 1080.);

    for (width, list_width) in [(760, 300.), (900, 333.), (1079, 350.)] {
        h.resize(width, 720);
        h.settle();
        let reply = h.get(Role::Button, zh::REPLY).rect();
        assert_eq!(reply.x, list_width + 10.);
        assert_eq!(reply.w, 32.);
        assert!(h.find(Role::Label, "Ctrl K").is_none());
        check_bounds(&h, width as f32);
    }

    h.resize(1440, 720);
    h.settle();
    // Drag both dividers to their limits, then shrink to the two-pane minimum.
    h.drag_at((216., 300.), (360., 300.));
    h.settle();
    h.drag_at((696., 300.), (850., 300.));
    h.settle();
    let reply = h.get(Role::Button, zh::REPLY).rect().x;
    for width in [1080, 1079, 760, 1440] {
        h.resize(width, 720);
        h.settle();
        check_bounds(&h, width as f32);
        assert_eq!(h.app.nav, 290.);
        assert_eq!(h.app.list, Some(510.));
    }
    assert_eq!(h.get(Role::Button, zh::REPLY).rect().x, reply);
    h.click(Role::Button, zh::HIDE_NAV);
    h.settle();
    check_bounds(&h, 1440.);
    h.click(Role::Button, zh::SHOW_NAV);
    h.settle();
    assert_eq!(h.get(Role::Button, zh::REPLY).rect().x, reply);
}

#[test]
fn custom_title_bar_disables_system_decorations_and_covers_all_views() {
    let base = options();
    assert!(!base.decorations);
    assert!(!base.integrated_title_bar);
    let restored = crate::settings::Settings::default().window(options());
    assert!(!restored.decorations);

    let assert_controls = |h: &Harness<Posta>, width: f32, with_quick: bool| {
        let min = h.get(Role::Button, crate::i18n::label!("min")).rect();
        let max = h
            .ctx
            .maximize_button()
            .expect("custom title bar exposes maximize button");
        let close = h.get(Role::Button, crate::i18n::label!("close")).rect();
        assert!(min.w > 0. && min.right() <= max.x);
        assert!(max.w > 0. && max.right() <= close.x);
        assert!(close.w > 0. && close.right() <= width + 1.);
        if with_quick {
            let theme = h
                .get(Role::Button, crate::i18n::label!("switch-theme"))
                .rect();
            let language = h
                .get(Role::Button, crate::i18n::label!("switch-language"))
                .rect();
            assert!(theme.w > 0. && theme.right() <= language.x && language.right() < min.x);
        }
    };

    // Loading state before inbox finishes opening.
    let (_tx, rx) = mpsc::channel();
    let mut loading = Harness::with(
        Setup::new()
            .size(1280, 800)
            .fonts(options().fonts)
            .theme(Palette::theme(false)),
        Posta {
            samples: Some(rx),
            ..Posta::default()
        },
    );
    for width in [1280, 480] {
        loading.resize(width, 600);
        loading.frame();
        assert_controls(&loading, width as f32, false);
    }

    // Account setup wizard (welcome screen) at wide and narrow widths.
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    for width in [1280, 480] {
        h.resize(width, 600);
        h.settle();
        assert_controls(&h, width as f32, true);
    }
    h.click(Role::Button, crate::i18n::label!("expand"));
    assert_eq!(h.output().window_maximized, Some(true));
    h.ctx.set_window_maximized(true);
    h.settle();
    h.click(Role::Button, crate::i18n::label!("expand"));
    assert_eq!(h.output().window_maximized, Some(false));
    h.ctx.set_window_maximized(false);
    h.settle();

    // Settings view at wide and narrow widths.
    h.app.live.as_mut().unwrap().wizard = None;
    h.app.preferences.enter(0);
    for width in [1280, 480] {
        h.resize(width, 600);
        h.settle();
        assert_controls(&h, width as f32, true);
    }

    // Main workspace at wide and narrow widths.
    h.app.preferences.open = false;
    for width in [1280, 480] {
        h.resize(width, 600);
        h.settle();
        assert_controls(&h, width as f32, true);
    }
}

fn window(width: u32) -> Harness<Posta> {
    let setup = Setup::new()
        .size(width, 800)
        .fonts(options().fonts)
        .theme(Palette::theme(false));
    let mut h = Harness::with(
        setup,
        Posta {
            inbox: Some(Inbox::sample()),
            ..Posta::default()
        },
    );
    h.ctx.set_locale(cpui::Locale::zh_cn());
    h.ctx
        .set_themes(Palette::theme(false), Palette::theme(true));
    h
}

#[test]
fn removal_checks_pending_mail_and_exports_only_selected_local_data() {
    use crate::{
        account::Account,
        components::queue::Folder,
        outbox::{Draft, Store},
        storage::ExportSelection,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("reader@example.org");
    profile.label = "订阅".into();
    profile.paused = true;
    profile.pop = true;
    profile.save(&db, None).unwrap();
    let mut other = Account::preset("work@example.org");
    other.paused = true;
    other.save(&db, None).unwrap();
    let raw = include_bytes!("../../assets/mail/trip.eml").as_slice();
    db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
        VALUES (?1,'INBOX',0,1,1,'sender','from@example.org','trip','',0,0,0,?2)",
        rusqlite::params![profile.id,raw]).unwrap();
    let mut draft = Draft::default();
    draft.content.account = profile.id.clone();
    draft.content.from = profile.email.clone();
    draft.content.to = "recipient@example.org".into();
    draft.content.subject = "待发报销单".into();
    draft.content.body = "整理发票".into();
    draft.files.push(crate::mail::attachment::Attachment::new(
        "报销.pdf",
        vec![1, 2, 3],
    ));
    db.save(&draft, None).unwrap();
    let mut queued = draft.clone();
    queued.id = uuid::Uuid::new_v4().to_string();
    db.save(&queued, Some(60)).unwrap();
    let mut other_queued = queued.clone();
    other_queued.id = uuid::Uuid::new_v4().to_string();
    other_queued.content.account = other.id.clone();
    other_queued.content.from = other.email.clone();
    other_queued.content.subject = "另一个邮箱的任务".into();
    db.save(&other_queued, Some(60)).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let click = |h: &mut Harness<Posta>, label: &str| {
        h.click(Role::Button, label);
        h.settle();
    };
    let open = |h: &mut Harness<Posta>| {
        click(h, zh::SETTINGS);
        h.click(Role::Link, zh::ACCOUNT_SETTINGS);
        h.settle();
        click(h, "移除账户订阅");
    };
    open(&mut h);
    assert!(h.get(Role::Button, zh::REMOVE_ACCOUNT).node.is_disabled());
    capture(&h, "remove-pending");
    click(&mut h, zh::EXPORT_EML);
    assert!(h.get(Role::CheckBox, zh::SENT_COPIES).node.is_disabled());
    capture(&h, "local-mail-export");
    h.click(Role::CheckBox, zh::POP_MAIL);
    h.settle();
    assert!(h.find(Role::Button, "导出 1 封").is_some());
    h.click(Role::CheckBox, zh::LOCAL_DRAFTS);
    h.settle();
    assert!(h.get(Role::Button, "导出 0 封").node.is_disabled());
    click(&mut h, zh::CANCEL);
    click(&mut h, zh::GO_OUTBOX);
    assert!(h.app.live.as_ref().unwrap().queue.as_ref().unwrap().folder == Folder::Outbox);
    assert!(h.find(Role::Label, "待处理 · 1 个任务").is_some());
    assert!(h.find(Role::Label, "另一个邮箱的任务").is_none());
    capture(&h, "remove-outbox");
    click(&mut h, zh::ALL_TASKS);
    assert!(h.find(Role::Label, "待处理 · 2 个任务").is_some());
    let exports = tempfile::tempdir().unwrap();
    let selection = ExportSelection {
        drafts: true,
        ..Default::default()
    };
    assert!(
        db.export_account(&profile.id, exports.path(), selection, 2)
            .is_err()
    );
    assert_eq!(std::fs::read_dir(exports.path()).unwrap().count(), 0);
    let invalid = exports.path().join("file");
    std::fs::write(&invalid, b"original").unwrap();
    assert!(
        db.export_account(&profile.id, &invalid, selection, 1)
            .is_err()
    );
    assert_eq!(std::fs::read(&invalid).unwrap(), b"original");
    let saved = db
        .export_account(&profile.id, exports.path(), selection, 1)
        .unwrap();
    assert_eq!(std::fs::read_dir(&saved).unwrap().count(), 1);
    let bytes = std::fs::read(saved.join(format!("草稿-{}.eml", draft.id))).unwrap();
    let mail = mail_parser::MessageParser::default().parse(&bytes).unwrap();
    assert_eq!(mail.attachments().next().unwrap().contents(), [1, 2, 3]);
    db.0.execute(
        "UPDATE recipients SET state='submitted' WHERE letter=?1",
        [&other_queued.id],
    )
    .unwrap();
    db.0.execute(
        "UPDATE letters SET copy='saved' WHERE id=?1",
        [&other_queued.id],
    )
    .unwrap();
    assert_eq!(db.usage(&other.id).unwrap().sent, 0);
    db.0.execute(
        "UPDATE letters SET copy='pending' WHERE id=?1",
        [&other_queued.id],
    )
    .unwrap();
    assert_eq!(db.usage(&other.id).unwrap().sent, 1);
    let sent = ExportSelection {
        sent: true,
        ..Default::default()
    };
    let folder = db
        .export_account(&other.id, exports.path(), sent, 1)
        .unwrap();
    assert_eq!(
        std::fs::read(folder.join(format!("已发送-{}.eml", other_queued.id))).unwrap(),
        db.sent(&other_queued.id).unwrap()
    );
    db.undo(&queued.id).unwrap();
    click(&mut h, zh::RETURN_MAIL);
    open(&mut h);
    capture(&h, "remove-confirm");
    assert!(!h.get(Role::Button, zh::REMOVE_ACCOUNT).node.is_disabled());
    click(&mut h, zh::CANCEL);
    assert_eq!(db.usage(&profile.id).unwrap().local, 1);
    let families = crate::fonts::filter_families(["Segoe UI", "SimSun"]);
    let startup = crate::fonts::resolve_with(
        &crate::settings::FontChoice::Family("SimSun".into()),
        &families,
        crate::fonts::Platform::Windows,
    );
    h.app
        .preferences
        .font
        .set_test_state(startup, Some(families));
    h.app.settings.font = crate::settings::FontChoice::Recommended;
    click(&mut h, "移除账户订阅");
    click(&mut h, zh::REMOVE_ACCOUNT);
    let profiles = Account::load(&db).unwrap();
    assert_eq!(profiles.len(), 1);
    assert_eq!(profiles[0].id, other.id);
    assert_eq!(db.usage(&other.id).unwrap().sent, 1);
    assert_eq!(db.usage(&profile.id).unwrap().drafts, 0);
    assert!(
        !h.app
            .live
            .as_ref()
            .unwrap()
            .workers
            .contains_key(&profile.id)
    );
    click(&mut h, zh::SETTINGS);
    h.get(Role::Label, "当前生效：SimSun");
    h.get(Role::Label, "下次启动将应用：推荐字体（默认）");
}

#[test]
fn composition_cannot_discard_a_draft() {
    let mut h = window(1280);
    h.click(Role::Button, zh::NEW);
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.type_text("我");
    h.compose("pin");
    h.key(Key::Escape);
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.body, "我");
    assert!(!editor.collapsed);
}

#[test]
fn selection_changes_reader_and_survives_append_and_resize() {
    let mut h = window(1280);
    h.settle();
    h.click_at((355.0, 266.0));
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(1));
    h.key(Key::Down);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(2));
    h.app
        .inbox
        .as_mut()
        .unwrap()
        .append(Inbox::generate(100_000..100_020));
    h.drag_at((575.0, 380.0), (620.0, 380.0));
    h.settle();
    assert!(h.app.list.unwrap_or_default() > 375.0);
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(2));
    h.resize(520, 640);
    h.settle();
    h.click(Role::Button, zh::BACK);
    h.settle();
    assert!(!h.app.reading);
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(2));
}

#[test]
fn typing_and_attachment_survive_collapse_and_theme_change() {
    let mut h = window(1280);
    h.click(Role::Button, zh::NEW);
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.type_text("周六会面");
    h.key(Key::Left);
    h.ctx.input.dropped.push("assets/mail/code.eml".into());
    h.frame();
    h.click(Role::Button, zh::MINIMIZE);
    h.click(Role::Button, zh::THEME);
    h.settle();
    h.click(Role::MenuItemCheckBox, "黑暗");
    h.click(Role::Button, zh::RESUME);
    h.settle();
    h.type_text("见");
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.draft.files.len(), 1);
    assert_eq!(editor.body, "周六会见面");
}

#[test]
fn narrow_back_restores_the_filtered_row_scroll_and_keyboard_focus() {
    let mut h = window(759);
    h.settle();
    h.click(Role::Button, zh::SHOW_NAV);
    h.settle();
    assert!(h.find(Role::Button, zh::NEW).is_some());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::TextInput, zh::SEARCH);
    h.type_text("骑行");
    h.settle();
    let inbox = h.app.inbox.as_mut().unwrap();
    inbox.filter = inbox::Filter::Unread;
    inbox.refresh();
    h.settle();
    assert!(h.app.inbox.as_ref().unwrap().visible.len() > 20);
    h.scroll_at((330., 397.), 0., 728.);
    h.settle();
    let top = h.app.top;
    assert!(top.0 > 0);
    h.click_at((320., 397.));
    h.settle();
    assert!(h.app.reading);
    let selected = h.app.inbox.as_ref().unwrap().selected.unwrap();
    h.click(Role::Button, zh::BACK);
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert!(!h.app.reading);
    assert_eq!(inbox.query, "骑行");
    assert!(inbox.filter == inbox::Filter::Unread);
    assert_eq!(inbox.selected, Some(selected));
    assert_eq!(h.app.top.0, top.0);
    assert!((h.app.top.1 - top.1).abs() < 1.);
    let position = inbox
        .visible
        .iter()
        .position(|item| *item == selected)
        .unwrap();
    let next = inbox.visible[position + 1];
    h.key(Key::Down);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(next));
    h.key(Key::Enter);
    h.settle();
    assert!(h.app.reading);
    h.move_to((355., 399.));
    h.settle();
    capture(&h, "narrow-keyboard-reader");
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.reading, "Escape failed to return to the list");
    h.key(Key::Up);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(selected));
    h.key(Key::Enter);
    h.settle();
    h.shortcut(Shortcut::command('k'));
    h.settle();
    assert!(!h.app.reading, "Ctrl+K failed to return to the list");
    assert!(h.app.search_editing);
    h.resize(760, 720);
    h.settle();
    assert!(h.find(Role::Button, zh::SHOW_NAV).is_some());
    assert!(h.find(Role::Button, zh::BACK).is_none());
    h.resize(1079, 720);
    h.settle();
    assert!(h.find(Role::Button, zh::SHOW_NAV).is_some());
    h.resize(1080, 720);
    h.settle();
    assert!(h.find(Role::Button, zh::SHOW_NAV).is_none());
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(selected));
}

#[test]
fn mail_row_star_stays_available_when_the_pointer_moves_onto_it() {
    let mut h = window(1280);
    h.settle();
    let row = h.all(Role::ListBoxOption)[1].center();
    h.move_to(row);
    h.settle();
    let star = h
        .all(Role::Button)
        .into_iter()
        .find(|button| {
            button.name() == Some(zh::ADD_STAR) && (button.center().1 - row.1).abs() < 20.
        })
        .unwrap();
    h.move_to(star.center());
    h.settle();
    assert!(
        h.all(Role::Button)
            .iter()
            .any(|button| button.id == star.id)
    );
    h.click_at(star.center());
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    assert!(inbox.headers[1].starred);
    assert_eq!(inbox.selected, Some(0));
}

#[test]
fn compose_button_uses_the_sidebar_hover_color_in_both_themes() {
    for (dark, expected) in [(false, 0xedf5ff), (true, 0x2b3a4b)] {
        let mut h = window(1280);
        let theme = Palette::theme(dark);
        h.ctx.set_themes(theme, theme);
        h.settle();
        let rect = h.get(Role::Button, zh::NEW).rect();
        let x = (rect.x + 14.) as usize;
        let y = (rect.y + rect.h * 0.5) as usize;
        let color = |h: &Harness<Posta>| {
            let frame = h.snapshot();
            frame.pixels[y * frame.width as usize + x] & 0xffffff
        };
        let before = color(&h);
        assert_eq!(before, if dark { 0x242d39 } else { 0xffffff });
        h.move_to((x as f32, y as f32));
        h.advance(Duration::from_millis(55));
        let mid = color(&h);
        h.settle();
        let after = color(&h);
        capture(
            &h,
            if dark {
                "compose-hover-dark"
            } else {
                "compose-hover-light"
            },
        );
        assert_eq!(after, expected);
        assert_ne!(mid, before);
        assert_ne!(mid, after);

        h.move_to((400., 60.));
        h.settle();
        let (light, night) = Palette::themes(platform::VisualPreferences {
            reduce_motion: true,
            ..Default::default()
        });
        let reduced = if dark { night } else { light };
        h.ctx.set_themes(reduced, reduced);
        h.settle();
        h.move_to((x as f32, y as f32));
        h.frame();
        assert_eq!(color(&h), expected);
    }
}

#[test]
fn windows_visual_preferences_preserve_the_current_message_and_draft() {
    use crate::platform::{ContrastColors, VisualPreferences};
    use cpui::Color;
    let mut h = window(1280);
    h.settle();
    let apply = |h: &mut Harness<Posta>, preferences| {
        let (light, dark) = Palette::themes(preferences);
        h.ctx.set_themes(light, dark);
        h.settle();
    };
    let normal = *h.ctx.theme();
    apply(
        &mut h,
        VisualPreferences {
            reduce_motion: true,
            contrast: None,
        },
    );
    assert_eq!(h.ctx.theme().motion, 0.);
    assert_eq!(h.ctx.theme().background, normal.background);
    let system = ContrastColors {
        background: Color::hex(0x000000),
        text: Color::hex(0xffffff),
        highlight: Color::hex(0x00ffff),
        highlighted_text: Color::hex(0x000000),
    };
    let contrast = VisualPreferences {
        reduce_motion: false,
        contrast: Some(system),
    };
    apply(&mut h, contrast);
    assert_eq!(h.ctx.theme().background, system.background);
    assert_eq!(h.ctx.theme().ring, system.highlight);
    capture(&h, "high-contrast");
    let frame = h.snapshot();
    let border = frame
        .pixels
        .chunks_exact(frame.width as usize)
        .skip(136)
        .take(90)
        .any(|row| row[235..550].iter().all(|p| p & 0xffffff == 0x00ffff));
    assert!(border, "selected row needs the Windows highlight outline");
    let filter_colors = |h: &Harness<Posta>| {
        let frame = h.snapshot();
        let at = |x: usize| frame.pixels[115 * frame.width as usize + x] & 0xffffff;
        (at(250), at(361))
    };
    let (on, off) = filter_colors(&h);
    assert_ne!(on, off);
    h.click_at((390., 115.));
    h.settle();
    assert_eq!(filter_colors(&h), (off, on));
    h.click_at((290., 115.));
    h.settle();
    let selected = h.app.inbox.as_ref().unwrap().selected;
    h.click(Role::Button, zh::NEW);
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.type_text("外观切换");
    h.settle();
    apply(&mut h, VisualPreferences::default());
    assert_eq!(*h.ctx.theme(), normal);
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, selected);
    assert_eq!(h.app.editor.as_ref().unwrap().body, "外观切换");
}

#[test]
fn sender_address_wraps_instead_of_losing_the_domain_beside_a_long_name() {
    let mut h = window(1080);
    h.settle();
    h.click_at((355., 266.));
    h.settle();
    let inbox = h.app.inbox.as_mut().unwrap();
    let sample = inbox.headers[inbox.selected.unwrap()].sample;
    let address = "customer-support@service.example";
    let raw = format!(
        "From: 远程协作项目组华东分部业务支持与客户关系中心 <{address}>\r\n\
         To: mu@example.org\r\nDate: Wed, 16 Dec 2026 10:42:00 +0800\r\n\
         Subject: 更新合同\r\n\r\n核对地址。"
    );
    inbox.samples[sample] = mail::parse(raw.as_bytes()).unwrap();
    h.settle();
    let sender = h.get(Role::Label, &format!("<{address}>")).rect();
    let summary = h.get(Role::Button, zh::DETAILS).rect();
    let body = h.get(Role::Label, "核对地址。").rect();
    assert!((sender.x - summary.x).abs() < 1.);
    assert!(sender.bottom() <= summary.y);
    assert!(sender.right() <= body.right() + 1.);
}

#[test]
fn long_sender_without_a_display_name_wraps_beside_the_time() {
    let mut h = window(480);
    let address = "service.north.china.regional.customer.relationship.and.support@notifications.service.example";
    let raw = format!(
        "From: {address}\r\nDate: Wed, 16 Dec 2026 10:42:00 +0800\r\nSubject: Delivery\r\n\r\nMessage"
    );
    h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
    h.app.reading = true;
    h.settle();
    let sender = h.get(Role::Label, address).rect();
    let time = h.get(Role::Label, "10:42").rect();
    assert!(sender.right() <= time.x && time.right() <= 480. - 18.);
    assert!(sender.h > time.h * 1.5);
    assert!(sender.bottom() <= h.get(Role::Button, zh::DETAILS).rect().y);
}

#[test]
fn header_details_close_before_leaving_the_message() {
    let mut h = window(480);
    let raw = concat!(
        "From: Alice <alice@example.org>\r\n",
        "To: alice.long.recipient.address.for.testing.a.narrow.reader@example.org, bob@example.org\r\n",
        "Cc: sales@example.org\r\n",
        "Reply-To: support@other.example\r\n",
        "Date: Wed, 16 Dec 2026 10:42:00 +0800\r\n",
        "Subject: Delivery\r\n\r\nRead the details."
    );
    h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
    h.app.reading = true;
    h.settle();
    assert!(h.find(Role::Label, "所属账户").is_none());
    h.click(Role::Button, zh::DETAILS);
    h.settle();
    let cc = h.get(Role::Label, zh::CC).rect();
    let recipient = &h.app.local.as_ref().unwrap().letter.recipient;
    let field = h.find(Role::Label, recipient).unwrap().rect();
    assert!(
        field.h >= cc.h * 2. - 0.5,
        "long recipients must wrap onto at least two lines: {field:?} vs {cc:?}"
    );
    assert!(
        field.right() <= 480. - 18.,
        "recipient extends into the margin"
    );
    h.click(Role::Label, "Read the details.");
    h.settle();
    assert!(h.find(Role::Label, zh::SENT_AT).is_some());
    capture(&h, "header-details");
    h.key(Key::Escape);
    h.settle();
    assert!(
        h.app.reading && h.app.local.is_some(),
        "Escape should close the header first"
    );
    assert!(h.find(Role::Label, zh::SENT_AT).is_none());
    assert!(h.find(Role::Label, "10:42").is_some());
    capture(&h, "header-warning");
    h.click(Role::Button, zh::SHOW_HEADERS);
    h.settle();
    assert!(h.find(Role::Label, zh::SENT_AT).is_some());
    assert!(h.find(Role::Label, zh::REPLY_TO).is_some());
    h.click(Role::Button, zh::DETAILS);
    h.settle();
    assert!(h.find(Role::Label, zh::SENT_AT).is_none());
    h.move_to((220., 612.));
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.reading && h.app.local.is_none());
}

#[test]
fn composition_cancellation_keeps_search_and_find_ready_for_typing() {
    for width in [480, 1280] {
        let mut h = window(width);
        h.settle();
        h.shortcut(Shortcut::command('k'));
        h.settle();
        h.compose("qi");
        h.key(Key::Escape);
        h.compose("");
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some(zh::SEARCH));
        h.type_text("骑行");
        h.settle();
        assert_eq!(h.app.inbox.as_ref().unwrap().query, "骑行");

        let row = h
            .all(Role::ListBoxOption)
            .into_iter()
            .find(|row| row.name().is_some_and(|n| n.contains("骑行路线")))
            .unwrap();
        h.click_at(row.center());
        h.settle();
        h.shortcut(Shortcut::command('f'));
        h.settle();
        h.type_text("东");
        h.compose("men");
        h.key(Key::Escape);
        h.compose("");
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some(zh::FIND));
        h.type_text("门");
        h.settle();
        assert!(h.find(Role::Label, "1 / 1").is_some());
        assert_eq!(h.get(Role::TextInput, zh::FIND).node.value(), Some("东门"));
        h.key(Key::Escape);
        h.settle();
        assert!(h.find(Role::TextInput, zh::FIND).is_none());
        assert_eq!(h.app.inbox.as_ref().unwrap().query, "骑行");
    }
}

#[test]
fn dark_search_marks_repeated_hits_and_distinguishes_the_active_match() {
    let mut h = window(1080);
    let inbox = h.app.inbox.as_mut().unwrap();
    let sample = inbox.headers[inbox.selected.unwrap()].sample;
    inbox.samples[sample].subject = "票A1 · 票a1".into();
    h.settle();
    h.click(Role::Button, zh::THEME);
    h.settle();
    h.click(Role::MenuItemCheckBox, "黑暗");
    h.settle();
    h.click(Role::TextInput, zh::SEARCH);
    h.type_text("票a1");
    h.settle();

    let frame = h.snapshot();
    let subject = h
        .all(Role::Label)
        .into_iter()
        .find(|e| e.name() == Some("票A1 · 票a1"))
        .unwrap()
        .rect();
    let marked =
        |x: usize, y: usize| frame.pixels[y * frame.width as usize + x] & 0xffffff == 0x5b4b26;
    let y = subject.y as usize + 2;
    let spans = (subject.x as usize..subject.right() as usize)
        .filter(|&x| marked(x, y) && !marked(x - 1, y))
        .count();
    assert_eq!(spans, 2, "both case variants in the subject must be marked");

    h.shortcut(Shortcut::command('f'));
    h.settle();
    h.type_text("路");
    h.settle();
    assert!(h.find(Role::Label, "1 / 3").is_some());
    let frame = h.snapshot();
    let start = h.get(Role::Button, zh::REPLY).rect().x as usize;
    for color in [0x5b4b26, 0x874615] {
        assert!(
            frame
                .pixels
                .chunks_exact(frame.width as usize)
                .any(|row| row[start..].iter().any(|p| p & 0xffffff == color))
        );
    }
}

#[test]
fn reader_find_tracks_keyboard_direction_composition_and_focus() {
    let mut h = window(1280);
    h.settle();
    h.click_at((355., 266.));
    h.settle();
    let selected = h.app.inbox.as_ref().unwrap().selected.unwrap();
    let inbox = h.app.inbox.as_mut().unwrap();
    let sample = inbox.headers[selected].sample;
    inbox.samples[sample] = mail::parse(
        b"From: a@example.org\r\nSubject: hi\r\n\r\nmatch one\r\nmatch two\r\nmatch three",
    )
    .unwrap();
    h.shortcut(Shortcut::command('f'));
    h.settle();
    h.type_text("match");
    h.settle();
    assert!(h.find(Role::Label, "1 / 3").is_some());
    h.shortcut(Shortcut::new(Key::Enter).shift());
    h.settle();
    assert!(
        h.find(Role::Label, "3 / 3").is_some(),
        "Shift+Enter should wrap to the last match"
    );
    capture(&h, "find-previous");
    h.key(Key::Enter);
    h.settle();
    assert!(
        h.find(Role::Label, "1 / 3").is_some(),
        "Enter should wrap to the first match"
    );
    h.compose("pin");
    h.key(Key::Enter);
    h.settle();
    assert!(
        h.find(Role::Label, "1 / 3").is_some(),
        "the IME owns Enter during composition"
    );
    h.compose("");
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::TextInput, zh::FIND).is_none());
    h.key(Key::Down);
    h.settle();
    assert_eq!(
        h.app.inbox.as_ref().unwrap().selected,
        Some(selected + 1),
        "Escape should restore focus to the list"
    );

    h.click(Role::TextInput, zh::SEARCH);
    h.type_text("骑行");
    h.settle();
    h.shortcut(Shortcut::command('f'));
    h.settle();
    assert!(h.find(Role::TextInput, zh::FIND).is_some());
    h.shortcut(Shortcut::command('f'));
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.search_editing);
    assert_eq!(h.app.inbox.as_ref().unwrap().query, "骑行");

    h.resize(480, 800);
    h.app.reading = true;
    h.settle();
    h.click(Role::Button, zh::MORE);
    h.settle();
    h.click(Role::MenuItem, zh::FIND);
    h.settle();
    assert!(h.find(Role::TextInput, zh::FIND).is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.reading);
    assert!(h.find(Role::TextInput, zh::FIND).is_none());
    h.key(Key::Enter);
    h.settle();
    assert!(h.find(Role::MenuItem, zh::FIND).is_some());
}

fn html_reader(body: &str) -> Harness<Posta> {
    let raw = format!("Subject: Test\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{body}");
    let mut h = window(480);
    h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
    h.app.reading = true;
    h.settle();
    h
}

fn label_pixels(h: &Harness<Posta>, text: &str) -> Vec<u32> {
    // The sample inbox reuses a message across several result rows.
    let rect = h
        .all(Role::Label)
        .into_iter()
        .find(|label| label.name() == Some(text))
        .unwrap_or_else(|| panic!("missing label {text:?}"))
        .rect();
    let frame = h.snapshot();
    frame
        .pixels
        .chunks_exact(frame.width as usize)
        .take(rect.bottom() as usize)
        .skip(rect.y as usize)
        .flat_map(|row| row[rect.x as usize..rect.right() as usize].iter().copied())
        .collect()
}

#[test]
fn reader_rich_text_preserves_weight_and_color_across_groups() {
    let render = |first: bool, second: bool, left: &str, right: &str| {
        let pair = |a: char, b: char, bold: bool, color: &str| {
            let text = format!("{a}<span style='color:{color}'>{b}</span>");
            if bold { format!("<b>{text}</b>") } else { text }
        };
        let body = format!(
            "{}{}",
            pair('甲', '乙', first, left),
            pair('丙', '丁', second, right)
        );
        label_pixels(&html_reader(&body), "甲乙丙丁")
    };
    for first in [false, true] {
        let mixed = render(first, !first, "#247", "#247");
        assert!(
            mixed != render(first, first, "#247", "#247"),
            "second weight lost"
        );
        assert!(
            mixed != render(!first, !first, "#247", "#247"),
            "first weight lost"
        );
        assert!(
            mixed != render(first, !first, "#724", "#247"),
            "first color lost"
        );
        assert!(
            mixed != render(first, !first, "#247", "#724"),
            "second color lost"
        );
    }
}

#[test]
fn reader_rich_text_highlights_the_whole_emoji_for_a_partial_match() {
    let find = |text: &str, query: &str, count: usize| {
        let mut h = html_reader(text);
        h.shortcut(Shortcut::command('f'));
        h.settle();
        h.type_text(query);
        h.settle();
        let mut frames = Vec::new();
        for hit in 1..=count {
            if hit > 1 {
                h.key(Key::Enter);
                h.settle();
            }
            h.get(Role::Label, &format!("{hit} / {count}"));
            let pixels = label_pixels(&h, text);
            assert!(
                pixels.iter().any(|p| p & 0xffffff == 0xffc65c),
                "missing current highlight"
            );
            frames.push(pixels);
        }
        frames
    };
    for (text, count) in [("👩‍💻", 1), ("前👩‍💻👩‍💻后", 2)] {
        let expected = find(text, "👩‍💻", count);
        if count == 2 {
            assert!(expected[0] != expected[1], "current highlight did not move");
        }
        assert!(find(text, "💻", count) == expected, "{text}");
    }
    let family = find("👩‍👩‍👧 👩", "👩", 3);
    assert!(
        family[0] == family[1],
        "two hits share the same family emoji"
    );
    assert!(
        family[1] != family[2],
        "the third hit is outside the family"
    );
}

#[test]
fn reader_rich_text_preserves_an_emoji_split_by_html_color() {
    for (plain, expected, split) in [
        ("👩‍💻", "👩‍💻", "👩‍<span style='color:#247'>💻</span>"),
        (
            "前👩‍💻",
            "前👩‍💻",
            "前<span style='color:#247'>👩‍</span><span style='color:#724'>💻</span>",
        ),
        ("👩‍💻后", "👩‍💻后", "👩‍<span style='color:#247'>💻</span>后"),
        (
            "👩‍💻后",
            "👩‍💻<span style='color:#247'>后</span>",
            "👩‍<span style='color:#247'>💻后</span>",
        ),
        (
            "שלום👩‍💻",
            "שלום👩‍💻",
            "שלום<span style='color:#247'>👩‍</span><span style='color:#724'>💻</span>",
        ),
    ] {
        let original = label_pixels(&html_reader(expected), plain);
        assert!(
            label_pixels(&html_reader(split), plain) == original,
            "{split}"
        );
    }
}

#[test]
fn search_results_highlight_the_whole_emoji_for_a_partial_match() {
    let subject = "前👩‍💻👩‍💻后";
    let search = |query: &str| {
        let mut h = window(1080);
        let inbox = h.app.inbox.as_mut().unwrap();
        let sample = inbox.headers[inbox.selected.unwrap()].sample;
        inbox.samples[sample].subject = subject.into();
        h.settle();
        h.click(Role::TextInput, zh::SEARCH);
        h.type_text(query);
        h.settle();
        label_pixels(&h, subject)
    };
    let expected = search("👩‍💻");
    assert!(expected.iter().any(|p| p & 0xffffff == 0xfff1a6));
    assert!(search("💻") == expected);
}

fn copy_table_value(h: &mut Harness<Posta>, value: &str) {
    let rect = h.get(Role::Label, value).rect();
    let y = rect.y + rect.h / 2.;
    h.drag_at((rect.x + 0.5, y), (rect.right() - 1., y));
    let output = h.shortcut(Shortcut::command('c'));
    assert_eq!(output.clipboard.as_deref(), Some(value), "{rect:?}");
}

#[test]
fn first_row_of_headerless_mail_table_can_be_selected_and_copied() {
    let raw = concat!(
        "Subject: Verification\r\n",
        "Content-Type: text/html; charset=utf-8\r\n\r\n",
        "<table><tr><td>验证码</td><td>  <span>083</span>421\n</td></tr>",
        "<tr><td>含税金额</td><td>¥128.60</td></tr></table>"
    );
    let mut h = window(480);
    h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
    h.app.reading = true;
    h.settle();
    capture(&h, "mail-table-headerless");
    copy_table_value(&mut h, "083421");
    copy_table_value(&mut h, "¥128.60");
    h.click(Role::Button, zh::MORE);
    h.settle();
    let output = h.click(Role::MenuItem, zh::COPY);
    assert_eq!(
        output.clipboard.as_deref(),
        Some("验证码    083421\n含税金额    ¥128.60")
    );
}

#[test]
fn wide_mail_table_scrolls_header_and_values_together() {
    let raw = include_bytes!("../../assets/mail/trip.eml");
    for scale in [1., 1.25, 1.5, 2.] {
        let mut h = Harness::with(
            Setup::new()
                .size(480, 600)
                .scale(scale)
                .fonts(options().fonts)
                .theme(Palette::theme(scale >= 1.5)),
            Posta {
                inbox: Some(Inbox::sample()),
                local: Some(LocalMail::file(mail::parse(raw).unwrap())),
                reading: true,
                ..Posta::default()
            },
        );
        h.settle();
        let date = h.get(Role::Label, "2026-12-20").rect();
        copy_table_value(&mut h, "日期");
        copy_table_value(&mut h, "2026-12-20");
        h.scroll_at((date.x + 5., date.y + 5.), 1400., 0.);
        h.settle();
        let label = h.get(Role::Label, "合计").rect();
        let value = h.get(Role::Label, "¥99.00").rect();
        assert!((label.x - value.x).abs() < 1., "{label:?} {value:?}");
        assert!(
            label.bottom() <= value.y && value.right() <= 480.,
            "{value:?}"
        );
        copy_table_value(&mut h, "¥99.00");
        if scale == 1. || scale == 2. {
            capture(&h, &format!("mail-table-trip-{scale}"));
        }
    }
}

#[test]
fn long_mail_table_keeps_its_header_and_last_row_reachable() {
    let mut raw = String::from(
        "Subject: Shipment\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
        <table><tr><th>承运人</th><th>订单编号</th></tr>",
    );
    for id in 1..=22 {
        raw.push_str(&format!(
            "<tr><td>配送部门 {id}</td><td>ORDER-20261218-0000000000000{id:02}</td></tr>"
        ));
    }
    raw.push_str("</table>");
    let mut h = window(480);
    h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
    h.app.reading = true;
    h.settle();
    let header = h.get(Role::Label, "订单编号").rect();
    let body = h.get(Role::Label, "配送部门 1").rect();
    for _ in 0..3 {
        h.scroll_at((body.x + 5., body.y + 5.), 0., 1900.);
        h.settle();
    }
    capture(&h, "mail-table-long");
    assert_eq!(header, h.get(Role::Label, "订单编号").rect());
    let value = "ORDER-20261218-000000000000022";
    let rect = h.get(Role::Label, value).rect();
    assert!((rect.x - header.x).abs() < 1., "{rect:?} {header:?}");
    assert!(rect.h <= header.h + 1., "order number wrapped: {rect:?}");
    assert!(rect.right() <= 480., "order number clipped: {rect:?}");
    copy_table_value(&mut h, value);

    h.click(Role::Button, zh::MORE);
    h.settle();
    h.click(Role::MenuItem, zh::ZOOM_IN);
    h.settle();
    let enlarged = h.get(Role::Label, value).rect();
    assert!(
        enlarged.h > rect.h && enlarged.h < rect.h * 1.5,
        "{enlarged:?}"
    );
    copy_table_value(&mut h, value);

    let trip = include_bytes!("../../assets/mail/trip.eml");
    h.app.local = Some(LocalMail::file(mail::parse(trip).unwrap()));
    h.settle();
    copy_table_value(&mut h, "2026-12-20");
}

#[test]
fn find_tracks_the_visible_alternative_and_clears_when_switching() {
    let raw=b"From: a@example.org\r\nSubject: hi\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=x\r\n\r\n--x\r\nContent-Type: text/plain\r\n\r\nplain\r\n--x\r\nContent-Type: text/html\r\n\r\n<p>unique <b>unique</b></p>\r\n--x--\r\n";
    let mut h = window(1280);
    h.app.local = Some(LocalMail::file(mail::parse(raw).unwrap()));
    h.settle();
    h.shortcut(Shortcut::command('f'));
    h.settle();
    h.type_text("unique");
    h.settle();
    assert!(h.find(Role::Label, "1 / 2").is_some());
    h.click(Role::Button, zh::MORE);
    h.settle();
    h.click(Role::MenuItem, zh::SOURCE);
    h.settle();
    assert!(h.find(Role::Label, "0 / 0").is_some());
    h.click_at((350.0, 269.0));
    h.settle();
    assert!(h.find(Role::Button, zh::NEXT).is_none());
}

#[test]
fn invalid_file_can_be_dismissed_and_stale_results_do_not_replace_another_letter() {
    let mut h = window(1280);
    let (tx, rx) = mpsc::channel();
    h.app.loading = Some(rx);
    tx.send(mail::parse(b"")).ok().unwrap();
    h.frame();
    assert_eq!(
        h.app.message.map(crate::i18n::Notice::text),
        Some(zh::BAD_MAIL)
    );
    let (tx, rx) = mpsc::channel();
    h.app.loading = Some(rx);
    h.click_at((360.0, 288.0));
    h.settle();
    assert!(
        tx.send(mail::parse(include_bytes!("../../assets/mail/code.eml")))
            .is_err()
    );
    assert!(h.app.local.is_none());
}

fn allow_cover_and_wait(h: &mut Harness<Posta>, listener: &std::net::TcpListener) {
    use std::io::{Read, Write};
    h.click(Role::Button, zh::LOAD_IMAGES);
    let start = std::time::Instant::now();
    let mut served = false;
    while start.elapsed() < Duration::from_secs(5) {
        if let Ok((mut stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut request = [0; 2048];
            let n = stream.read(&mut request).unwrap();
            assert!(request[..n].starts_with(b"GET /cover.png "));
            let data = include_bytes!("../../assets/logo.png");
            write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",data.len()).unwrap();
            stream.write_all(data).unwrap();
            served = true;
        }
        h.frame();
        if served && h.find(Role::Label, zh::LOADING_IMAGES).is_none() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    assert!(served);
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_none());
}

#[test]
fn loading_visible_images_leaves_collapsed_quotes_offline() {
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let raw = format!(
        "Subject: Pictures\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
         <img src='http://{addr}/cover.png' alt='cover'>\
         <blockquote><img src='http://{addr}/previous.png' alt='previous'></blockquote>"
    );
    let mut h = window(480);
    h.app.local = Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap()));
    h.app.reading = true;
    h.settle();
    allow_cover_and_wait(&mut h, &listener);
    h.click(Role::Button, zh::QUOTE);
    h.settle();
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_some());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn nested_quotes_copy_only_expanded_replies_and_reach_the_last_record() {
    let mut h = window(480);
    h.app
        .load(std::path::PathBuf::from("assets/mail/quote.eml"));
    acceptance::wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    let copy = |h: &mut Harness<Posta>| {
        h.click(Role::Button, zh::MORE);
        h.settle();
        let text = h.click(Role::MenuItem, zh::COPY).clipboard.unwrap();
        h.settle();
        text
    };
    let original = copy(&mut h);
    assert!(original.contains("三楼星河会议室"));
    assert!(!original.contains("沐言写道"));
    h.click(Role::Button, zh::QUOTE);
    h.settle();
    let first = copy(&mut h);
    assert!(first.contains("沐言写道"));
    assert!(!first.contains("评审记录"));
    h.click(Role::Button, zh::QUOTE);
    h.settle();
    capture(&h, "quote-nested");
    assert!(copy(&mut h).contains("评审记录 45"));
    h.scroll_at((235., 500.), 0., 10000.);
    h.settle();
    capture(&h, "quote-last");
    let last = h
        .get(Role::Label, "评审记录 45　请核对交互流程和视觉规范。")
        .rect();
    assert!(last.y > 0. && last.bottom() <= 800., "{last:?}");
    h.scroll_at((235., 500.), 0., -10000.);
    h.settle();
    let outer = h
        .all(Role::Button)
        .into_iter()
        .find(|b| b.name() == Some(zh::UNQUOTE))
        .unwrap()
        .center();
    h.click_at(outer);
    h.settle();
    assert_eq!(copy(&mut h), original);
}

#[test]
fn remote_content_needs_a_new_click_each_time() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    listener.set_nonblocking(true).unwrap();
    let eml = format!(
        "From: a@example.org\r\nSubject: hi\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hello</p><img src=\"http://{addr}/cover.png\" alt=\"cover\">"
    );
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("photos.eml");
    std::fs::write(&path, eml.as_bytes()).unwrap();
    let mut h = window(1280);
    let open = |h: &mut Harness<Posta>| {
        h.app.load(path.clone());
        acceptance::wait_until(h, |app| app.local.is_some());
        h.settle();
    };
    open(&mut h);
    let notice = h.find(Role::Label, zh::REMOTE).unwrap();
    assert!(notice.center().1 < h.find(Role::Label, "hi").unwrap().center().1);
    capture(&h, "remote-banner");
    h.resize(480, 600);
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.settle();
    capture(&h, "remote-narrow-dark");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    allow_cover_and_wait(&mut h, &listener);
    h.app.back();
    open(&mut h);
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_some());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    h.app.settings.block_remote = false;
    h.app.reader.set_plain(true);
    h.settle();
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    h.app.reader.set_plain(false);
    let start = std::time::Instant::now();
    let mut requests = 0;
    while start.elapsed() < Duration::from_secs(5) {
        h.frame();
        if let Ok((mut stream, _)) = listener.accept() {
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .unwrap();
            let mut request = [0; 2048];
            let n = stream.read(&mut request).unwrap();
            assert!(request[..n].starts_with(b"GET /cover.png "));
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
            requests += 1;
        }
        if h.find(Role::Label, zh::IMAGE_FAILED).is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(15));
    }
    h.settle();
    assert_eq!(requests, 1);
    assert!(h.find(Role::Label, zh::IMAGE_FAILED).is_some());
    h.app.settings.block_remote = true;
    h.settle();
    assert!(h.find(Role::Label, zh::REMOTE).is_some());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn remote_content_consent_expires_on_automatic_selection_change() {
    use crate::{account::Account, outbox::Store};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let address = listener.local_addr().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("photos@example.org");
    account.paused = true;
    account.save(&db, None).unwrap();
    db.0.execute(
        "INSERT INTO folders VALUES(?1,'INBOX',1), (?1,'Junk',1)",
        [&account.id],
    )
    .unwrap();
    for uid in [1, 2] {
        let eml = format!(
            "From: a@example.org\r\nSubject: Message {uid}\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<img src=\"http://{address}/cover.png\" alt=\"cover\">"
        );
        db.0.execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES(?1,'INBOX',1,?2,?2,'test','a@example.org','Photos','',0,0,0,?3)",
            rusqlite::params![account.id,uid,eml.as_bytes()],
        ).unwrap();
    }
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let wait_for_message = |h: &mut Harness<Posta>, subject: &str| {
        acceptance::wait_until(h, |app| {
            app.live
                .as_ref()
                .unwrap()
                .body
                .as_ref()
                .is_some_and(|mail| mail.subject == subject)
        });
        h.settle();
    };
    wait_for_message(&mut h, "Message 2");
    allow_cover_and_wait(&mut h, &listener);
    db.0.execute("UPDATE messages SET starred=1 WHERE uid=2", [])
        .unwrap();
    h.app.live.as_mut().unwrap().snapshot = true;
    acceptance::wait_until(&mut h, |app| app.inbox.as_ref().unwrap().headers[0].starred);
    h.settle();
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_none());
    db.0.execute("UPDATE messages SET folder='Junk' WHERE uid=2", [])
        .unwrap();
    h.app.live.as_mut().unwrap().snapshot = true;
    wait_for_message(&mut h, "Message 1");
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_some());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[test]
fn remote_content_respects_junk_and_cancels_queued_requests_on_settings_change() {
    use crate::{account::Account, outbox::Store};
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let addr = listener.local_addr().unwrap();
    let eml = format!(
        "From: test@example.org\r\nSubject: Photos\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<img src=\"http://{addr}/one.png\" alt=\"one\"><img src=\"http://{addr}/two.png\" alt=\"two\">"
    );
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("reader@example.org");
    account.paused = true;
    account.save(&db, None).unwrap();
    db.0.execute(
        "INSERT INTO folders VALUES(?1,'INBOX',1), (?1,'Junk',1)",
        [&account.id],
    )
    .unwrap();
    db.0.execute("INSERT INTO roles VALUES(?1,'junk','Junk')", [&account.id])
        .unwrap();
    db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
        VALUES(?1,'Junk',1,1,1,'test','test@example.org','Photos','',0,0,0,?2)",rusqlite::params![account.id,eml.as_bytes()]).unwrap();
    db.change(
        db.0.last_insert_rowid(),
        crate::organize::Change::Star(true),
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.settings.block_remote = false;
    let inbox = h.app.inbox.as_mut().unwrap();
    assert!(inbox.records[0].junk && inbox.visible.is_empty());
    let junk = inbox
        .folders
        .iter()
        .position(|(_, name)| name == "Junk")
        .unwrap();
    inbox.folder = crate::components::library::Folder::Server(junk);
    inbox.refresh();
    let start = std::time::Instant::now();
    while h.find(Role::Label, zh::JUNK_BLOCKED).is_none() {
        h.frame();
        assert!(start.elapsed() < Duration::from_secs(6));
        thread::sleep(Duration::from_millis(10));
    }
    h.settle();
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(h.app.inbox.as_ref().unwrap().records[0].pending);
    h.app.live.as_mut().unwrap().actions.selecting = true;
    h.settle();
    assert!(h.find(Role::Button, zh::NOT_JUNK).is_none());
    assert!(h.find(Role::Label, &zh::batch_title(0)).is_some());
    assert!(h.find(Role::Label, zh::JUNK_BLOCKED).is_none());
    h.app.live.as_mut().unwrap().actions.selecting = false;
    h.settle();
    capture(&h, "privacy-junk");
    let key = h.app.inbox.as_ref().unwrap().key().unwrap();
    click_banner(&mut h, zh::JUNK_BLOCKED, zh::NOT_JUNK);
    let queued: i64 = db.0.query_row(
        "SELECT message FROM actions WHERE folder='Junk' AND kind='move' AND target='INBOX' AND phase='ready'",
        [], |row| row.get(0),
    ).unwrap();
    assert_eq!(queued, key);
    assert!(h.find(Role::Label, zh::JUNK_BLOCKED).is_some());
    assert!(h.find(Role::Button, zh::NOT_JUNK).is_none());
    assert!(h.find(Role::Label, zh::RESTORE_PENDING).is_some());
    capture(&h, "restore-pending");
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    db.0.execute(
        "DELETE FROM actions WHERE kind='move' AND message=?1",
        [key],
    )
    .unwrap();
    db.0.execute(
        "UPDATE messages SET folder='INBOX' WHERE account=?1 AND folder='Junk'",
        [&account.id],
    )
    .unwrap();
    h.app.inbox = Some(h.app.live.as_ref().unwrap().inbox().unwrap());
    assert!(!h.app.inbox.as_ref().unwrap().records[0].junk);
    let (mut stream, _) = loop {
        h.frame();
        if let Ok(pair) = listener.accept() {
            break pair;
        }
        assert!(start.elapsed() < Duration::from_secs(8));
        thread::sleep(Duration::from_millis(10));
    };
    stream.set_nonblocking(false).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut request = [0; 2048];
    assert!(stream.read(&mut request).unwrap() > 0);
    h.click(Role::Button, zh::SETTINGS);
    h.settle();
    h.click(Role::Link, zh::READING_PRIVACY);
    h.settle();
    h.click(Role::Switch, zh::BLOCK_REMOTE);
    h.settle();
    assert!(h.app.settings.block_remote);
    stream
        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .unwrap();
    drop(stream);
    h.click(Role::Button, zh::RETURN_MAIL);
    h.settle();
    assert!(h.find(Role::Button, zh::LOAD_IMAGES).is_some());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

fn click_banner(h: &mut Harness<Posta>, label: &str, action: &str) {
    let banner = h.find(Role::Label, label).unwrap();
    let button = h
        .all(Role::Button)
        .into_iter()
        .find(|button| {
            button.name() == Some(action) && (button.center().1 - banner.center().1).abs() < 2.
        })
        .unwrap();
    h.click_at(button.center());
    h.settle();
}

#[test]
fn trash_banner_restores_only_the_selected_mail_and_resumes_its_reminder_once() {
    use crate::{account::Account, organize::Change, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("archive@example.org");
    account.paused = true;
    account.pop = true;
    account.save(&db, None).unwrap();
    db.0.execute(
        "INSERT INTO folders VALUES(?1,'INBOX',0), (?1,'Trash',0)",
        [&account.id],
    )
    .unwrap();
    db.0.execute(
        "INSERT INTO roles VALUES(?1,'trash','Trash')",
        [&account.id],
    )
    .unwrap();
    let wire = b"From: example@example.org\r\nSubject: Trip\r\n\r\nHello";
    for uid in [1, 2] {
        db.0.execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES(?1,'INBOX',0,?2,?2,'test','example@example.org','Trip','',0,0,0,?3)",
            rusqlite::params![account.id,uid,wire.as_slice()],
        ).unwrap();
    }
    let key = db.0.last_insert_rowid();
    let other =
        db.0.query_row("SELECT key FROM messages WHERE uid=1", [], |row| row.get(0))
            .unwrap();
    let due = crate::outbox::now() + 3600;
    db.schedule(key, due, due - 60).unwrap();
    for id in [other, key] {
        db.change(id, Change::Move("Trash".into())).unwrap();
    }
    assert!(db.claim_reminders(due).unwrap().is_empty());
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut inbox = live.inbox().unwrap();
    inbox.folder = crate::components::library::Folder::Server(0);
    inbox.refresh();
    assert_eq!(inbox.key(), Some(key));
    let mut h = window(1280);
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    let wait_for = |h: &mut Harness<Posta>, id| {
        acceptance::wait_until(h, |app| {
            app.live
                .as_ref()
                .is_some_and(|live| live.loaded == Some(id) && live.body.is_some())
        });
        h.settle();
    };
    wait_for(&mut h, key);
    capture(&h, "trash-banner");
    click_banner(&mut h, zh::TRASH_PAUSED, zh::RESTORE_MAIL);
    wait_for(&mut h, other);
    assert!(h.find(Role::Label, zh::TRASH_PAUSED).is_none());
    assert!(h.find(Role::Label, zh::TRASH_FOLDER).is_some());
    assert_eq!(db.locate(key).unwrap().folder, "INBOX");
    assert_eq!(db.locate(other).unwrap().folder, "Trash");
    let reminders = db.claim_reminders(due).unwrap();
    assert_eq!(reminders.len(), 1);
    assert_eq!(reminders[0].key, key);
    assert!(db.claim_reminders(due).unwrap().is_empty());
}

#[test]
#[ignore = "release scrolling measurement"]
fn scroll_profile() {
    let mut h = window(1280);
    h.settle();
    for sync in [false, true] {
        if sync {
            h.key(Key::F5);
        }
        let previous_top = h.app.top.0;
        let mut samples = Vec::new();
        for _ in 0..600 {
            let start = std::time::Instant::now();
            h.scroll_at((365.0, 460.0), 0.0, 45.0);
            samples.push(start.elapsed().as_micros());
        }
        samples.sort_unstable();
        eprintln!(
            "sync={sync} p95={}us top={:?} pending={}",
            samples[569],
            h.app.top,
            h.app.inbox.as_ref().unwrap().pending
        );
        assert!(h.app.top.0 > previous_top + 250);
        assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(0));
        if sync {
            assert!(h.app.inbox.as_ref().unwrap().pending > 0);
        }
    }
}

#[test]
#[ignore = "local visual checks"]
fn render_samples() {
    let mut h = window(1280);
    h.settle();
    capture(&h, "inbox");
    h.click_at((364.0, 613.0));
    h.settle();
    capture(&h, "trip");
    h.click_at((337.0, 184.0));
    h.click(Role::Button, zh::NEW);
    h.settle();
    capture(&h, "compose");
    h.click(Role::Button, zh::MINIMIZE);
    h.click(Role::Button, zh::THEME);
    h.settle();
    h.click(Role::MenuItemCheckBox, "黑暗");
    h.settle();
    assert!(h.ctx.theme().is_dark());
    assert_eq!(h.snapshot().pixels[20 * 1280 + 800] & 0xffffff, 0x1f2023);
    capture(&h, "dark");
    h.resize(480, 600);
    h.settle();
    capture(&h, "narrow");
    for scale in [1.0, 1.25, 1.5, 2.0] {
        let mut h = Harness::with(
            Setup::new()
                .size(1080, 720)
                .scale(scale)
                .fonts(options().fonts)
                .theme(Palette::theme(false)),
            Posta {
                inbox: Some(Inbox::sample()),
                ..Posta::default()
            },
        );
        h.settle();
        h.click(Role::Button, zh::NEW);
        h.settle();
        assert!(h.app.editor.is_some());
        assert_eq!(h.snapshot().width, (1080.0 * scale) as u32);
    }
}

fn capture(h: &Harness<Posta>, name: &str) {
    let snap = h.snapshot();
    // Keep rendering checks active in debug runs, while writing sample PNGs only in Release
    // or when explicitly requested via POSTA_CAPTURE.
    if cfg!(debug_assertions) && std::env::var_os("POSTA_CAPTURE").is_none() {
        return;
    }
    let path = format!("target/{name}.png");
    let mut encoder = png::Encoder::new(
        std::fs::File::create(path).unwrap(),
        snap.width,
        snap.height,
    );
    encoder.set_color(png::ColorType::Rgb);
    let mut writer = encoder.write_header().unwrap();
    let pixels: Vec<_> = snap
        .pixels
        .iter()
        .flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
        .collect();
    writer.write_image_data(&pixels).unwrap();
}

#[test]
fn wizard_cancels_active_connection_and_keeps_the_form_for_retry() {
    use crate::{
        account::{Account, Endpoint},
        components::wizard::Wizard,
    };
    use std::{io::Read, net::TcpListener, time::Instant};

    let dir = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let incoming = TcpListener::bind("127.0.0.1:0").unwrap();
    let outgoing = TcpListener::bind("127.0.0.1:0").unwrap();
    for listener in [&incoming, &outgoing] {
        listener.set_nonblocking(true).unwrap();
    }
    let mut profile = Account::preset("mail@example.org");
    profile.incoming = Endpoint::new(
        "127.0.0.1",
        incoming.local_addr().unwrap().port(),
        &profile.email,
    );
    profile.incoming.proxy.clear();
    profile.incoming.starttls = true;
    profile.outgoing = Endpoint::new(
        "127.0.0.1",
        outgoing.local_addr().unwrap().port(),
        &profile.email,
    );
    live.wizard = Some(Wizard::new(Some(&profile)));
    let mut h = window(640);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
    h.type_text("synthetic");
    for _ in 0..2 {
        h.click(Role::Button, "测试连接");
        h.frame();
        assert!(h.find(Role::Label, "等待测试").is_some());
        let started = Instant::now();
        let mut peer = loop {
            match incoming.accept() {
                Ok((socket, _)) => break socket,
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                    assert!(started.elapsed() < Duration::from_secs(3));
                    std::thread::sleep(Duration::from_millis(5));
                }
                Err(error) => panic!("{error}"),
            }
        };
        h.click(Role::Button, "取消测试");
        h.settle();
        peer.set_nonblocking(false).unwrap();
        peer.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert_eq!(peer.read(&mut [0]).unwrap(), 0);
        assert!(h.find(Role::Button, "测试连接").is_some());
    }
    assert_eq!(
        outgoing.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
    assert!(
        !dir.path()
            .join("cache")
            .join(crate::diagnostics::LOGS[0])
            .exists()
    );
    assert!(
        Account::load(&h.app.live.as_ref().unwrap().store)
            .unwrap()
            .is_empty()
    );
}

fn wait_for_wizard_action(h: &mut Harness<Posta>, label: &str) {
    let started = std::time::Instant::now();
    loop {
        h.frame();
        if h.find(Role::Button, label).is_some() {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(12),
            "missing action {label}"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    h.settle();
}

#[test]
fn wizard_reports_the_failing_tls_endpoint_before_saving_or_retrying() {
    use crate::{
        account::{Account, Endpoint, loopback::serve_pop},
        components::wizard::Wizard,
    };
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };

    let dir = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut account = Account::preset("mail@example.org");
    account.label = "工作".into();
    account.pop = true;
    account.paused = true;
    let (incoming, receive) = serve_pop(2, 1);
    account.incoming = incoming;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    account.outgoing = Endpoint::new("127.0.0.1", port, "login");
    account.outgoing.starttls = true;
    live.wizard = Some(Wizard::new(Some(&account)));
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
    h.type_text("synthetic");
    h.click(Role::Button, "测试连接");
    let started = std::time::Instant::now();
    loop {
        h.frame();
        if h.find(Role::Label, zh::CHECKING_SMTP).is_some() {
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
        std::thread::sleep(Duration::from_millis(10));
    }
    receive.join().unwrap();
    assert!(h.find(Role::Label, zh::CONNECTED).is_some());
    assert!(h.find(Role::Button, "仅保存收信").is_none());
    h.frame();
    capture(&h, "wizard-testing");
    listener.set_nonblocking(true).unwrap();
    let mut peer = BufReader::new(loop {
        match listener.accept() {
            Ok((socket, _)) => break socket,
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                assert!(started.elapsed() < Duration::from_secs(12));
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(error) => panic!("{error}"),
        }
    });
    peer.get_mut().set_nonblocking(false).unwrap();
    peer.get_mut()
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    peer.get_mut().write_all(b"220 hello\r\n").unwrap();
    let mut line = String::new();
    peer.read_line(&mut line).unwrap();
    assert!(line.starts_with("EHLO "));
    peer.get_mut().write_all(b"250 local\r\n").unwrap();
    wait_for_wizard_action(&mut h, "仅保存收信");
    assert_eq!(peer.read_line(&mut line).unwrap(), 0);
    assert!(h.find(Role::Label, zh::TLS_FAILED).is_some());
    assert!(h.find(Role::Label, zh::SMTP_PENDING).is_some());
    capture(&h, "wizard-tls");
    let target = zh::connection_tls_target("工作", zh::SMTP_SEND, "127.0.0.1", port);
    assert!(
        h.all(Role::Alert)
            .iter()
            .any(|alert| alert.node.value() == Some(target.as_str()))
    );
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.settle();
    capture(&h, "wizard-tls-dark");
    h.click(Role::Button, zh::CONNECTION_DETAILS);
    h.settle();
    assert!(
        h.all(Role::Label)
            .iter()
            .all(|l| !l.name().unwrap_or_default().contains("synthetic"))
    );
    drop(listener);
    h.click(Role::Button, zh::RETEST);
    wait_for_wizard_action(&mut h, "返回修改");
    assert!(h.find(Role::Button, "仅保存收信").is_none());
    h.click(Role::Button, "返回修改");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, "账户短名").node.value(),
        Some("工作")
    );
    assert!(
        Account::load(&h.app.live.as_ref().unwrap().store)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn wizard_offers_imap_after_uidl_rejection_and_keeps_the_pop_profile() {
    use crate::{
        account::{
            Account,
            loopback::{probe_smtp, reject_uidl},
        },
        components::wizard::Wizard,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut account = Account::preset("pop@example.org");
    account.pop = true;
    account.paused = true;
    account.save(&live.store, None).unwrap();
    let (incoming, receive) = reject_uidl();
    let (outgoing, send) = probe_smtp(true, "synthetic");
    account.incoming = incoming;
    account.outgoing = outgoing;
    live.wizard = Some(Wizard::new(Some(&account)));
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
    h.type_text("synthetic");
    h.click(Role::Button, "测试连接");
    wait_for_wizard_action(&mut h, zh::SWITCH_IMAP);
    receive.join().unwrap();
    send.join().unwrap();
    capture(&h, "wizard-uidl");
    assert!(h.find(Role::Button, "保存并同步").is_none());
    h.click(Role::Button, "改用 IMAP");
    h.settle();
    capture(&h, "wizard-switch");
    assert!(h.find(Role::Button, "测试连接").is_some());
    assert!(h.find(Role::Button, "保存并同步").is_none());
    h.click(Role::Button, "取消");
    h.settle();
    let live = h.app.live.as_ref().unwrap();
    assert!(live.wizard.is_none());
    let saved = Account::load(&live.store).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, account.id);
    assert!(saved[0].pop && saved[0].primary);
}

#[test]
fn wizard_saves_sync_options_and_changes_the_default_only_when_selected() {
    use crate::{
        account::{
            Account,
            loopback::{probe_imap, probe_smtp},
        },
        components::wizard::Wizard,
    };
    let dir = tempfile::tempdir().unwrap();
    for (name, choose_default) in [("first", false), ("second", false), ("third", true)] {
        let mut live = live::Live::open(dir.path().to_owned()).unwrap();
        let first = live.accounts.is_empty();
        let mut profile = Account::preset(&format!("{name}@example.org"));
        profile.paused = true;
        let (incoming, receive) = probe_imap();
        let (outgoing, send) = probe_smtp(
            true,
            if choose_default {
                "outgoing-test"
            } else {
                "synthetic"
            },
        );
        profile.incoming = incoming;
        profile.outgoing = outgoing;
        live.wizard = Some(Wizard::new(Some(&profile)));
        let mut h = window(if first { 1280 } else { 480 });
        h.app.inbox = Some(live.inbox().unwrap());
        h.app.live = Some(live);
        h.settle();
        h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
        h.type_text("synthetic");
        if choose_default {
            h.click(Role::PasswordInput, zh::SMTP_PASSWORD);
            h.type_text("outgoing-test");
        }
        h.click(Role::Button, "测试连接");
        wait_for_wizard_action(&mut h, "保存并同步");
        receive.join().unwrap();
        send.join().unwrap();
        assert_eq!(
            h.get(Role::ComboBox, zh::SYNC_RANGE).node.value(),
            Some("近 90 天")
        );
        assert_eq!(
            h.get(Role::ComboBox, zh::AUTO_RECEIVE).node.value(),
            Some(zh::IMMEDIATE_RECEIVE)
        );
        let sender = h.get(Role::CheckBox, zh::MAKE_DEFAULT_SENDER);
        assert_eq!(sender.node.is_disabled(), first);
        if first {
            capture(&h, "wizard-ready");
        }
        if choose_default {
            h.click(Role::CheckBox, zh::MAKE_DEFAULT_SENDER);
            h.settle();
            h.click(Role::ComboBox, zh::SYNC_RANGE);
            h.settle();
            h.click(Role::ListBoxOption, "近 30 天");
            h.settle();
            h.click(Role::ComboBox, zh::AUTO_RECEIVE);
            h.settle();
            h.click(Role::ListBoxOption, "仅手动");
            h.settle();
            capture(&h, "wizard-ready-narrow");
        }
        h.click(Role::Button, "保存并同步");
        h.settle();
        assert!(h.app.live.as_ref().unwrap().wizard.is_none());
        let passwords = h.app.live.as_ref().unwrap().workers[&profile.id]
            .passwords
            .as_ref()
            .unwrap();
        assert!(passwords.incoming.as_str() == "synthetic");
        assert!(
            passwords.smtp().as_str()
                == if choose_default {
                    "outgoing-test"
                } else {
                    "synthetic"
                }
        );
        drop(h);
        let reopened = live::Live::open(dir.path().to_owned()).unwrap();
        let saved = reopened
            .accounts
            .iter()
            .find(|p| p.id == profile.id)
            .unwrap();
        assert_eq!(saved.primary, first || choose_default);
        assert_eq!(saved.days, if choose_default { 30 } else { 90 });
        assert_eq!(saved.interval, if choose_default { u32::MAX } else { 0 });
        let primary: Vec<_> = reopened
            .accounts
            .iter()
            .filter(|p| p.primary)
            .map(|p| p.email.as_str())
            .collect();
        assert_eq!(
            primary,
            [if choose_default {
                "third@example.org"
            } else {
                "first@example.org"
            }]
        );
    }
}

#[test]
fn wizard_saves_only_receiving_then_repairs_smtp_for_the_same_account() {
    use crate::{
        account::{
            Account,
            loopback::{probe_smtp, serve_pop},
        },
        components::wizard::Wizard,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut account = Account::preset("mail@example.org");
    account.pop = true;
    account.paused = true;
    account.can_send = true;
    account.size = Some(800000);
    let (incoming, receive) = serve_pop(4, 3);
    let (outgoing, send) = probe_smtp(false, "synthetic");
    account.incoming = incoming;
    account.outgoing = outgoing;
    live.wizard = Some(Wizard::new(Some(&account)));
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
    h.type_text("synthetic");
    h.click(Role::Button, "测试连接");
    wait_for_wizard_action(&mut h, "仅保存收信");
    assert!(h.find(Role::Button, "改用 IMAP").is_some());
    receive.join().unwrap();
    send.join().unwrap();
    h.settle();
    assert!(h.find(Role::Label, "已连接").is_some());
    assert!(h.find(Role::Label, "发信待配置").is_some());
    assert!(h.find(Role::CheckBox, zh::MAKE_DEFAULT_SENDER).is_none());
    assert!(h.find(Role::ComboBox, zh::SYNC_RANGE).is_none());
    assert_eq!(
        h.get(Role::ComboBox, zh::AUTO_RECEIVE).node.value(),
        Some("每 5 分钟")
    );
    capture(&h, "wizard-receive-only");
    h.click(Role::Button, "仅保存收信");
    h.settle();
    let live = h.app.live.as_ref().unwrap();
    assert!(live.wizard.is_none());
    assert!(live.workers[&account.id].passwords.is_some());
    let accounts = Account::load(&live.store).unwrap();
    assert_eq!(accounts.len(), 1);
    assert!(accounts[0].pop && accounts[0].vault.is_none());
    assert!(!accounts[0].can_send);
    assert_eq!(accounts[0].size, None);
    drop(h);
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    assert!(live.workers[&account.id].passwords.is_none());
    assert!(!live.accounts[0].can_send);

    let mut restored = live.accounts[0].clone();
    let (incoming, receive) = serve_pop(4, 3);
    let (outgoing, send) = probe_smtp(true, "synthetic");
    restored.incoming = incoming;
    restored.outgoing = outgoing;
    let mut live = live;
    live.wizard = Some(Wizard::new(Some(&restored)));
    let mut h = window(640);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
    h.type_text("synthetic");
    h.click(Role::Button, "测试连接");
    wait_for_wizard_action(&mut h, "保存并同步");
    receive.join().unwrap();
    send.join().unwrap();
    h.click(Role::Button, "保存并同步");
    h.settle();
    let saved = Account::load(&h.app.live.as_ref().unwrap().store).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].id, account.id);
    assert!(saved[0].can_send);
    assert_eq!(saved[0].size, Some(900000));
}

fn type_welcome_email(h: &mut Harness<Posta>, username: &str, domain: &str) {
    h.click(Role::TextInput, zh::ACCOUNT_USERNAME);
    h.type_text(username);
    h.click(Role::TextInput, zh::ACCOUNT_DOMAIN);
    h.type_text(domain);
    h.settle();
}

#[test]
fn wizard_splits_pasted_addresses_before_submission_and_domain_changes() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    h.click(Role::TextInput, zh::ACCOUNT_USERNAME);
    h.ctx.input.text.push_str("Reader@QQ.COM");
    h.shortcut(Shortcut::command('v'));
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_USERNAME).node.value(),
        Some("Reader")
    );
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("qq.com")
    );
    h.key(Key::Enter);
    h.settle();
    assert!(h.find(Role::Label, "连接QQ 邮箱").is_some());
    h.click(Role::TextInput, zh::ACCOUNT_USERNAME);
    h.shortcut(Shortcut::command('a'));
    h.ctx.input.text.push_str("next@icloud.com");
    h.shortcut(Shortcut::command('v'));
    h.settle();
    assert!(h.find(Role::Label, "连接iCloud").is_some());
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    h.click(Role::MenuItem, "qq.com");
    h.settle();
    h.click(Role::Button, zh::MANUAL_SETUP);
    h.settle();
    for label in ["收信 · IMAP · 登录用户名", "发信 · SMTP · 登录用户名"] {
        assert_eq!(
            h.get(Role::TextInput, label).node.value(),
            Some("next@qq.com")
        );
    }
}

#[test]
fn wizard_tracks_the_new_address_only_for_automatic_logins() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    type_welcome_email(&mut h, "first", "qq.com");
    h.click(Role::Button, "继续");
    h.settle();
    h.click(Role::Button, zh::MANUAL_SETUP);
    h.settle();
    let receive = "收信 · IMAP · 登录用户名";
    let send = "发信 · SMTP · 登录用户名";
    h.click(Role::TextInput, receive);
    h.key(Key::Home);
    h.type_text("custom-");
    h.settle();
    h.click(Role::TextInput, zh::ACCOUNT_USERNAME);
    h.key(Key::Home);
    h.type_text("new-");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_USERNAME).node.value(),
        Some("new-first")
    );
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("qq.com")
    );
    assert_eq!(
        h.get(Role::TextInput, receive).node.value(),
        Some("custom-first@qq.com")
    );
    assert_eq!(
        h.get(Role::TextInput, send).node.value(),
        Some("new-first@qq.com")
    );

    h.click(Role::TextInput, send);
    h.shortcut(Shortcut::command('a'));
    h.type_text("fixed-login");
    h.click(Role::TextInput, receive);
    h.shortcut(Shortcut::command('a'));
    h.key(Key::Backspace);
    h.click(Role::TextInput, zh::ACCOUNT_USERNAME);
    h.shortcut(Shortcut::command('a'));
    h.key(Key::Backspace);
    h.type_text("next");
    h.click(Role::TextInput, zh::ACCOUNT_DOMAIN);
    h.shortcut(Shortcut::command('a'));
    h.key(Key::Backspace);
    h.type_text("@Example.ORG.");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, receive).node.value(),
        Some("next@example.org")
    );
    assert_eq!(
        h.get(Role::TextInput, send).node.value(),
        Some("fixed-login")
    );
}

#[test]
fn wizard_rematches_servers_on_the_preset_page() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    type_welcome_email(&mut h, "mail", "qq.com");
    h.click(Role::Button, "继续");
    h.settle();
    assert!(h.find(Role::Label, "连接QQ 邮箱").is_some());
    h.click(Role::TextInput, zh::ACCOUNT_DOMAIN);
    h.shortcut(Shortcut::command('a'));
    h.ctx.input.text.push_str("@QQ.COM.");
    h.shortcut(Shortcut::command('v'));
    h.settle();
    assert!(!h.get(Role::Button, "测试连接").node.is_disabled());
    h.click(Role::TextInput, zh::ACCOUNT_LABEL);
    h.shortcut(Shortcut::command('a'));
    h.type_text("生活");
    h.click(Role::TextInput, zh::ACCOUNT_DOMAIN);
    h.shortcut(Shortcut::command('a'));
    h.type_text("example.org");
    h.settle();
    assert!(h.get(Role::Button, "测试连接").node.is_disabled());
    assert!(
        h.all(Role::Alert)
            .iter()
            .any(|alert| alert.node.value() == Some(zh::NO_PRESET))
    );
    h.click(Role::TextInput, zh::ACCOUNT_DOMAIN);
    h.shortcut(Shortcut::command('a'));
    h.type_text("icloud.com");
    h.settle();
    assert!(h.find(Role::Label, "连接iCloud").is_some());
    assert!(!h.get(Role::Button, "测试连接").node.is_disabled());
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_LABEL).node.value(),
        Some("生活")
    );
    h.resize(480, 800);
    h.settle();
    capture(&h, "wizard-preset-narrow");
    let username = h.get(Role::TextInput, zh::ACCOUNT_USERNAME).rect();
    let domain = h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).rect();
    let label = h.get(Role::TextInput, zh::ACCOUNT_LABEL).rect();
    assert!(domain.x > username.x && domain.right() <= 480.);
    assert!(domain.y + domain.h <= label.y);
    h.resize(420, 800);
    h.ctx.set_themes(Palette::theme(true), Palette::theme(true));
    h.settle();
    let domain = h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).rect();
    let label = h.get(Role::TextInput, zh::ACCOUNT_LABEL).rect();
    assert!(domain.right() <= 420.);
    assert!(domain.y + domain.h <= label.y);
    capture(&h, "wizard-preset-dark");
    h.click(Role::Button, zh::MANUAL_SETUP);
    h.settle();
    for (label, expected) in [
        ("收信 · IMAP · 服务器", "imap.mail.me.com"),
        ("收信 · IMAP · 登录用户名", "mail@icloud.com"),
        ("发信 · SMTP · 服务器", "smtp.mail.me.com"),
        ("发信 · SMTP · 登录用户名", "mail@icloud.com"),
        ("发信 · SMTP · 端口", "587"),
    ] {
        assert_eq!(h.get(Role::TextInput, label).node.value(), Some(expected));
    }
}

#[test]
fn welcome_accepts_custom_domain_and_remembers_it_when_returning() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    assert!(h.find(Role::Button, "Gmail").is_none());
    type_welcome_email(&mut h, "mail", "@Corp.Example.");
    h.click(Role::Button, "继续");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_USERNAME).node.value(),
        Some("mail")
    );
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("corp.example")
    );
    assert!(h.find(Role::TextInput, "收信 · IMAP · 服务器").is_some());
    h.click(Role::Button, "上一步");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_USERNAME).node.value(),
        Some("mail")
    );
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("corp.example")
    );
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    assert!(h.find(Role::MenuItem, "corp.example").is_some());
}

#[test]
fn welcome_domain_menu_offers_presets() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    for domain in [
        "qq.com",
        "163.com",
        "126.com",
        "yeah.net",
        "aliyun.com",
        "icloud.com",
        "fastmail.com",
        "gmail.com",
    ] {
        assert!(h.find(Role::MenuItem, domain).is_some(), "{domain}");
    }
}

#[test]
fn manual_setup_accepts_tencent_exmail_servers() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    type_welcome_email(&mut h, "mail", "corp.example");
    h.click(Role::Button, "继续");
    h.settle();
    assert!(h.find(Role::Label, zh::MANUAL_SETUP).is_some());
    assert_eq!(
        h.get(Role::TextInput, "收信 · IMAP · 服务器").node.value(),
        Some("")
    );
    h.click(Role::TextInput, "收信 · IMAP · 服务器");
    h.type_text("imap.exmail.qq.com");
    h.click(Role::TextInput, "发信 · SMTP · 服务器");
    h.type_text("smtp.exmail.qq.com");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, "收信 · IMAP · 服务器").node.value(),
        Some("imap.exmail.qq.com")
    );
    assert_eq!(
        h.get(Role::TextInput, "发信 · SMTP · 服务器").node.value(),
        Some("smtp.exmail.qq.com")
    );
}

#[test]
fn welcome_domain_menu_selects_a_preset_domain() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    h.click(Role::MenuItem, "qq.com");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("qq.com")
    );
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    assert!(h.find(Role::MenuItem, "gmail.com").is_some());
}

#[test]
fn welcome_does_not_remember_invalid_domains() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    type_welcome_email(&mut h, "mail", "bad domain");
    h.click(Role::Button, "继续");
    h.settle();
    assert!(h.find(Role::TextInput, zh::ACCOUNT_USERNAME).is_some());
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    assert!(h.find(Role::MenuItem, "bad domain").is_none());
}

#[test]
fn empty_profile_opens_wizard_and_local_cache_reopens_offline() {
    let dir = tempfile::tempdir().unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(Inbox::live(&[], vec![], vec![]));
    h.app.live = Some(live);
    h.settle();
    capture(&h, "welcome");
    let mut narrow = window(640);
    narrow.app.live = h.app.live.take();
    narrow.app.inbox = h.app.inbox.take();
    narrow.settle();
    capture(&narrow, "welcome-narrow");
    let username = narrow.get(Role::TextInput, zh::ACCOUNT_USERNAME).rect();
    let domain = narrow.get(Role::TextInput, zh::ACCOUNT_DOMAIN).rect();
    assert!(domain.x > username.x && domain.right() <= 640.);
    assert!(narrow.find(Role::Button, "QQ 邮箱").is_none());
    h.app.live = narrow.app.live.take();
    h.app.inbox = narrow.app.inbox.take();
    h.settle();
    type_welcome_email(&mut h, "mail", "qq.com");
    h.click(Role::Button, "继续");
    h.settle();
    assert!(h.find(Role::Label, "连接QQ 邮箱").is_some());
    h.click(Role::TextInput, zh::ACCOUNT_LABEL);
    h.shortcut(Shortcut::command('a'));
    h.type_text("生活");
    h.settle();
    assert!(h.find(Role::Label, "连接QQ 邮箱").is_some());
    capture(&h, "wizard-preset");
    h.click(Role::Button, "上一步");
    h.settle();
    h.click(Role::Button, zh::MANUAL_PROTOCOLS);
    h.settle();
    capture(&h, "setup");
    h.resize(480, 800);
    h.settle();
    h.click(Role::ComboBox, zh::RECEIVE_PROTOCOL);
    h.settle();
    h.click(Role::ListBoxOption, "POP3");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, "收信 · POP3 · 端口").node.value(),
        Some("995")
    );
    h.click(Role::ComboBox, "收信 · POP3 · 加密方式");
    h.settle();
    h.click(Role::ListBoxOption, "强制 STARTTLS");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, "收信 · POP3 · 端口").node.value(),
        Some("110")
    );
    assert_eq!(
        h.get(Role::TextInput, "发信 · SMTP · 端口").node.value(),
        Some("465")
    );
    capture(&h, "setup-narrow");
    h.resize(1280, 800);
    h.settle();
    let live = h.app.live.as_mut().unwrap();
    let mut profile = crate::account::Account::preset("mail@example.org");
    profile.can_send = true;
    profile.color = Some(2);
    profile.label = "生活".into();
    profile.save(&live.store, None).unwrap();
    live.store
        .0
        .execute("INSERT INTO folders VALUES(?1,'INBOX',1)", [&profile.id])
        .unwrap();
    live.store.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
        VALUES(?1,'INBOX',1,1,100,'林夏','test@example.org','周六的骑行路线','东门',1,0,1,?2)",
        rusqlite::params![profile.id,include_bytes!("../../assets/mail/ride.eml").as_slice()]).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    assert!(live.wizard.is_none());
    let index = live.store.index().unwrap();
    h.app.inbox = Some(Inbox::live(&live.accounts, index, vec![]));
    h.app.live = Some(live);
    for _ in 0..50 {
        h.frame();
        if h.app.live.as_ref().unwrap().body.is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    h.settle();
    assert!(h.app.live.as_ref().unwrap().body.is_some());
    let contact = h.get(Role::Button, "联系人菜单").rect();
    let sender = h.get(Role::Label, "<linxia@ride.example>").rect();
    assert!(contact.x >= sender.right() && contact.y < sender.bottom());
    assert!(contact.bottom() <= h.get(Role::Button, zh::DETAILS).rect().y);
    capture(&h, "offline");
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    let original = h.app.live.as_ref().unwrap().store.index().unwrap()[0].unread;
    h.click(Role::TextInput, zh::SEARCH);
    h.shortcut(Shortcut::command(if original { 'q' } else { 'u' }));
    h.settle();
    assert_eq!(
        h.app.live.as_ref().unwrap().store.index().unwrap()[0].unread,
        original
    );
    h.shortcut(Shortcut::command('r'));
    h.settle();
    assert!(h.app.editor.is_none());
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_DEFAULT_MS;
    assert!(h.find(Role::Button, "立即同步 · F5").is_some());
    let settings = h.get(Role::Button, "设置").rect();
    let create = h.get(Role::Button, "新建").rect();
    assert!(create.y > 740. && (settings.y - create.y).abs() < 4.);
    h.click(Role::Button, "新建");
    h.settle();
    h.click(Role::MenuItem, "新建智能文件夹");
    h.settle();
    capture(&h, "new-smart");
    assert!(h.find(Role::TextInput, "智能文件夹名称").is_some());
    h.click(Role::Button, "取消");
    h.settle();
    h.shortcut(Shortcut::command('f'));
    h.settle();
    assert!(h.find(Role::Button, zh::NEXT).is_some());
    h.shortcut(Shortcut::command('l'));
    h.settle();
    assert!(h.app.editor.is_none());
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Button, zh::NEXT).is_none());
    h.click_at((351., 177.));
    h.settle();
    h.shortcut(Shortcut::new(Key::F10).shift());
    h.settle();
    capture(&h, "mail-keyboard");
    assert!(h.find(Role::Button, "标签与优先级").is_some());
    h.key(Key::Escape);
    h.settle();
    h.secondary_click_at((351., 177.));
    h.settle();
    capture(&h, "mail-context");
    h.click(Role::MenuItem, zh::ADD_STAR);
    h.settle();
    assert!(h.app.live.as_ref().unwrap().store.index().unwrap()[0].starred);
    if h.find(Role::Button, "关闭操作提示").is_some() {
        h.click(Role::Button, "关闭操作提示");
        h.settle();
    }
    h.click(Role::Button, "联系人菜单");
    h.settle();
    assert!(h.find(Role::MenuItem, "往来附件").is_some());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "设置");
    h.settle();
    capture(&h, "preferences");
    h.click(Role::Button, "主题 · 跟随系统");
    h.settle();
    h.click(Role::MenuItemCheckBox, "黑暗");
    h.settle();
    assert!(h.ctx.theme().is_dark());
    h.click(Role::RadioButton, "紧凑 · 2 行");
    h.settle();
    assert!(h.app.settings.compact);
    h.settle();
    h.click(Role::ComboBox, zh::DEFAULT_ZOOM);
    h.settle();
    h.click(Role::ListBoxOption, "160%");
    h.settle();
    h.click(Role::Link, zh::READING_PRIVACY);
    h.settle();
    h.click(Role::RadioButton, "纯文本优先");
    h.settle();
    assert_eq!(h.app.settings.zoom, 6);
    assert!(h.app.settings.prefer_plain);
    capture(&h, "privacy-dark");
    h.click(Role::Link, zh::GENERAL);
    h.settle();
    capture(&h, "preferences-dark");
    h.click(Role::Button, "主题 · 黑暗");
    h.settle();
    h.click(Role::MenuItemCheckBox, "明亮");
    h.settle();
    assert!(!h.ctx.theme().is_dark());
    h.click(Role::Button, "保存设置");
    h.settle();
    h.click(Role::Button, zh::MORE);
    h.settle();
    assert!(h.find(Role::MenuItem, zh::RICH).is_some());
    h.click(Role::MenuItem, zh::RICH);
    h.settle();
    assert!(h.app.settings.prefer_plain);
    h.app.load(std::path::PathBuf::from("assets/mail/trip.eml"));
    acceptance::wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    h.click(Role::Button, zh::MORE);
    h.settle();
    assert!(h.find(Role::MenuItem, zh::RICH).is_some());
    assert_eq!(h.app.reader.zoom, 6);
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, zh::BACK);
    h.settle();
    h.click(Role::Button, "设置");
    h.settle();
    h.click(Role::RadioButton, zh::COMFORTABLE_ROWS);
    h.click(Role::ComboBox, zh::DEFAULT_ZOOM);
    h.settle();
    h.click(Role::ListBoxOption, "100%");
    h.settle();
    h.click(Role::Link, zh::READING_PRIVACY);
    h.settle();
    h.click(Role::RadioButton, zh::HTML_FIRST);
    h.settle();
    assert_eq!(h.app.settings.zoom, 0);
    h.click(Role::Button, "保存设置");
    h.settle();
    h.click(Role::Button, "稍后提醒");
    h.settle();
    h.click(Role::Button, zh::REMINDER_HOUR);
    h.settle();
    h.click(Role::Button, zh::SET_REMINDER);
    h.settle();
    capture(&h, "reminders");
    assert_eq!(
        h.app
            .live
            .as_ref()
            .unwrap()
            .store
            .reminders()
            .unwrap()
            .len(),
        1
    );
    h.click(Role::Button, "关闭提醒");
    h.settle();
    h.click(Role::Button, "高级搜索");
    h.settle();
    capture(&h, "advanced");
    h.click(Role::TextInput, "主题");
    h.type_text("骑行");
    h.settle();
    h.click(Role::Button, "取消");
    h.settle();
    h.click(Role::Button, "整理");
    h.settle();
    h.click(Role::MenuItem, "标签与优先级");
    h.settle();
    capture(&h, "tags");
    h.click(Role::TextInput, "标签名称");
    h.type_text("骑行");
    h.click(Role::Button, "保存标签");
    h.settle();
    h.click(Role::Button, "添加");
    h.settle();
    assert_eq!(
        h.app.live.as_ref().unwrap().store.index().unwrap()[0]
            .tags
            .len(),
        1
    );
    h.click(Role::Button, "完成");
    h.settle();
    h.click(Role::Button, "整理");
    h.settle();
    h.click(Role::MenuItem, "移动与批量操作");
    h.settle();
    capture(&h, "organize");
    h.app
        .live
        .as_ref()
        .unwrap()
        .store
        .0
        .execute("INSERT INTO capabilities VALUES(?1,1)", [&profile.id])
        .unwrap();
    h.settle();
    h.click(Role::Button, "永久删除");
    h.settle();
    capture(&h, "delete-confirm");
    h.click(Role::Button, "取消");
    h.settle();
    assert_eq!(h.app.live.as_ref().unwrap().store.index().unwrap().len(), 1);
    h.app.settings.auto_read = crate::settings::Settings::AUTO_READ_OFF;
    h.click(Role::Button, "未读");
    h.settle();
    assert!(h.app.live.as_ref().unwrap().store.index().unwrap()[0].unread);
    h.click(Role::Button, "收起整理");
    h.settle();
    h.click_at((352., 177.));
    h.settle();
    h.shortcut(Shortcut::new(Key::Delete).shift());
    h.settle();
    assert!(h.find(Role::Button, "取消").is_some());
    h.click(Role::Button, "取消");
    h.settle();
    assert_eq!(h.app.live.as_ref().unwrap().store.index().unwrap().len(), 1);
    h.shortcut(Shortcut::command('r'));
    h.settle();
    assert_eq!(h.app.editor.as_ref().unwrap().from, profile.email);
    assert_eq!(h.app.editor.as_ref().unwrap().account, 0);
    capture(&h, "reply");
    h.click(Role::Button, "保存并关闭");
    h.settle();
    assert!(h.app.editor.is_none());
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let entry = db.entries().unwrap().pop().unwrap();
    assert_eq!(db.draft(&entry.id).unwrap().content.account, profile.id);

    h.click(Role::Button, "列表操作");
    h.settle();
    h.click(Role::MenuItem, "标签与优先级");
    h.settle();
    assert!(h.find(Role::TextInput, "标签名称").is_some());
    h.click(Role::Button, "完成");
    h.settle();
    let first = h.app.inbox.as_ref().unwrap().key().unwrap();
    db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
        VALUES(?1,'INBOX',1,2,90,'陈晨','chen@example.org','周报','摘要',1,0,0,?2)",
        rusqlite::params![profile.id,include_bytes!("../../assets/mail/ride.eml").as_slice()]).unwrap();
    let second = db.0.last_insert_rowid();
    h.app.live.as_mut().unwrap().reload = true;
    acceptance::snapshot(&mut h);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(first));
    h.click(Role::TextInput, zh::SEARCH);
    h.key(Key::F8);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(first));
    h.click_at((351., 177.));
    h.settle();
    h.key(Key::F8);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(second));
    h.click_at((351., 177.));
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(first));
    h.secondary_click_at((351., 255.));
    h.settle();
    h.click(Role::MenuItem, zh::ADD_STAR);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(second));
    assert!(db.index().unwrap().iter().all(|r| r.starred));
    if h.find(Role::Button, "关闭操作提示").is_some() {
        h.click(Role::Button, "关闭操作提示");
    }
    h.resize(480, 600);
    acceptance::wait_until(&mut h, |app| {
        app.live
            .as_ref()
            .is_some_and(|live| live.loaded == Some(second) && live.body.is_some())
    });
    h.settle();
    capture(&h, "live-narrow");
    assert!(h.find(Role::Button, "整理").is_some());
    h.click(Role::Button, zh::BACK);
    h.settle();
    h.click(Role::Button, zh::SHOW_NAV);
    h.settle();
    capture(&h, "navigation");
    let settings = h.get(Role::Button, "设置").rect();
    let create = h.get(Role::Button, "新建").rect();
    assert!((settings.y - create.y).abs() < 4. && create.x > settings.x);
    h.scroll_at((120., 380.), 0., -580.);
    h.settle();
    assert_eq!(h.get(Role::Button, "新建").rect().y, create.y);
    h.click(Role::Button, "新建");
    h.settle();
    h.click(Role::MenuItem, "新建标签或分组");
    h.settle();
    assert!(h.find(Role::TextInput, "标签名称").is_some());
    h.click(Role::Button, "完成");
    h.settle();
    h.secondary_click_at((170., 175.));
    h.settle();
    db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES(?1,'INBOX',1,3,200,'林夏','test@example.org','新信','摘要',1,0,0)",[&profile.id]).unwrap();
    h.app.live.as_mut().unwrap().reload = true;
    h.settle();
    h.click(Role::MenuItem, zh::REMOVE_STAR);
    h.settle();
    let index = db.index().unwrap();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(first));
    assert!(index.iter().all(|r| r.starred == (r.key == second)));
    h.resize(1280, 800);
    h.settle();
    for name in ["常用条件", "另一组条件"] {
        h.click(Role::Button, "新建");
        h.settle();
        h.click(Role::MenuItem, "新建智能文件夹");
        h.settle();
        h.click(Role::TextInput, "智能文件夹名称");
        h.type_text(name);
        h.click(Role::Button, "保存智能文件夹");
        h.settle();
        assert!(h.find(Role::Button, name).is_some());
    }
    assert_eq!(db.catalog().unwrap().searches.len(), 2);
    // The folder menu floats at its trigger; nothing opens over the content.
    h.click(Role::Link, "生活");
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    let menu = h.get(Role::MenuItem, "固定到常用").rect();
    let trigger = h.get(Role::Button, "文件夹操作").rect();
    assert!(
        menu.right() > trigger.x && menu.x < trigger.right() && menu.right() <= 1280.,
        "the menu should float beside its trigger: {menu:?} vs {trigger:?}"
    );
    assert!(h.find(Role::Button, "收起文件夹").is_none());
    h.click(Role::MenuItem, "固定到常用");
    h.settle();
    assert_eq!(
        db.catalog().unwrap().pins,
        vec![(profile.id.clone(), "INBOX".into())]
    );
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "置顶");
    h.settle();
    h.click(Role::Button, "文件夹操作");
    h.settle();
    h.click(Role::MenuItem, "取消固定");
    h.settle();
    assert!(db.catalog().unwrap().pins.is_empty());
}

#[test]
fn draft_shortcuts_save_then_queue_once_and_respect_composition() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("test@example.org");
    profile.can_send = true;
    profile.undo = 60;
    profile.primary = true;
    profile.save(&store, None).unwrap();
    let mut other = crate::account::Account::preset("other@example.org");
    other.can_send = true;
    other.undo = 60;
    other.label = "工作".into();
    other.save(&store, None).unwrap();
    let mut third = crate::account::Account::preset("third@example.org");
    third.label = "订阅".into();
    third.signature = "订阅签名".into();
    third.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.compose(Editor::mailto(
        "recipient@example.org".into(),
        String::new(),
        String::new(),
    ));
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.type_text("正文");
    h.click(Role::TextInput, "签名");
    h.type_text("自定义");
    h.click(Role::MultilineTextInput, zh::BODY);
    assert_eq!(h.app.editor.as_ref().unwrap().body, "正文");
    h.shortcut(Shortcut::command('s'));
    h.settle();
    let id = h.app.editor.as_ref().unwrap().draft.id.clone();
    assert_eq!(store.draft(&id).unwrap().content.body, "正文");
    h.compose("pin");
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert!(h.find(Role::Button, "确认发送").is_none());
    assert!(store.entries().unwrap()[0].draft.is_some());
    assert_eq!(h.app.editor.as_ref().unwrap().body, "正文");
    h.compose("");
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert!(h.find(Role::Button, "确认发送").is_some());
    assert_eq!(h.app.editor.as_ref().unwrap().body, "正文");
    h.click(Role::ComboBox, zh::CHANGE_ACCOUNT);
    h.settle();
    capture(&h, "sender-options");
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.editor.as_ref().unwrap().collapsed);
    assert!(h.find(Role::Button, "确认发送").is_some());
    assert!(
        h.find(Role::ListBoxOption, "订阅 · third@example.org")
            .is_none()
    );
    h.click(Role::ComboBox, zh::CHANGE_ACCOUNT);
    h.settle();
    assert_eq!(h.app.editor.as_ref().unwrap().from, profile.email);
    h.click(Role::ListBoxOption, "订阅 · third@example.org");
    h.settle();
    assert!(h.find(Role::Button, "确认发送").is_none());
    assert!(h.find(Role::Button, "确认切换").is_some());
    h.click(Role::MultilineTextInput, zh::BODY);
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert_eq!(store.draft(&id).unwrap().content.account, profile.id);
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Button, "确认切换").is_none());
    let editor = h.app.editor.as_ref().unwrap();
    assert!(!editor.collapsed);
    assert_eq!(editor.from, profile.email);
    assert_eq!(editor.signature, "自定义");
    assert_eq!(editor.body, "正文");
    h.click(Role::TextInput, zh::SUBJECT);
    h.type_text("测试");
    h.click(Role::MultilineTextInput, zh::BODY);
    h.compose("hou");
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert!(h.app.editor.is_some());
    assert!(store.entries().unwrap()[0].draft.is_some());
    h.compose("");
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert!(h.app.editor.is_none());
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    let entries = store.entries().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].id, id);
    assert_eq!(entries[0].recipients[0].address, "recipient@example.org");
    assert_eq!(entries[0].subject, "测试");
    assert_eq!(entries[0].account, profile.id);
    assert!(entries[0].pending());
    assert_eq!(store.holds().unwrap().len(), 1);

    h.app.compose(Editor::mailto(
        "recipient@example.org".into(),
        "会议".into(),
        "日程".into(),
    ));
    h.settle();
    h.click(Role::TextInput, "签名");
    h.type_text("手改");
    h.click(Role::ComboBox, zh::CHANGE_ACCOUNT);
    h.settle();
    h.click(Role::ListBoxOption, "订阅 · third@example.org");
    h.settle();
    h.app.live.as_mut().unwrap().accounts.reverse();
    h.settle();
    h.click(Role::Button, "确认切换");
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.from, third.email);
    assert_eq!(editor.signature, "订阅签名");
    assert_eq!(editor.body, "日程");
    let second = editor.draft.id.clone();
    h.click(Role::Button, "保存并关闭");
    h.settle();
    assert_eq!(store.draft(&second).unwrap().content.account, third.id);
    assert_eq!(
        store
            .entries()
            .unwrap()
            .iter()
            .find(|e| e.id == id)
            .unwrap()
            .account,
        profile.id
    );
}

#[test]
fn failed_account_changes_preserve_order_and_default_in_memory_and_on_disk() {
    use crate::{account::Account, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let mut first = Account::preset("a@example.org");
    let mut second = Account::preset("b@example.org");
    first.save(&store, None).unwrap();
    second.save(&store, None).unwrap();
    let mut accounts = Account::load(&store).unwrap();
    let before = accounts.clone();
    store
        .0
        .execute_batch(
            "CREATE TEMP TABLE writes (id TEXT);
         CREATE TEMP TRIGGER reject_second BEFORE UPDATE ON profiles BEGIN
           INSERT INTO writes VALUES(NEW.id);
           SELECT RAISE(ABORT, 'simulated write failure') WHERE (SELECT count(*) FROM writes) = 2;
         END;",
        )
        .unwrap();
    assert!(Account::set_default_sender(&mut accounts, &store, Some(&second.id)).is_err());
    assert!(accounts == before);
    assert!(Account::load(&store).unwrap() == before);
    assert!(Account::move_up(&mut accounts, &store, 1).is_err());
    assert!(accounts == before);
    assert!(Account::load(&store).unwrap() == before);
}

#[test]
fn default_sender_follows_explicit_choice_and_preserves_account_identity() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut work = crate::account::Account::preset("work@example.org");
    work.label = "工作".into();
    work.paused = true;
    work.save(&store, None).unwrap();
    let mut home = crate::account::Account::preset("home@example.org");
    home.label = "个人".into();
    home.paused = true;
    home.color = Some(1);
    home.save(&store, None).unwrap();
    let mut other = crate::account::Account::preset("other@example.org");
    other.paused = true;
    other.save(&store, None).unwrap();
    for account in [&work, &home] {
        store
            .0
            .execute("INSERT INTO folders VALUES(?1,'INBOX',9)", [&account.id])
            .unwrap();
        store.0.execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES(?1,'INBOX',9,42,1797379500,'山野俱乐部','club@hike.example','冬日徒步活动报名成功','路线与集合地点已确认',?2,0,0,?3)",
            rusqlite::params![account.id, account.id == work.id, include_bytes!("../../assets/mail/trip.eml").as_slice()],
        ).unwrap();
    }
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    assert_eq!(live.sender(None, None).map(|a| &a.id), Some(&work.id));
    let mut h = window(1280);
    let mut inbox = live.inbox().unwrap();
    inbox.folder = inbox::Folder::Account(1);
    inbox.refresh();
    let selected = inbox.key().unwrap();
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, "设置");
    h.settle();
    h.click(Role::Link, zh::ACCOUNT_SETTINGS);
    h.settle();
    capture(&h, "default-sender");
    h.click(Role::ComboBox, "默认发件账户");
    h.settle();
    h.click(Role::ListBoxOption, "个人 · home@example.org");
    h.settle();
    let restored = crate::account::Account::load(&store).unwrap();
    assert!(!restored[0].primary && restored[1].primary);
    let live = h.app.live.as_ref().unwrap();
    assert_eq!(live.sender(None, None).unwrap().id, home.id);
    assert_eq!(live.sender(None, Some(&work.id)).unwrap().id, work.id);
    h.click(Role::Button, "上移账户个人");
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    let live = h.app.live.as_ref().unwrap();
    assert_eq!(inbox.key(), Some(selected));
    assert_eq!(inbox.labels[0], "个人");
    assert_eq!(inbox.unread, [0, 1, 0]);
    assert!(matches!(inbox.folder, inbox::Folder::Account(0)));
    for header in &inbox.headers {
        assert_eq!(
            inbox.records[header.sample].account,
            live.accounts[header.account].id
        );
    }
    assert_eq!(live.sender(None, None).unwrap().id, home.id);
    assert!(h.get(Role::Button, "上移账户个人").node.is_disabled());
    capture(&h, "account-order");
    h.click(Role::ComboBox, "默认发件账户");
    h.settle();
    h.click(Role::ListBoxOption, "每次选择");
    h.settle();
    h.click(Role::Button, "返回邮箱");
    h.settle();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    assert!(live.sender(None, None).is_none());
    assert_eq!(live.accounts[0].id, home.id);
    assert_eq!(live.accounts[1].id, work.id);
    assert_eq!(live.accounts[0].color, Some(1));
    assert_eq!(live.accounts[1].color, None);
    assert_eq!(live.sender(h.app.inbox.as_ref(), None).unwrap().id, home.id);
    let usage = live.store.usage(&other.id).unwrap();
    live.store.remove_account(&other, &usage).unwrap();
    let reopened = live::Live::open(dir.path().to_owned()).unwrap();
    assert!(reopened.sender(None, None).is_none());
    h.app.inbox = Some(reopened.inbox().unwrap());
    h.app.live = Some(reopened);
    h.settle();
    h.shortcut(Shortcut::command('n'));
    h.settle();
    assert!(h.app.editor.is_none());
    h.click(Role::Button, "取消");
    h.settle();
    assert!(h.app.editor.is_none());
    assert!(h.app.sender_picker.is_none());
    h.click(Role::Button, zh::NEW);
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.sender_picker.is_none());
    assert!(h.app.editor.is_none());
    assert!(h.app.live.as_ref().unwrap().entries.is_empty());
    h.app.compose(Editor::mailto(
        "guest@example.org".into(),
        "周末".into(),
        "集合时间".into(),
    ));
    h.settle();
    assert!(h.app.editor.is_none());
    capture(&h, "choose-sender");
    h.click(Role::CheckBox, "设为默认发件账户");
    h.settle();
    h.click(Role::Button, "使用 work@example.org");
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.draft.content.account, work.id);
    assert_eq!(editor.from, work.email);
    assert_eq!(editor.to, "guest@example.org");
    assert_eq!(editor.subject, "周末");
    assert_eq!(editor.body, "集合时间");
    let reopened = live::Live::open(dir.path().to_owned()).unwrap();
    assert_eq!(reopened.sender(None, None).unwrap().id, work.id);
}

#[test]
fn one_time_sender_selection_on_a_narrow_window_keeps_the_previous_draft() {
    use crate::{account::Account, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    for i in 0..10 {
        let mut account = Account::preset(&format!("team-{i}@example.org"));
        account.label = "项目组".into();
        account.signature = format!("签名{i}");
        account.paused = true;
        account.save(&store, None).unwrap();
    }
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    Account::set_default_sender(&mut live.accounts, &store, None).unwrap();
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.compose(Editor::default());
    h.settle();
    capture(&h, "choose-sender-narrow");
    let first = h.get(Role::Button, "使用 team-0@example.org").rect();
    assert!(first.x >= 0. && first.x + first.w <= 480., "{first:?}");
    h.scroll_at((240., 395.), 0., 275.);
    h.settle();
    h.click(Role::Button, "使用 team-9@example.org");
    h.settle();
    let editor = h.app.editor.as_mut().unwrap();
    assert_eq!(editor.signature, "签名9");
    editor.body = "第一封邮件".into();
    let first_id = editor.draft.id.clone();
    h.app.compose(Editor::default());
    h.settle();
    h.click(Role::Button, "取消");
    h.settle();
    let previous = h.app.editor.as_ref().unwrap();
    assert_eq!(previous.draft.id, first_id);
    assert_eq!(previous.body, "第一封邮件");
    let reopened = live::Live::open(dir.path().to_owned()).unwrap();
    assert!(reopened.sender(None, None).is_none());
    assert_eq!(reopened.entries.len(), 1);
    let saved = reopened.store.draft(&first_id).unwrap();
    assert_eq!(saved.content.account, reopened.accounts[9].id);
    assert_eq!(saved.content.body, "第一封邮件");
}

#[test]
fn proxy_preferences_isolate_accounts_and_recover_from_failed_writes() {
    use crate::{account::Account, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let mut work = Account::preset("work@example.org");
    work.label = "工作".into();
    work.paused = true;
    work.save(&store, None).unwrap();
    let mut other = Account::preset("other@example.org");
    other.label = "个人".into();
    other.paused = true;
    other.incoming.proxy = "legacy.example:8080".into();
    other.outgoing.proxy.clone_from(&other.incoming.proxy);
    other.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let open = |h: &mut Harness<Posta>| {
        h.settle();
        h.click(Role::Button, zh::SETTINGS);
        h.settle();
        h.click(Role::Link, zh::NETWORK_DATA);
        h.settle();
    };
    let pick = |h: &mut Harness<Posta>, field: &str, option: &str| {
        h.click(Role::ComboBox, field);
        h.settle();
        h.click(Role::ListBoxOption, option);
        h.settle();
    };
    let fill = |h: &mut Harness<Posta>, label: &str, value: &str| {
        h.click(Role::TextInput, label);
        h.shortcut(Shortcut::command('a'));
        h.type_text(value);
        h.settle();
    };
    open(&mut h);
    pick(&mut h, zh::CONNECTION_MODE, zh::PROXY_HTTP);
    assert!(h.get(Role::Button, zh::SAVE_SETTINGS).node.is_disabled());
    fill(&mut h, zh::PROXY_SERVER, "proxy.example");
    fill(&mut h, zh::PROXY_PORT, "65536");
    open_space(&mut h);
    pick(&mut h, zh::STORAGE_ACCOUNT, "个人 · other@example.org");
    assert_eq!(
        h.get(Role::ComboBox, zh::STORAGE_ACCOUNT).node.value(),
        Some("个人 · other@example.org")
    );
    h.click(Role::Button, zh::BACK_TO_DATA);
    h.settle();
    assert!(h.get(Role::Button, zh::SAVE_SETTINGS).node.is_disabled());
    pick(&mut h, zh::ACCOUNTS, "个人 · other@example.org");
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("65536")
    );
    h.click(Role::Button, zh::RESET_PROXY);
    h.settle();
    assert!(h.find(Role::TextInput, zh::PROXY_SERVER).is_none());
    pick(&mut h, zh::CONNECTION_MODE, zh::PROXY_SOCKS);
    fill(&mut h, zh::PROXY_SERVER, "proxy.example");
    fill(&mut h, zh::PROXY_PORT, "1080");
    capture(&h, "settings-proxy");
    let original = Account::load(&store).unwrap();
    h.app
        .live
        .as_ref()
        .unwrap()
        .store
        .0
        .execute_batch(
            "CREATE TEMP TRIGGER reject_proxy BEFORE UPDATE ON profiles BEGIN
            SELECT RAISE(ABORT, 'simulated write failure');
        END;",
        )
        .unwrap();
    h.click(Role::Button, zh::SAVE_SETTINGS);
    h.settle();
    assert!(h.app.preferences.open);
    assert!(h.app.live.as_ref().unwrap().accounts == original);
    assert!(Account::load(&store).unwrap() == original);
    h.app
        .live
        .as_ref()
        .unwrap()
        .store
        .0
        .execute_batch("DROP TRIGGER reject_proxy")
        .unwrap();
    pick(&mut h, zh::ACCOUNTS, "个人 · other@example.org");
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_SERVER).node.value(),
        Some("legacy.example")
    );
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("8080")
    );
    let saved = Account::load(&store).unwrap();
    assert_eq!(saved[0].incoming.proxy, "socks5://proxy.example:1080");
    assert_eq!(saved[0].outgoing.proxy, saved[0].incoming.proxy);
    assert!(saved[1] == original[1]);
    pick(&mut h, zh::CONNECTION_MODE, zh::PROXY_DIRECT);
    h.click(Role::Link, zh::GENERAL);
    h.settle();
    h.click(Role::Button, zh::SAVE_SETTINGS);
    h.settle();
    let saved = Account::load(&store).unwrap();
    assert!(saved[1].incoming.proxy.is_empty() && saved[1].outgoing.proxy.is_empty());
    h.app.live = Some(live::Live::open(dir.path().to_owned()).unwrap());
    open(&mut h);
    pick(&mut h, zh::ACCOUNTS, "工作 · work@example.org");
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_SERVER).node.value(),
        Some("proxy.example")
    );
    assert_eq!(
        h.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("1080")
    );
    pick(&mut h, zh::CONNECTION_MODE, zh::PROXY_SYSTEM);
    h.click(Role::Button, zh::SAVE_SETTINGS);
    h.settle();
    let saved = Account::load(&store).unwrap();
    assert_eq!(saved[0].incoming.proxy, "system");
    assert_eq!(saved[0].outgoing.proxy, "system");
    assert!(saved[1].incoming.proxy.is_empty());
}

fn wait_for_space(h: &mut Harness<Posta>) {
    let start = std::time::Instant::now();
    while h.find(Role::Button, zh::CLEAN_CACHE).is_none() {
        h.frame();
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(5));
    }
    h.settle();
}

fn open_space(h: &mut Harness<Posta>) {
    h.click(Role::Button, zh::VIEW_SPACE);
    h.settle();
    wait_for_space(h);
    assert!(h.find(Role::Label, zh::STORAGE_DETAILS).is_some());
}

#[test]
fn selective_cleanup_keeps_offline_reading_and_does_not_export_a_partial_original() {
    use crate::{account::Account, diagnostics, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    let mut profile = Account::preset("cache@example.org");
    profile.paused = true;
    profile.save(&db, None).unwrap();
    db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',1)", [&profile.id])
        .unwrap();
    db.0.execute(
        "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
         VALUES (?1,'INBOX',1,1,1,'sender','a@example.org','ride','preview',0,1,1,?2)",
        rusqlite::params![profile.id,include_bytes!("../../assets/mail/ride.eml").as_slice()],
    ).unwrap();
    db.reindex(Some(&profile.id)).unwrap();
    diagnostics::record(
        dir.path(),
        &profile.id,
        diagnostics::Phase::ImapSync,
        crate::outbox::Error::Network,
        None,
    );
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let click = |h: &mut Harness<Posta>, label: &str| {
        h.click(Role::Button, label);
        h.settle();
    };
    let wait = |h: &mut Harness<Posta>, ready: fn(&Harness<Posta>) -> bool| {
        let start = std::time::Instant::now();
        while !ready(h) {
            h.frame();
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(10));
        }
        h.settle();
    };
    click(&mut h, zh::SETTINGS);
    h.click(Role::Link, zh::NETWORK_DATA);
    h.settle();
    let open = |h: &mut Harness<Posta>| {
        if h.find(Role::Button, zh::VIEW_SPACE).is_some() {
            open_space(h);
        } else {
            wait_for_space(h);
        }
        click(h, zh::CLEAN_CACHE);
        wait(h, |h| h.find(Role::CheckBox, zh::CACHE_BODY).is_some());
    };
    open(&mut h);
    capture(&h, "select-cache");
    h.click(Role::CheckBox, zh::CACHE_FILES);
    h.click(Role::CheckBox, zh::CACHE_BODY);
    h.settle();
    assert!(h.get(Role::Button, zh::CLEAN_CONFIRM).node.is_disabled());
    h.click(Role::CheckBox, zh::CACHE_LOGS);
    h.settle();
    click(&mut h, zh::CLEAN_CONFIRM);
    wait(&mut h, |h| h.app.preferences.busy.is_none());
    assert_eq!(diagnostics::log_bytes(dir.path()).unwrap(), 0);
    assert!(db.cache_sizes(&profile.id).unwrap().attachments > 0);
    open(&mut h);
    h.click(Role::CheckBox, zh::CACHE_BODY);
    h.settle();
    click(&mut h, zh::CLEAN_CONFIRM);
    wait(&mut h, |h| h.app.preferences.busy.is_none());
    assert_eq!(db.cache_sizes(&profile.id).unwrap().attachments, 0);
    click(&mut h, zh::RETURN_MAIL);
    wait(&mut h, |h| {
        h.find(Role::Button, zh::DOWNLOAD_COMPLETE).is_some()
    });
    capture(&h, "cache-retained-body");
    click(&mut h, zh::MORE);
    assert!(h.find(Role::MenuItem, zh::EXPORT).is_none());
    assert!(h.find(Role::MenuItem, zh::RAW).is_none());
    h.key(Key::Escape);
    h.settle();
    click(&mut h, zh::FORWARD);
    assert!(h.app.editor.is_none());
    click(&mut h, zh::DOWNLOAD_COMPLETE);
    wait(&mut h, |h| {
        h.app.live.as_ref().unwrap().body_error.is_some()
    });
    let live = h.app.live.as_ref().unwrap();
    assert_eq!(live.body_error, Some(crate::outbox::Error::Paused));
    assert!(!live.body.as_ref().unwrap().plain.is_empty());
    let raw = include_bytes!("../../assets/mail/ride.eml").as_slice();
    db.0.execute("UPDATE messages SET body=?1 WHERE key=1", [raw])
        .unwrap();
    click(&mut h, zh::SETTINGS);
    h.click(Role::Link, zh::NETWORK_DATA);
    h.settle();
    open(&mut h);
    h.click(Role::CheckBox, zh::CACHE_FILES);
    h.settle();
    click(&mut h, zh::CLEAN_CONFIRM);
    wait(&mut h, |h| h.app.preferences.busy.is_none());
    click(&mut h, zh::RETURN_MAIL);
    wait(&mut h, |h| {
        h.find(Role::Button, zh::DOWNLOAD_COMPLETE).is_some()
    });
    let mail = h.app.live.as_ref().unwrap().body.as_ref().unwrap();
    assert_eq!(mail.missing, Some(crate::cache::Missing::Body));
    assert_eq!(mail.attachments.len(), 1);
    assert!(
        mail.attachments
            .iter()
            .any(|file| file.name.ends_with(".pdf") && file.data.starts_with(b"%PDF"))
    );
    capture(&h, "cache-retained-attachments");
}

#[test]
fn data_maintenance_waits_for_confirmation_and_preserves_the_other_mailbox() {
    use crate::{account::Account, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let db = Store::open(dir.path()).unwrap();
    for (id, address) in [
        ("first", "work@example.org"),
        ("second", "other@example.org"),
    ] {
        let mut account = Account::preset(address);
        account.id = id.into();
        account.paused = true;
        account.save(&db, None).unwrap();
        db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',1)", [id])
            .unwrap();
        db.0.execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES (?1,'INBOX',1,1,1,'sender','a@example.org','trip','preview',0,1,0,?2)",
            rusqlite::params![id,include_bytes!("../../assets/mail/trip.eml").as_slice()],
        ).unwrap();
    }
    db.0.execute(
        "INSERT INTO search_content(message,body) SELECT key,'outdated' FROM messages",
        [],
    )
    .unwrap();
    let indexed = |key: i64| -> Option<String> {
        db.0.query_row(
            "SELECT body FROM search_content WHERE message=?1",
            [key],
            |row| row.get(0),
        )
        .unwrap()
    };
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    let click = |h: &mut Harness<Posta>, label: &str| {
        h.click(Role::Button, label);
        h.settle();
    };
    let finish = |h: &mut Harness<Posta>| {
        let start = std::time::Instant::now();
        while h.app.preferences.busy.is_some() {
            h.frame();
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(5));
        }
        h.settle();
        assert_eq!(
            h.app.preferences.message.as_ref().unwrap().to_string(),
            "已完成"
        );
    };
    click(&mut h, zh::SETTINGS);
    h.click(Role::Link, zh::READING_PRIVACY);
    h.settle();
    click(&mut h, zh::EXPORT_PACKAGE);
    capture(&h, "diagnostics");
    assert!(h.find(Role::Label, crate::diagnostics::ARCHIVE).is_some());
    click(&mut h, zh::CANCEL);
    assert!(h.app.preferences.busy.is_none());
    h.click(Role::Link, zh::NETWORK_DATA);
    h.settle();
    click(&mut h, zh::REINDEX);
    capture(&h, "confirm-reindex");
    click(&mut h, zh::CANCEL);
    assert!(h.app.preferences.busy.is_none());
    assert_eq!(indexed(1).as_deref(), Some("outdated"));
    click(&mut h, zh::REINDEX);
    click(&mut h, zh::REINDEX_CONFIRM);
    finish(&mut h);
    assert!(indexed(1).unwrap().contains("防风外套"));
    assert_eq!(indexed(2).as_deref(), Some("outdated"));
    open_space(&mut h);
    assert!(h.find(Role::Label, "work@example.org").is_some());
    assert!(h.find(Role::Label, "other@example.org").is_some());
    capture(&h, "storage-details");
    let select_storage = |h: &mut Harness<Posta>, email: &str| {
        h.click(Role::ComboBox, zh::STORAGE_ACCOUNT);
        h.settle();
        h.click(Role::ListBoxOption, email);
        h.settle();
    };
    select_storage(&mut h, "other@example.org");
    let open_cleanup = |h: &mut Harness<Posta>| {
        click(h, zh::CLEAN_CACHE);
        let start = std::time::Instant::now();
        while h.find(Role::CheckBox, zh::CACHE_BODY).is_none() {
            h.frame();
            assert!(start.elapsed() < Duration::from_secs(5));
            std::thread::sleep(Duration::from_millis(5));
        }
        h.settle();
    };
    open_cleanup(&mut h);
    assert!(h.find(Role::Label, "other@example.org").is_some());
    capture(&h, "confirm-cache");
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.preferences.open && h.app.preferences.busy.is_none());
    assert!(db.usage("first").unwrap().cache > 0);
    assert!(db.usage("second").unwrap().cache > 0);
    select_storage(&mut h, "work@example.org");
    open_cleanup(&mut h);
    h.click(Role::CheckBox, zh::CACHE_BODY);
    h.settle();
    assert!(h.get(Role::Button, zh::CLEAN_CONFIRM).node.is_disabled());
    h.click(Role::CheckBox, zh::CACHE_BODY);
    h.settle();
    click(&mut h, zh::CLEAN_CONFIRM);
    finish(&mut h);
    assert!(indexed(1).is_none());
    assert_eq!(db.usage("first").unwrap().cache, 0);
    assert!(db.usage("second").unwrap().cache > 0);
    assert_eq!(indexed(2).as_deref(), Some("outdated"));
    wait_for_space(&mut h);
    assert!(h.get(Role::Button, zh::CLEAN_CACHE).node.is_disabled());
}

#[test]
fn settings_navigation_preserves_view_and_account_preferences() {
    use crate::{account::Account, outbox::Store};
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(dir.path()).unwrap();
    let mut account = Account::preset("work@example.org");
    account.paused = true;
    account.label = "工作".into();
    account.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, "设置");
    h.settle();
    assert!(h.find(Role::Button, "返回邮箱").is_some());
    h.app.save_settings = true;
    h.click(Role::Link, zh::READING_PRIVACY);
    h.settle();
    assert!(h.app.settings.block_remote);
    h.click(Role::Switch, zh::BLOCK_REMOTE);
    h.settle();
    assert!(!h.app.settings.block_remote);
    capture(&h, "privacy-automatic");
    h.click(Role::Switch, zh::BLOCK_REMOTE);
    h.settle();
    assert!(h.app.settings.block_remote);
    capture(&h, "privacy-blocked");
    h.click(Role::Link, zh::REMINDER_SETTINGS);
    h.settle();
    h.click(Role::Switch, zh::DUE_NOTIFY);
    h.settle();
    assert!(!h.app.settings.due_notify);
    h.shortcut(Shortcut::command('n'));
    h.settle();
    assert!(h.app.editor.is_none());
    h.click(Role::Link, "通知");
    h.settle();
    h.click(Role::Switch, "工作新信");
    h.settle();
    assert!(!Account::load(&store).unwrap()[0].notify);
    h.click(Role::Link, "整理与检索");
    h.settle();
    h.click(Role::ComboBox, "当前视图排序");
    h.settle();
    h.click(Role::ListBoxOption, "星标优先");
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Button, "设置").is_some());
    assert_eq!(h.app.inbox.as_ref().unwrap().library.criteria.sort, 1);
    assert_eq!(store.view_sort("inbox").unwrap(), 1);
    let saved = crate::settings::Settings::load_from(dir.path()).unwrap();
    assert!(!saved.due_notify);
    let mut narrow = window(480);
    narrow.app.live = h.app.live.take();
    narrow.app.inbox = h.app.inbox.take();
    narrow.settle();
    narrow.click(Role::Button, zh::SHOW_NAV);
    narrow.settle();
    narrow.click(Role::Button, zh::SETTINGS);
    narrow.settle();
    capture(&narrow, "preferences-narrow");
    narrow.click(Role::Button, zh::ACCOUNT_SETTINGS);
    narrow.settle();
    capture(&narrow, "settings-accounts-narrow");
    assert!(narrow.find(Role::Button, "编辑账户工作").is_some());
    let tabs = narrow.get(Role::Button, zh::ACCOUNT_SETTINGS).rect();
    narrow.scroll_at((280., tabs.y + 10.), 690., 0.);
    narrow.settle();
    let last = narrow.get(Role::Button, zh::NETWORK_DATA).rect();
    assert!(last.x > 0. && last.x + last.w <= 480., "{last:?}");
    narrow.click(Role::Button, zh::NETWORK_DATA);
    narrow.settle();
    capture(&narrow, "settings-network-narrow");
    open_space(&mut narrow);
    capture(&narrow, "storage-narrow");
    assert!(narrow.get(Role::Button, zh::CLEAN_CACHE).node.is_disabled());
    assert!(
        narrow
            .get(Role::Button, zh::EXPORT_LOCAL)
            .node
            .is_disabled()
    );
    narrow.key(Key::Escape);
    narrow.settle();
    assert!(narrow.find(Role::Button, zh::VIEW_SPACE).is_some());
    narrow.click(Role::ComboBox, zh::CONNECTION_MODE);
    narrow.settle();
    narrow.click(Role::ListBoxOption, zh::PROXY_HTTP);
    narrow.settle();
    for (label, value) in [
        (zh::PROXY_SERVER, "proxy.example"),
        (zh::PROXY_PORT, "8080"),
    ] {
        let field = narrow.get(Role::TextInput, label).rect();
        assert!(field.x > 0. && field.x + field.w <= 480., "{field:?}");
        narrow.click(Role::TextInput, label);
        narrow.type_text(value);
        narrow.settle();
    }
    capture(&narrow, "settings-proxy-narrow");
    narrow.click(Role::Button, zh::EXPORT_DIAGNOSTICS);
    narrow.settle();
    assert!(
        narrow
            .find(Role::Label, crate::diagnostics::ARCHIVE)
            .is_some()
    );
    capture(&narrow, "diagnostics-narrow");
    narrow.key(Key::Escape);
    narrow.settle();
    assert!(narrow.app.preferences.open && narrow.app.preferences.busy.is_none());
    assert_eq!(
        narrow.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("8080")
    );
    narrow.click(Role::Button, zh::DEFAULT_APPS);
    narrow.settle();
    narrow.click(Role::Button, zh::MAILTO_PREVIEW);
    narrow.settle();
    assert!(narrow.find(Role::Label, zh::MAILTO_SAMPLE).is_some());
    assert!(narrow.app.editor.is_none());
    capture(&narrow, "associations-mailto");
    narrow.click(Role::Button, zh::EML_PREVIEW);
    narrow.settle();
    assert!(narrow.find(Role::Label, zh::MAILTO_SAMPLE).is_none());
    assert!(narrow.find(Role::Label, zh::EML_SAMPLE).is_some());
    assert!(narrow.app.local.is_none());
    let open = narrow.get(Role::Button, zh::OPEN_DEFAULT_APPS).rect();
    assert!(
        open.x >= 0. && open.x + open.w <= 480. && open.y + open.h <= 800.,
        "{open:?}"
    );
    capture(&narrow, "associations-eml");
    narrow.key(Key::Escape);
    narrow.settle();
    assert!(narrow.app.preferences.open);
    assert!(narrow.find(Role::Button, zh::OPEN_DEFAULT_APPS).is_none());
    assert_eq!(
        narrow.get(Role::TextInput, zh::PROXY_PORT).node.value(),
        Some("8080")
    );
    narrow.click(Role::Button, zh::DEFAULT_APPS);
    narrow.settle();
    assert!(narrow.find(Role::Label, zh::EML_SAMPLE).is_none());
    narrow.click(Role::Button, zh::CANCEL);
    narrow.settle();
    narrow.click(Role::Button, zh::RETURN_MAIL);
    narrow.settle();
    let saved = Account::load(&store).unwrap();
    assert_eq!(saved[0].incoming.proxy, "http://proxy.example:8080");
    assert_eq!(saved[0].outgoing.proxy, saved[0].incoming.proxy);
    assert!(narrow.find(Role::Button, zh::SHOW_NAV).is_some());
}

#[test]
fn send_buffer_preferences_validate_and_survive_reopening_without_changing_an_existing_hold() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("sender@example.org");
    profile.can_send = true;
    profile.primary = true;
    profile.label = "工作".into();
    profile.save(&store, None).unwrap();
    let mut second = crate::account::Account::preset("other@example.org");
    second.label = "个人".into();
    second.undo = 60;
    second.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, "设置");
    h.settle();
    let reveal_buffer = |h: &mut Harness<Posta>| {
        h.click(Role::Link, "写信与发送");
        h.settle();
        let field = h.get(Role::TextInput, "缓冲秒数").rect();
        assert!(field.y > 60. && field.y + field.h < 800., "{field:?}");
    };
    reveal_buffer(&mut h);
    assert!(h.get(Role::TextInput, "缓冲秒数").node.is_disabled());
    h.click(Role::Switch, "启用发送前撤销缓冲");
    h.settle();
    assert_eq!(h.get(Role::TextInput, "缓冲秒数").node.value(), Some("5"));
    for input in ["0", "61", "1.5", "10"] {
        h.click(Role::TextInput, "缓冲秒数");
        h.shortcut(Shortcut::command('a'));
        h.type_text(input);
        h.settle();
        assert_eq!(
            h.get(Role::Button, "保存设置").node.is_disabled(),
            input != "10"
        );
    }
    capture(&h, "send-buffer");
    h.click(Role::ComboBox, zh::ACCOUNTS);
    h.settle();
    h.click(Role::ListBoxOption, "个人 · other@example.org");
    h.settle();
    assert_eq!(h.get(Role::TextInput, "缓冲秒数").node.value(), Some("60"));
    h.click(Role::ComboBox, zh::ACCOUNTS);
    h.settle();
    h.click(Role::ListBoxOption, "工作 · sender@example.org");
    h.settle();
    assert_eq!(h.get(Role::TextInput, "缓冲秒数").node.value(), Some("10"));
    h.click(Role::Button, "保存设置");
    h.settle();
    assert_eq!(crate::account::Account::load(&store).unwrap()[0].undo, 10);
    h.app.compose(Editor::mailto(
        "to@example.org".into(),
        "主题".into(),
        "正文".into(),
    ));
    h.settle();
    let start = crate::outbox::millis();
    h.click(Role::Button, zh::SEND);
    h.settle();
    let holds = store.holds().unwrap();
    assert_eq!(holds.len(), 1);
    assert!((start + 10000..=crate::outbox::millis() + 10000).contains(&holds[0].1));
    h.click(Role::Button, "设置");
    h.settle();
    reveal_buffer(&mut h);
    assert_eq!(h.get(Role::TextInput, "缓冲秒数").node.value(), Some("10"));
    h.click(Role::Switch, "启用发送前撤销缓冲");
    h.click(Role::Button, "保存设置");
    h.settle();
    assert_eq!(store.holds().unwrap(), holds);
    let profiles = crate::account::Account::load(&store).unwrap();
    assert_eq!(profiles[0].undo, 0);
    assert_eq!(profiles[1].undo, 60);
}

#[test]
fn sync_status_is_not_duplicated_between_title_bar_and_sidebar() {
    let last_sync = crate::i18n::message("last-sync")
        .arg("last", "12-21 10:05")
        .to_string();
    let synced = crate::i18n::label!("synced");
    let all_synced = crate::i18n::label!("all-synced");

    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("reader@example.org");
    account.interval = u32::MAX;
    account.save(&store, None).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let worker = live.workers.get_mut(&account.id).unwrap();
    worker.passwords = Some("test".into());
    worker.status = crate::i18n::Notice::Synced;
    worker.last_success = Some("12-21 10:05".into());
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    assert!(h.find(Role::Label, synced).is_none());
    assert!(h.find(Role::Button, synced).is_none());
    h.get(Role::Label, &last_sync);
    {
        let live = h.app.live.as_mut().unwrap();
        let worker = live.workers.get_mut(&account.id).unwrap();
        worker.status = crate::i18n::Notice::Error(crate::outbox::Error::Auth);
        assert!(live.sync_summary(true).is_some_and(|summary| summary.warn));
    }
    h.settle();
    h.get(
        Role::Button,
        &crate::i18n::message("accounts-attention")
            .arg("count", 1)
            .to_string(),
    );
    {
        let live = h.app.live.as_mut().unwrap();
        live.workers.get_mut(&account.id).unwrap().status = crate::i18n::Notice::Synced;
        assert!(live.sync_summary(true).is_none());
    }
    h.settle();
    assert!(h.find(Role::Button, synced).is_none());
    h.resize(900, 800);
    h.settle();
    h.click(Role::Button, synced);
    h.settle();
    h.get(Role::Label, &last_sync);
    h.click(Role::Button, crate::i18n::label!("close"));
    h.settle();
    assert!(h.find(Role::Label, &last_sync).is_none());

    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    for address in ["home@example.org", "work@example.org"] {
        let mut account = crate::account::Account::preset(address);
        account.interval = u32::MAX;
        account.save(&store, None).unwrap();
    }
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    for account in &live.accounts {
        let worker = live.workers.get_mut(&account.id).unwrap();
        worker.passwords = Some("test".into());
        worker.status = crate::i18n::Notice::Synced;
        worker.last_success = Some("12-21 10:05".into());
    }
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.get(Role::Button, all_synced);
    assert!(h.find(Role::Label, synced).is_none());
    assert_eq!(
        h.all(Role::Label)
            .into_iter()
            .filter(|label| label.name() == Some(last_sync.as_str()))
            .count(),
        2
    );
    h.click(Role::Button, all_synced);
    h.settle();
    assert_eq!(
        h.all(Role::Label)
            .into_iter()
            .filter(|label| label.name() == Some(synced))
            .count(),
        2
    );
    h.click(Role::Button, crate::i18n::label!("close"));
    h.settle();
    assert!(h.find(Role::Label, synced).is_none());
    let first = h.app.live.as_ref().unwrap().accounts[0].id.clone();
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&first)
        .unwrap()
        .status = crate::i18n::Notice::Paused;
    h.settle();
    h.get(
        Role::Button,
        &crate::i18n::message("accounts-paused")
            .arg("count", 1)
            .to_string(),
    );
    let second = h.app.live.as_ref().unwrap().accounts[1].id.clone();
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&second)
        .unwrap()
        .status = crate::i18n::Notice::Error(crate::outbox::Error::Auth);
    h.settle();
    h.get(
        Role::Button,
        &crate::i18n::message("accounts-attention")
            .arg("count", 1)
            .to_string(),
    );
    h.get(Role::Label, crate::outbox::Error::Auth.message());
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&first)
        .unwrap()
        .status = crate::i18n::Notice::LocalMail;
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&second)
        .unwrap()
        .status = crate::i18n::Notice::Synced;
    h.settle();
    assert!(h.find(Role::Button, all_synced).is_none());
    h.get(Role::Button, crate::i18n::label!("local-mail"));
    // A failed toast cannot determine the sync result, even before the first batch.
    {
        let live = h.app.live.as_mut().unwrap();
        live.workers.get_mut(&first).unwrap().status = crate::i18n::Notice::Synced;
        let active = live.workers.get_mut(&second).unwrap();
        active.status = crate::i18n::Notice::Syncing;
        active.notification_failed = true;
        assert_eq!(
            live.sync_summary(true).map(|s| s.text),
            Some(crate::i18n::label!("notice-syncing").to_owned())
        );
        live.workers.get_mut(&second).unwrap().status = crate::i18n::Notice::Synced;
        let summary = live.sync_summary(true).unwrap();
        assert_eq!(summary.text, all_synced);
        assert_eq!(
            summary.tooltip,
            format!(
                "{all_synced} · {}",
                crate::i18n::Notice::NotifyFailed.text()
            )
        );
    }
}

#[test]
fn sync_status_toggle_keeps_focus_and_dialog_stays_above_composer() {
    let last_sync = crate::i18n::message("last-sync")
        .arg("last", "12-21 10:05")
        .to_string();
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("reader@example.org");
    account.interval = u32::MAX;
    account.save(&store, None).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let worker = live.workers.get_mut(&account.id).unwrap();
    worker.passwords = Some("test".into());
    worker.status = crate::i18n::Notice::Syncing;
    worker.last_success = Some("12-21 10:05".into());
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.key(Key::Escape);
    h.settle();
    h.key(Key::Tab);
    h.key(Key::Tab);
    h.settle();
    assert_eq!(
        h.focused().unwrap().name(),
        Some(crate::i18n::label!("expand"))
    );
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&account.id)
        .unwrap()
        .status = crate::i18n::Notice::Synced;
    h.settle();
    assert_eq!(
        h.focused().unwrap().name(),
        Some(crate::i18n::label!("expand"))
    );

    // Wide sidebar at the 1080 breakpoint must shrink search instead of pushing window controls off-screen.
    h.resize(1080, 800);
    h.app.nav = 290.0;
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&account.id)
        .unwrap()
        .notification_failed = true;
    h.settle();
    let search = h.get(Role::TextInput, crate::i18n::label!("search")).rect();
    let summary = h
        .get(Role::Button, crate::i18n::Notice::NotifyFailed.text())
        .rect();
    let refresh = h.get(Role::Button, crate::i18n::label!("refresh")).rect();
    let close = h.get(Role::Button, crate::i18n::label!("close")).rect();
    assert!(search.w > 80.0 && search.right() < summary.x);
    assert!(summary.right() <= refresh.x && close.right() <= 1081.0);

    // Sync details dialog must layer above an expanded compose editor so Close stays clickable.
    h.app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&account.id)
        .unwrap()
        .notification_failed = false;
    h.resize(900, 800);
    h.settle();
    h.click(Role::Button, zh::NEW);
    h.settle();
    assert!(h.app.editor.as_ref().is_some_and(|e| !e.collapsed));
    h.click(Role::Button, crate::i18n::label!("synced"));
    h.settle();
    h.get(Role::Label, &last_sync);
    h.click(Role::Button, crate::i18n::label!("close"));
    h.settle();
    assert!(h.find(Role::Label, &last_sync).is_none());
    assert!(h.app.editor.as_ref().is_some_and(|e| !e.collapsed));
}

#[test]
fn sync_progress_shows_receive_state_when_sending_is_unconfigured() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("reader@example.org");
    profile.label = "工作".into();
    profile.interval = u32::MAX;
    profile.save(&db, None).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let worker = live.workers.get_mut(&profile.id).unwrap();
    worker.passwords = Some("test".into());
    worker.status = crate::i18n::Notice::Syncing;
    worker.last_success = Some("12-16 09:25".into());
    worker.progress = Some(crate::sync::SyncProgress {
        folder: "INBOX".into(),
        processed: 50,
        total: None,
    });
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    // The initial, indeterminate progress bar continuously animates.
    h.frame();
    h.frame();
    assert_eq!(
        h.all(Role::Label)
            .iter()
            .filter(|item| item.name() == Some("正在同步…"))
            .count(),
        1
    );
    h.get(Role::Button, "正在同步…");
    assert!(h.find(Role::Label, "发信待配置").is_some());
    assert!(h.find(Role::Label, "上次同步 12-16 09:25").is_none());
    assert!(h.find(Role::Label, "已读取 50 封").is_none());
    let synced_y = h.get(Role::Label, "发信待配置").rect().y;
    let sidebar_sync = h
        .all(Role::Label)
        .into_iter()
        .find(|item| item.name() == Some("正在同步…"))
        .unwrap()
        .rect();
    h.move_to((
        sidebar_sync.x + sidebar_sync.w * 0.5,
        sidebar_sync.y + sidebar_sync.h * 0.5,
    ));
    h.advance(Duration::from_secs(1));
    assert!(
        h.find(Role::Label, "正在同步… · 上次同步 12-16 09:25")
            .is_some()
    );
    h.click(Role::Button, "正在同步…");
    h.advance(Duration::from_millis(50));
    assert!(h.find(Role::Label, "已读取 50 封").is_some());
    assert!(h.find(Role::Label, "上次同步 12-16 09:25").is_some());
    let worker = h
        .app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&profile.id)
        .unwrap();
    worker.progress.as_mut().unwrap().total = Some(120);
    h.settle();
    assert!(h.find(Role::Label, "42%").is_some());
    capture(&h, "sync-progress");
    h.click(Role::Button, crate::i18n::label!("close"));
    h.settle();
    assert!(h.find(Role::Label, "42%").is_none());
    assert_eq!(
        h.get(Role::Label, "发信待配置").rect().y,
        synced_y,
        "sidebar progress must not shift account layout height"
    );
    let worker = h
        .app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&profile.id)
        .unwrap();
    worker.progress = None;
    worker.status = crate::i18n::Notice::Synced;
    h.settle();
    assert_eq!(
        h.get(Role::Label, "发信待配置").rect().y,
        synced_y,
        "switching between Synced and Syncing must not shift sidebar height"
    );
    let worker = h
        .app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&profile.id)
        .unwrap();
    worker.status = crate::i18n::Notice::Error(crate::outbox::Error::Auth);
    h.settle();
    assert_eq!(
        h.get(Role::Label, "发信待配置").rect().y,
        synced_y,
        "switching to auth error must not add a second last-sync line"
    );
    assert!(h.find(Role::Label, "42%").is_none());
    assert_eq!(
        h.all(Role::Label)
            .iter()
            .filter(|item| item.name() == Some(crate::outbox::Error::Auth.message()))
            .count(),
        1
    );
    h.get(
        Role::Button,
        &crate::i18n::message("accounts-attention")
            .arg("count", 1)
            .to_string(),
    );
    capture(&h, "sync-error");
    let mut narrow = window(480);
    narrow.app.live = h.app.live.take();
    narrow.app.inbox = h.app.inbox.take();
    narrow.settle();
    narrow.click(Role::Button, zh::SHOW_NAV);
    narrow.settle();
    assert!(
        narrow
            .find(Role::Label, crate::outbox::Error::Auth.message())
            .is_some()
    );
    assert!(narrow.find(Role::Label, "发信待配置").is_some());
    capture(&narrow, "sync-error-narrow");
    let live = narrow.app.live.as_mut().unwrap();
    live.accounts[0].pop = true;
    let worker = live.workers.get_mut(&profile.id).unwrap();
    worker.uidl_missing = true;
    worker.status = crate::i18n::Notice::Error(crate::outbox::Error::Uidl);
    narrow.settle();
    capture(&narrow, "sync-uidl-narrow");
    narrow.click(Role::Button, zh::SWITCH_IMAP);
    narrow.settle();
    assert!(narrow.find(Role::Label, zh::POP_KEEP).is_some());
    assert_eq!(
        narrow
            .get(Role::TextInput, "收信 · IMAP · 端口")
            .node
            .value(),
        Some("993")
    );
}

#[test]
fn sent_copy_reply_keeps_sender_from_queue_and_reminder_after_reordering() {
    use crate::components::queue::{Folder, Queue};
    use crate::outbox::{Draft, Store};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut primary = crate::account::Account::preset("primary@example.org");
    primary.primary = true;
    primary.signature = "工作签名".into();
    primary.save(&db, None).unwrap();
    let mut owner = crate::account::Account::preset("home@example.org");
    owner.primary = false;
    owner.label = "生活".into();
    owner.signature = "生活签名".into();
    owner.sign_reply = true;
    owner.save(&db, None).unwrap();
    let mut draft = Draft::default();
    draft.content.account = owner.id.clone();
    draft.content.from = owner.sender();
    draft.content.to = "guest@example.org".into();
    draft.content.cc = "copy@example.org".into();
    draft.content.subject = "周末聚会".into();
    draft.content.body = "周六上午见".into();
    db.save(&draft, Some(0)).unwrap();
    db.0.execute_batch("UPDATE recipients SET state='submitted'; UPDATE letters SET copy='saved';")
        .unwrap();
    let target = db.sent_target(&draft.id).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    live.queue = Some(Queue::new(Folder::Sent));
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::Button, "打开副本");
    h.settle();
    assert!(h.app.local.is_some());
    assert!(h.find(Role::Button, zh::BACK).is_some());
    assert!(h.find(Role::Label, zh::LOCAL).is_none());
    h.shortcut(Shortcut::command('r'));
    h.settle();
    let reply = h.app.editor.as_ref().unwrap();
    assert_eq!(reply.from, owner.email);
    assert_eq!(reply.to, "guest@example.org");
    assert_eq!(reply.signature, owner.signature);
    assert_eq!(reply.original_account.as_ref(), Some(&owner.id));
    let reply_id = reply.draft.id.clone();
    h.click(Role::Button, "保存并关闭");
    h.settle();
    let saved = db.draft(&reply_id).unwrap();
    assert_eq!(saved.content.account, owner.id);
    assert_eq!(saved.content.original_account.as_ref(), Some(&owner.id));

    let (pending, rx) = mpsc::channel();
    h.app.loading = Some(rx);
    h.app.locate_mail(target);
    assert!(
        pending
            .send(mail::parse(include_bytes!("../../assets/mail/code.eml")))
            .is_err()
    );
    let live = h.app.live.as_mut().unwrap();
    live.accounts.reverse();
    h.app.inbox = Some(live.inbox().unwrap());
    h.settle();
    h.shortcut(Shortcut::command('r').shift());
    h.settle();
    let reply = h.app.editor.as_ref().unwrap();
    assert_eq!(reply.from, owner.email);
    assert_eq!(reply.to, "guest@example.org");
    assert_eq!(reply.cc, "copy@example.org");
    assert_eq!(reply.signature, owner.signature);
    assert_eq!(reply.draft.content.account, owner.id);
    capture(&h, "sent-reply");
    h.click(Role::Button, "保存并关闭");
    h.settle();

    let (file, rx) = mpsc::channel();
    h.app.loading = Some(rx);
    file.send(mail::parse(include_bytes!("../../assets/mail/code.eml")))
        .ok()
        .unwrap();
    h.settle();
    assert!(h.find(Role::Label, zh::LOCAL).is_some());
    h.shortcut(Shortcut::command('r'));
    h.settle();
    let external = h.app.editor.as_ref().unwrap();
    assert_eq!(external.from, primary.email);
    assert!(external.original_account.is_none());
}

#[test]
fn reply_all_and_forward_preserve_the_correct_addresses_thread_and_attachments() {
    use mail_parser::MessageParser;
    let mut account = crate::account::Account::preset("me@example.org");
    account.sign_reply = true;
    account.signature = "工作签名".into();
    let raw = concat!(
        "From: Sender <sender@example.org>\r\n",
        "Reply-To: Team <team@example.org>\r\n",
        "To: Me <ME@example.org>, First <first@example.org>, team@example.org\r\n",
        "Cc: first@example.org, Second <second@example.org>, me@example.org\r\n",
        "Message-ID: <parent@example.org>\r\n",
        "References: <root@example.org> <middle@example.org>\r\n",
        "Subject: Review\r\nMIME-Version: 1.0\r\n",
        "Content-Type: multipart/mixed; boundary=demo\r\n\r\n",
        "--demo\r\nContent-Type: text/plain\r\n\r\nAgenda\r\n",
        "--demo\r\nContent-Type: application/octet-stream\r\n",
        "Content-Disposition: attachment; filename=agenda.txt\r\n\r\nfile\r\n--demo--\r\n"
    );
    let original = mail::parse(raw.as_bytes()).unwrap();
    for all in [false, true] {
        let mut reply = Editor::reply(&original, Some(&account), true, all);
        reply.bind(&account);
        assert_eq!(reply.to, "team@example.org");
        assert_eq!(
            reply.cc,
            if all {
                "first@example.org, second@example.org"
            } else {
                ""
            }
        );
        assert!(reply.draft.files.is_empty());
        assert_eq!(reply.signature, "工作签名");
        let (envelope, wire) = reply.draft.prepare().unwrap();
        assert_eq!(envelope.len(), if all { 3 } else { 1 });
        let message = MessageParser::default().parse(&wire).unwrap();
        assert_eq!(message.in_reply_to().as_text(), Some("parent@example.org"));
        assert_eq!(
            message.references().as_text_list().unwrap(),
            [
                "root@example.org",
                "middle@example.org",
                "parent@example.org"
            ]
        );
        assert!(message.body_text(0).unwrap().contains("> Agenda"));
        assert_eq!(message.attachments().count(), 0);
    }
    let short_thread = raw.replace(
        "References: <root@example.org> <middle@example.org>",
        "In-Reply-To: <root@example.org>",
    );
    let parent = mail::parse(short_thread.as_bytes()).unwrap();
    let mut next = Editor::reply(&parent, Some(&account), true, false);
    next.bind(&account);
    let (_, wire) = next.draft.prepare().unwrap();
    let message = MessageParser::default().parse(&wire).unwrap();
    assert_eq!(
        message.references().as_text_list().unwrap(),
        ["root@example.org", "parent@example.org"]
    );

    let multiple = raw.replace("References:", "In-Reply-To:");
    assert!(
        mail::parse(multiple.as_bytes())
            .unwrap()
            .references
            .is_empty()
    );
    let both = raw.replace(
        "References:",
        "In-Reply-To: <other@example.org>\r\nReferences:",
    );
    assert_eq!(
        mail::parse(both.as_bytes()).unwrap().references,
        original.references
    );

    let mut forwarded = Editor::reply(&original, Some(&account), false, false);
    forwarded.bind(&account);
    assert!(forwarded.to.is_empty() && forwarded.cc.is_empty() && forwarded.bcc.is_empty());
    forwarded.to = "new@example.org".into();
    let (_, wire) = forwarded.draft.prepare().unwrap();
    let forward = MessageParser::default().parse(&wire).unwrap();
    assert_eq!(forward.attachments().next().unwrap().contents(), b"file");
    assert!(forward.in_reply_to().as_text().is_none());
    let own = mail::parse(
        concat!(
            "From: Me <ME@example.org>\r\nTo: first@example.org, me@example.org\r\n",
            "Cc: second@example.org\r\nSubject: Review\r\n\r\nAgenda"
        )
        .as_bytes(),
    )
    .unwrap();
    let reply = Editor::reply(&own, Some(&account), true, false);
    assert_eq!(reply.to, "first@example.org");
}

#[test]
fn draft_write_failure_preserves_old_revision_and_all_pending_edits_for_export_and_retry() {
    use crate::outbox::{Draft, Store};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("writer@example.org");
    profile.interval = u32::MAX;
    profile.primary = true;
    profile.save(&db, None).unwrap();
    let mut draft = Draft::default();
    draft.content.account = profile.id.clone();
    draft.content.from = profile.sender();
    draft.content.subject = "开会时间".into();
    draft.content.body = "上一个版本".into();
    draft.content.to = "team@example.org".into();
    draft.files.push(crate::mail::attachment::Attachment::new(
        "草稿.txt",
        b"original".to_vec(),
    ));
    db.save(&draft, None).unwrap();
    let id = draft.id.clone();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    live.store
        .0
        .execute_batch(
            "CREATE TEMP TRIGGER reject_second_file BEFORE INSERT ON files
        WHEN NEW.ordinal=1 BEGIN SELECT RAISE(ABORT,'simulated write failure'); END;",
        )
        .unwrap();
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let mut editor = Editor::resume(draft);
    editor.cc = "copy@example.org".into();
    editor.bcc = "hidden@example.org".into();
    editor.body = "保留最新内容".into();
    editor.signature = "研发部".into();
    let png = include_bytes!("../../assets/logo.png").as_slice();
    editor.attach_screenshot(cpui::ClipboardImage::from_png(png).unwrap());
    let expected = editor.draft.content.clone();
    h.app.compose(editor);
    h.settle();
    h.click(Role::Button, "保存并关闭");
    h.settle();
    assert!(h.find(Role::Button, "另存本地").is_some());
    assert!(h.find(Role::Button, "重试保存").is_some());
    capture(&h, "draft-storage-error");
    let draft = &h.app.editor.as_ref().unwrap().draft;
    assert!(draft.content == expected);
    let previous = db.draft(&id).unwrap();
    assert_eq!(previous.files[0].data.as_ref(), b"original");
    assert_eq!(previous.content.body, "上一个版本");
    assert_eq!(previous.files.len(), 1);
    let backup = tempfile::tempdir().unwrap();
    assert!(draft.export(&backup.path().join("absent")).is_err());
    draft.export(backup.path()).unwrap();
    let folder = std::fs::read_dir(backup.path())
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    let body = std::fs::read_to_string(folder.join("草稿.txt")).unwrap();
    for value in [
        &expected.to,
        &expected.cc,
        &expected.bcc,
        &expected.subject,
        &expected.body,
        &expected.signature,
    ] {
        assert!(body.contains(value));
    }
    let exported: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|file| std::fs::read(file.unwrap().path()).unwrap())
        .collect();
    assert_eq!(exported.len(), 3);
    for file in &draft.files {
        assert!(
            exported
                .iter()
                .any(|bytes| bytes.as_slice() == file.data.as_ref())
        );
    }
    h.app
        .live
        .as_mut()
        .unwrap()
        .store
        .0
        .execute_batch("DROP TRIGGER reject_second_file")
        .unwrap();
    h.click(Role::Button, "重试保存");
    h.settle();
    let retried = db.draft(&id).unwrap();
    assert!(retried.content == expected);
    assert_eq!(retried.files.len(), 2);
    assert_eq!(retried.files[0].data.as_ref(), b"original");
    assert_eq!(retried.files[1].data.as_ref(), png);
    assert!(h.find(Role::Button, "重试保存").is_none());
}

#[test]
fn draft_list_confirms_discard_and_restores_screenshot_and_file_after_restart() {
    use crate::components::queue::{Folder, Queue};
    use crate::outbox::{Draft, Store};
    let dir = tempfile::tempdir().unwrap();
    let mut db = Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("sender@example.org");
    account.can_send = true;
    account.label = "工作".into();
    account.color = Some(2);
    account.save(&db, None).unwrap();
    let original = dir.path().join("会议.txt");
    std::fs::write(&original, b"agenda").unwrap();
    let png = include_bytes!("../../assets/logo.png").as_slice();
    let saved = {
        let live = live::Live::open(dir.path().to_owned()).unwrap();
        let mut h = window(1280);
        h.app.inbox = Some(live.inbox().unwrap());
        h.app.live = Some(live);
        h.app.compose(Editor::mailto(
            "lin@example.org".into(),
            "下周的评审时间".into(),
            "周三上午十点".into(),
        ));
        h.settle();
        let editor = h.app.editor.as_mut().unwrap();
        editor.cc = "cc@example.org".into();
        editor.bcc = "hidden@example.org".into();
        editor.attach_screenshot(cpui::ClipboardImage::from_png(png).unwrap());
        h.ctx.input.dropped.push(original.clone());
        h.frame();
        let draft = h.app.editor.as_ref().unwrap().draft.clone();
        assert_eq!(draft.files.len(), 2);
        h.click(Role::Button, zh::MINIMIZE);
        h.settle();
        assert!(db.draft(&draft.id).unwrap().content == draft.content);
        draft
    };
    std::fs::remove_file(original).unwrap();
    let mut other = Draft::default();
    other.content.account = account.id.clone();
    other.content.from = account.sender();
    other.content.subject = "周末骑行".into();
    other.files.push(crate::mail::attachment::Attachment::new(
        "临时.txt",
        b"test".to_vec(),
    ));
    db.save(&other, None).unwrap();
    drop(db);
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    live.queue = Some(Queue::new(Folder::Drafts));
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.resize(480, 650);
    h.settle();
    capture(&h, "drafts-narrow");
    assert!(h.find(Role::Label, "本机草稿 · 2").is_some());
    assert!(h.find(Role::Label, "2 个附件").is_some());
    let db = Store::open(dir.path()).unwrap();
    h.click(Role::Button, "放弃草稿 · 周末骑行");
    h.settle();
    capture(&h, "drafts-confirm");
    h.key(Key::Escape);
    h.settle();
    assert_eq!(db.entries().unwrap().len(), 2);
    h.click(Role::Button, "放弃草稿 · 周末骑行");
    h.settle();
    // Reordering the list while the confirmation is open must preserve its target.
    db.0.execute(
        "UPDATE letters SET updated=updated+100 WHERE id=?1",
        [&saved.id],
    )
    .unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    assert_eq!(h.app.live.as_ref().unwrap().entries[0].id, saved.id);
    h.click(Role::Button, zh::DISCARD);
    h.settle();
    assert!(db.draft(&other.id).is_err());
    assert_eq!(
        db.0.query_row("SELECT count(*) FROM files", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        2
    );
    h.click(Role::Button, "继续编辑");
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.draft.id, saved.id);
    assert!(editor.draft.content == saved.content);
    assert_eq!(editor.draft.files[0].name, "截图.png");
    assert_eq!(&*editor.draft.files[0].data, png);
    assert_eq!(&*editor.draft.files[1].data, b"agenda");
    capture(&h, "drafts-resume");
}

#[test]
fn outbox_keeps_mixed_results_open_and_confirms_only_the_selected_address() {
    use crate::components::queue::{Folder, Queue};
    use crate::outbox::{Draft, Store};
    let dir = tempfile::tempdir().unwrap();
    let mut store = Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("sender@example.org");
    account.can_send = true;
    account.save(&store, None).unwrap();
    let mut draft = Draft::default();
    draft.content.account = account.id.clone();
    draft.content.from = account.email.clone();
    draft.content.subject = "项目评审安排".into();
    draft.content.to = "chen@example.org, an@example.org, yao@example.org, lin@example.org".into();
    draft.content.body = "下午三点".into();
    store.save(&draft, Some(0)).unwrap();
    store.0.execute_batch("
        UPDATE letters SET copy='pending',retry_copy=1;
        UPDATE recipients SET attempts=1,state='submitted',code=250;
        UPDATE recipients SET state='queued',code=451,due=unixepoch()+30 WHERE address='an@example.org';
        UPDATE recipients SET state='failed',code=550 WHERE address='yao@example.org';
        UPDATE recipients SET state='finishing',code=NULL WHERE address='lin@example.org';
    ").unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    live.queue = Some(Queue::new(Folder::Outbox));
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    assert!(h.get(Role::Link, "发件箱").node.aria_current().is_some());
    assert!(h.get(Role::Link, "草稿箱").node.aria_current().is_none());
    assert!(h.find(Role::Label, "待处理 · 1 个任务").is_some());
    assert!(
        h.find(
            Role::Label,
            "已提交 1 · 待重试 1 · 失败 1 · 发送结果待确认 1"
        )
        .is_some()
    );
    assert!(h.find(Role::Button, "确认已发").is_none());
    capture(&h, "outbox-summary");
    h.click(Role::Button, "重试保存");
    h.settle();
    assert_eq!(store.entries().unwrap()[0].retry_copy, 0);
    assert!(store.ready(&account.id, 0).unwrap().is_none());
    h.click(Role::Button, "查看结果");
    h.settle();
    capture(&h, "outbox-results");
    h.click(Role::Button, "选择重发");
    h.settle();
    capture(&h, "outbox-resend");
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Button, "确认重发").is_none());
    assert_eq!(store.entries().unwrap()[0].recipients[3].state, "unknown");
    h.click(Role::Button, "仅重试失败地址");
    h.settle();
    assert!(h.find(Role::Button, "收起结果").is_some());
    let entry = store.entries().unwrap().pop().unwrap();
    assert_eq!(entry.recipients[0].state, "submitted");
    assert!(entry.recipients[1].due > 0);
    assert_eq!(entry.recipients[2].state, "queued");
    assert_eq!(entry.recipients[2].attempts, 0);
    assert_eq!(entry.recipients[3].state, "unknown");
    h.click(Role::Button, "取消发送");
    h.settle();
    h.click(Role::Button, "确认取消");
    h.settle();
    assert_eq!(store.pending_letters().unwrap(), 1);
    assert!(store.ready(&account.id, i64::MAX).unwrap().is_none());
    h.resize(480, 800);
    h.settle();
    capture(&h, "outbox-narrow");
    h.click(Role::Button, "选择重发");
    h.settle();
    h.click(Role::Button, "确认重发");
    h.settle();
    let entry = store.entries().unwrap().pop().unwrap();
    let states = entry
        .recipients
        .iter()
        .map(|r| r.state.as_str())
        .collect::<Vec<_>>();
    assert_eq!(states, ["submitted", "cancelled", "cancelled", "queued"]);
    assert_eq!(store.ready(&account.id, 0).unwrap(), Some(draft.id));
}

#[test]
fn exit_prompt_pauses_restores_and_resolves_buffered_letters() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("sender@example.org");
    account.can_send = true;
    account.undo = 60;
    account.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let mut editor = Editor::mailto(
        "to@example.org".into(),
        "周末日程".into(),
        "确认内容".into(),
    );
    editor.cc = "copy@example.org".into();
    editor.bcc = "hidden@example.org".into();
    editor
        .draft
        .files
        .push(crate::mail::attachment::Attachment::new(
            "附件.txt",
            b"test".to_vec(),
        ));
    let id = editor.draft.id.clone();
    h.app.compose(editor);
    h.settle();
    let before = h.app.editor.as_ref().unwrap().draft.content.clone();
    h.click(Role::Button, zh::SEND);
    h.settle();
    capture(&h, "undo-bar");
    h.click(Role::Button, "撤销发送");
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert!(editor.draft.content == before);
    assert_eq!(&*editor.draft.files[0].data, b"test");
    assert!(store.holds().unwrap().is_empty());
    h.click(Role::Button, zh::SEND);
    h.settle();
    h.resize(480, 600);
    h.settle();
    for action in ["取消退出", "Esc", "退回草稿"] {
        assert!(!h.app.close_requested(Window::MAIN));
        h.settle();
        assert!(store.holds().unwrap()[0].1 <= -2);
        assert!(h.find(Role::Button, "保留队列并退出").is_none());
        assert!(h.find(Role::Button, "立即发出").is_some());
        capture(&h, "exit-buffer");
        if action == "Esc" {
            h.key(Key::Escape);
        } else {
            h.click(Role::Button, action);
        }
        h.settle();
        assert!(h.app.live.as_ref().unwrap().exit.is_none());
        if action != "退回草稿" {
            assert!(store.holds().unwrap()[0].1 > crate::outbox::millis());
        }
    }
    assert!(store.draft(&id).unwrap().content == before);
    h.click(Role::Button, "继续编辑");
    h.settle();
    h.click(Role::Button, zh::SEND);
    h.settle();
    assert!(!h.app.close_requested(Window::MAIN));
    h.settle();
    h.click(Role::Button, "立即发出");
    h.settle();
    assert!(store.holds().unwrap().is_empty());
    assert!(store.entries().unwrap()[0].pending());
    assert!(!h.app.close_requested(Window::MAIN));
    h.settle();
    assert!(h.find(Role::Button, "保留队列并退出").is_some());
    assert!(h.find(Role::Button, "立即发出").is_none());
    h.click(Role::Button, "取消退出");
    h.settle();
    store
        .0
        .execute(
            "UPDATE letters SET hold_until=?1 WHERE id=?2",
            rusqlite::params![crate::outbox::millis() - 1, id],
        )
        .unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    assert!(h.find(Role::Button, "撤销发送").is_none());
    assert!(h.find(Role::Button, "立即发出").is_none());
    assert!(
        store
            .ready(&account.id, crate::outbox::now())
            .unwrap()
            .is_some()
    );
    let mut restarted = crate::outbox::Store::open(dir.path()).unwrap();
    restarted.recover().unwrap();
    h.app.live.as_mut().unwrap().refresh_entries();
    h.settle();
    assert!(h.find(Role::Button, "撤销发送").is_none());
    assert!(h.find(Role::Button, "立即发出").is_some());
    assert!(
        store
            .ready(&account.id, crate::outbox::now())
            .unwrap()
            .is_none()
    );
    capture(&h, "recovered-outbox");
    h.click(Role::Button, "退回编辑");
    h.settle();
    assert!(h.app.editor.as_ref().unwrap().draft.content == before);
}

#[test]
fn attachment_limits_warn_before_submission_and_allow_offline_saves() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("sender@example.org");
    profile.can_send = true;
    profile.undo = 60;
    profile.size = Some(100_000);
    profile.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let mut editor = Editor::mailto("test@example.org".into(), "资料".into(), "正文".into());
    let id = editor.draft.id.clone();
    for name in ["a.bin", "b.bin"] {
        editor
            .draft
            .files
            .push(crate::mail::attachment::Attachment::new(
                name,
                vec![0x85; 37499],
            ));
    }
    editor
        .draft
        .files
        .push(crate::mail::attachment::Attachment::new(
            "c.bin",
            vec![0x88],
        ));
    h.app.compose(editor);
    h.settle();
    capture(&h, "attachment-limit");
    h.resize(480, 600);
    h.settle();
    capture(&h, "attachment-narrow");
    assert!(h.get(Role::Button, zh::SEND).node.is_disabled());
    h.click(Role::MultilineTextInput, zh::BODY);
    h.shortcut(Shortcut::command(Key::Enter));
    h.shortcut(Shortcut::command('s'));
    h.settle();
    assert_eq!(store.draft(&id).unwrap().files.len(), 3);
    h.app.live.as_mut().unwrap().accounts[0].size = Some(110_000);
    h.settle();
    capture(&h, "attachment-warn");
    assert!(!h.get(Role::Button, zh::SEND).node.is_disabled());
    h.click(Role::Button, zh::SEND);
    h.settle();
    assert!(h.app.editor.is_none());
    assert_eq!(store.holds().unwrap().len(), 1);
}

#[test]
fn identical_copies_keep_read_state_and_submission_bound_to_the_selected_account() {
    use crate::{account::Account, organize::Change, outbox::Store};
    let root = tempfile::tempdir().unwrap();
    let mut db = Store::open(root.path()).unwrap();
    let mut work = Account::preset("work@example.org");
    work.primary = true;
    work.label = "工作".into();
    work.signature = "工作签名".into();
    let mut home = Account::preset("home@example.org");
    home.label = "生活".into();
    home.signature = "生活签名".into();
    let now = crate::outbox::now();
    let raw = concat!(
        "From: Guest <guest@example.org>\r\nTo: team@example.org\r\n",
        "Cc: work@example.org, home@example.org\r\n",
        "Subject: Weekend\r\nMessage-ID: <same@example.org>\r\n\r\nSaturday"
    );
    for account in [&mut work, &mut home] {
        account.can_send = true;
        account.interval = u32::MAX;
        account.save(&db, None).unwrap();
        db.0.execute("INSERT INTO folders VALUES(?1,'INBOX',9)", [&account.id])
            .unwrap();
        db.0.execute("INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
            VALUES(?1,'INBOX',9,42,?3,'Guest','guest@example.org','Weekend','Saturday',1,0,0,?2)",
            rusqlite::params![account.id,raw.as_bytes(), now]).unwrap();
    }
    let live = live::Live::open(root.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.settings.auto_read = 0;
    let inbox = h.app.inbox.as_ref().unwrap();
    assert_eq!(inbox.visible.len(), 2);
    let key = inbox.key().unwrap();
    assert_eq!(db.locate(key).unwrap().account, home.id);
    acceptance::wait_until(&mut h, |app| app.live.as_ref().unwrap().body.is_some());
    h.settle();
    let inbox = h.app.inbox.as_ref().unwrap();
    let live = h.app.live.as_mut().unwrap();
    assert_eq!(
        live.accounts.iter().find(|a| a.primary).unwrap().id,
        work.id
    );
    for (index, account) in live.accounts.iter().enumerate() {
        assert_eq!(inbox.unread[index], usize::from(account.id == work.id));
    }
    let tag = db.tag(None, "周末", 0, 1).unwrap();
    db.apply_tag(&[key], tag, true).unwrap();
    db.priority(&[key], 1).unwrap();
    db.change(key, Change::Star(true)).unwrap();
    db.schedule(key, now + 3600, now).unwrap();
    let rows = db.index().unwrap();
    let other = rows.iter().find(|r| r.account == work.id).unwrap();
    assert!(other.unread && other.tags.is_empty() && other.reminder.is_none());
    assert_eq!(other.priority, 0);
    assert!(!other.starred);
    let selected = rows.iter().find(|r| r.account == home.id).unwrap();
    assert!(selected.starred);
    assert!(!selected.unread);
    assert_eq!(selected.tags, [tag]);
    assert_eq!(selected.priority, 1);
    assert_eq!(selected.reminder, Some(now + 3600));
    live.reload = true;
    h.settle();
    h.shortcut(Shortcut::command('r'));
    h.settle();
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.from, home.email);
    assert_eq!(editor.signature, home.signature);
    let id = editor.draft.id.clone();
    h.click(Role::ComboBox, zh::CHANGE_ACCOUNT);
    h.settle();
    h.click(Role::ListBoxOption, "工作 · work@example.org");
    h.settle();
    assert!(h.find(Role::Button, "确认切换").is_some());
    assert_eq!(h.app.editor.as_ref().unwrap().from, home.email);
    capture(&h, "cross-account-confirm");
    h.click(Role::Button, "取消");
    h.settle();
    h.click(Role::MultilineTextInput, zh::BODY);
    h.shortcut(Shortcut::command(Key::Enter));
    h.settle();
    assert!(h.app.editor.is_none());
    drop(h);

    let mut next = Account::preset("next@example.org");
    next.primary = true;
    next.can_send = true;
    next.save(&db, None).unwrap();
    drop(db);
    let mut db = Store::open(root.path()).unwrap();
    db.recover().unwrap();
    let accounts = Account::load(&db).unwrap();
    assert_eq!(accounts.iter().find(|a| a.primary).unwrap().id, next.id);
    let now = crate::outbox::now();
    assert!(db.ready(&work.id, now).unwrap().is_none());
    assert!(db.ready(&next.id, now).unwrap().is_none());
    assert_eq!(db.ready(&home.id, now).unwrap().as_ref(), Some(&id));
    let mut session = crate::outbox::tests::smtp(&[250, 250, 354, 250]);
    db.submit(&mut session, &id, &home.id, now, None).unwrap();
    let wire = String::from_utf8_lossy(&session.0.get_ref().wire);
    assert!(wire.starts_with("MAIL FROM:<home@example.org>\r\nRCPT TO:<guest@example.org>\r\n"));
    let sent = db.sent(&id).unwrap();
    let message = mail::parse(&sent).unwrap();
    assert_eq!(message.address, home.email);
    assert!(message.plain.contains(&home.signature));
    assert_eq!(db.entries().unwrap()[0].account, home.id);

    db.0.execute(
        "INSERT INTO capabilities(account, precise) VALUES(?1, 1)",
        [&home.id],
    )
    .unwrap();
    let wrong = db.locate(other.key).unwrap();
    assert!(matches!(
        db.change(key, Change::Delete(wrong)),
        Err(crate::outbox::Error::Conflict)
    ));
    db.change(key, Change::Delete(db.locate(key).unwrap()))
        .unwrap();
    let deletions =
        db.0.prepare("SELECT message FROM actions WHERE kind='delete'")
            .unwrap()
            .query_map([], |row| row.get::<_, i64>(0))
            .unwrap()
            .collect::<rusqlite::Result<Vec<_>>>()
            .unwrap();
    assert_eq!(deletions, [key]);
    let untouched = db
        .index()
        .unwrap()
        .into_iter()
        .find(|r| r.key == other.key)
        .unwrap();
    assert!(untouched.unread && !untouched.starred);
}

#[test]
fn replies_lock_to_the_owner_and_keep_body_on_confirmed_switch() {
    use crate::account::Account;
    let root = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(root.path().to_owned()).unwrap();
    let mut a = Account::preset("a@example.org");
    a.signature = "A".into();
    a.primary = true;
    let mut b = Account::preset("b@example.org");
    b.signature = "B".into();
    b.color = Some(0);
    for profile in [&mut a, &mut b] {
        profile.save(&live.store, None).unwrap();
    }
    live.accounts = Account::load(&live.store).unwrap();
    assert_eq!(live.accounts[1].color, Some(0));
    assert_eq!(live.accounts[1].short_name(&live.accounts), b.email);
    assert_eq!(live.accounts[0].short_name(&live.accounts), a.email);
    let mut app = Posta {
        live: Some(live),
        ..Posta::default()
    };
    let mail = mail::parse(include_bytes!("../../assets/mail/ride.eml")).unwrap();
    app.compose(Editor::reply(&mail, Some(&b), true, false));
    let editor = app.editor.as_mut().unwrap();
    assert_eq!(editor.from, b.email);
    assert_eq!(editor.signature, "B");
    editor.body = "正文".into();
    let live = app.live.as_mut().unwrap();
    editor.switch_sender(&live.accounts, 0, false);
    assert_eq!(editor.from, b.email);
    editor.switch_sender(&live.accounts, 0, true);
    assert_eq!(editor.from, a.email);
    assert_eq!(editor.signature, "A");
    assert_eq!(editor.body, "正文");
    assert!(editor.save(&mut live.store));
    assert_eq!(
        live.store.draft(&editor.draft.id).unwrap().content.account,
        a.id
    );
}

#[test]
fn long_account_names_show_in_full_and_scroll_on_hover() {
    let email = "a.very.long.account.address.for.scroll.preview@example.org";
    let mut h = window(1280);
    h.app.inbox.as_mut().unwrap().labels[0] = email.into();
    h.settle();
    let nav = h.app.nav;
    let link = h.get(Role::Link, email);
    assert!(link.rect().w <= nav);
    let row_width = h
        .all(Role::ListBoxOption)
        .into_iter()
        .find(|row| row.name().is_some_and(|name| name.contains(email)))
        .expect("the account mail row should be present")
        .rect();
    let account_label = h
        .all(Role::Label)
        .into_iter()
        .find(|label| {
            label.name() == Some(email)
                && label.rect().x >= row_width.x
                && label.rect().y >= row_width.y
                && label.rect().bottom() <= row_width.bottom()
        })
        .expect("the mail row account label should carry the full address")
        .rect();
    assert!(
        account_label.w <= row_width.w * 0.56 + 1.0,
        "the row account label should use at most 56% of the row: {} / {row_width:?}",
        account_label.w
    );
    let expected_cap = (row_width.w - 67.0) * 0.56;
    assert!(
        account_label.w >= expected_cap - 24.0,
        "long row account should not be halved by the spacer: {} vs cap {expected_cap}",
        account_label.w
    );
    // Hovering the fit-sized row account scrolls without jumping its box width.
    h.move_to((
        account_label.x + account_label.w / 2.0,
        account_label.y + account_label.h / 2.0,
    ));
    h.settle();
    let hovered_row_account = h
        .all(Role::Label)
        .into_iter()
        .find(|label| {
            label.name() == Some(email)
                && label.rect().x >= row_width.x
                && label.rect().y >= row_width.y
                && label.rect().bottom() <= row_width.bottom()
        })
        .expect("hovered row account label should remain present")
        .rect();
    assert!(
        (hovered_row_account.y - account_label.y).abs() < 1.0,
        "hovering should keep row account vertically aligned: {hovered_row_account:?} vs {account_label:?}"
    );
    // Clicking a row's account selects the message. Its badge belongs beside the recipient summary.
    let short_account = "生活";
    h.app.inbox.as_mut().unwrap().labels[1] = short_account.into();
    h.settle();
    let reader_x = row_width.right();
    let short_row_label = h
        .all(Role::Label)
        .into_iter()
        .find(|label| {
            label.name() == Some(short_account)
                && label.rect().x >= row_width.x
                && label.rect().right() <= reader_x
        })
        .expect("list should show an unselected row with the short account label")
        .rect();
    h.click_at((
        short_row_label.x + short_row_label.w / 2.0,
        short_row_label.y + short_row_label.h / 2.0,
    ));
    h.settle();
    let selected_id = h.app.inbox.as_ref().unwrap().selected.unwrap();
    assert_eq!(
        h.app.inbox.as_ref().unwrap().headers[selected_id].account,
        1
    );
    let reader_account = h
        .all(Role::Label)
        .into_iter()
        .find(|label| label.name() == Some(short_account) && label.rect().x > reader_x)
        .expect("reader header should show the short account label")
        .rect();
    let reader_address = h
        .all(Role::Label)
        .into_iter()
        .find(|label| {
            label.rect().x > reader_x
                && label
                    .name()
                    .is_some_and(|name| name.contains('@') && name != email)
        })
        .expect("reader header should show the sender address")
        .rect();
    let summary = h.get(Role::Button, zh::DETAILS).rect();
    let caption = h.get(Role::Label, "所属账户").rect();
    assert!(reader_address.bottom() <= summary.y);
    assert!(summary.right() <= caption.x && caption.right() <= reader_account.x);
    assert!(reader_account.y >= summary.y && reader_account.bottom() <= summary.bottom());
    // Click directly on the first row's account dot to verify hit pass-through back to row 0.
    h.click_at((
        account_label.x - 5.0,
        account_label.y + account_label.h / 2.0,
    ));
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, Some(0));
    let rect = link.rect();
    h.hover(Role::Link, email);
    h.settle();
    let stride = h.snapshot().width as usize;
    let before = h.snapshot().pixels.clone();
    h.advance(std::time::Duration::from_millis(2500));
    let after = h.snapshot().pixels.clone();
    let mut changed = 0;
    for y in rect.y as usize + 2..rect.bottom() as usize - 2 {
        for x in rect.x as usize + 18..rect.right() as usize - 2 {
            if before[y * stride + x] != after[y * stride + x] {
                changed += 1;
            }
        }
    }
    assert!(
        changed > 20,
        "hovering a long account name should scroll it: {changed} changed pixels"
    );
    h.click(Role::Link, email);
    h.settle();
    assert!(matches!(
        h.app.inbox.as_ref().unwrap().folder,
        inbox::Folder::Account(0)
    ));
    assert!(
        h.get(Role::Link, email)
            .node
            .description()
            .is_some_and(|description| description.contains(crate::i18n::label!("current-page")))
    );
    let heading = h
        .all(Role::Label)
        .into_iter()
        .find(|label| {
            label.name() == Some(email) && label.rect().x >= nav && label.rect().y < 100.0
        })
        .expect("the account folder heading should carry the full address")
        .rect();
    let first_control = h
        .all(Role::Button)
        .into_iter()
        .map(|button| button.rect())
        .filter(|rect| rect.x >= nav && rect.y < heading.bottom() && rect.bottom() > heading.y)
        .map(|rect| rect.x)
        .min_by(f32::total_cmp)
        .expect("the list heading should have controls");
    h.move_to((first_control - 20.0, heading.y + heading.h / 2.0));
    h.settle();
    let before = h.snapshot().pixels.clone();
    h.advance(std::time::Duration::from_millis(2500));
    let after = h.snapshot().pixels.clone();
    let mut changed = 0;
    for y in heading.y as usize..heading.bottom() as usize {
        for x in heading.x as usize..(first_control - 4.0) as usize {
            if before[y * stride + x] != after[y * stride + x] {
                changed += 1;
            }
        }
    }
    assert!(
        changed > 20,
        "hovering near the first list control should scroll the full-width title: {changed} changed pixels"
    );
}

#[test]
fn mail_row_account_badge_passes_clicks_and_context_menu_through() {
    let long_email = "a.very.long.account.address.for.scroll.preview@example.org";
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    for (id, address) in [("long", long_email), ("work", "work@example.org")] {
        let mut account = crate::account::Account::preset(address);
        account.id = id.into();
        account.label.clear();
        account.paused = true;
        account.primary = id == "long";
        account.save(&db, None).unwrap();
    }
    db.0.execute_batch(
        "INSERT INTO folders VALUES('long','INBOX',1),('work','INBOX',1);
         INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES (1,'long','INBOX',1,1,200,'林','lin@example.org','第一封','',1,0,0),
                (2,'work','INBOX',1,1,100,'陈','chen@example.org','第二封','',1,0,0);",
    )
    .unwrap();
    db.0.execute(
        "UPDATE messages SET body=?1",
        [include_bytes!("../../assets/mail/ride.eml").as_slice()],
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    let nav = h.app.nav;
    let list_label = |h: &Harness<Posta>, name: &str| {
        h.all(Role::Label)
            .into_iter()
            .find(|label| {
                label.name() == Some(name) && label.rect().x >= nav && label.rect().x < nav + 420.0
            })
            .expect("mail row account label should be visible")
            .rect()
    };
    let work_badge = list_label(&h, "work@example.org");
    h.click_at((
        work_badge.x + work_badge.w / 2.0,
        work_badge.y + work_badge.h / 2.0,
    ));
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    // Hover and scroll row 0's long account label, then left-click and right-click directly on it.
    let long_badge = list_label(&h, long_email);
    let target = (
        long_badge.x + long_badge.w / 2.0,
        long_badge.y + long_badge.h / 2.0,
    );
    h.move_to(target);
    h.settle();
    h.advance(std::time::Duration::from_millis(600));
    h.click_at(target);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.secondary_click_at(target);
    h.settle();
    h.get(Role::MenuItem, zh::ADD_STAR);
    h.key(Key::Escape);
    h.settle();

    let (light, dark) = Palette::themes(crate::platform::VisualPreferences {
        reduce_motion: true,
        contrast: None,
    });
    h.ctx.set_themes(light, dark);
    h.click_at((work_badge.x + 2., work_badge.y + 2.));
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(2));
    // Hovering the 6x6 account color dot ahead of the truncated text also reveals the full name.
    h.move_to((long_badge.x - 6., long_badge.y + long_badge.h / 2.));
    h.advance(std::time::Duration::from_secs(1));
    h.settle();
    h.only(Role::Tooltip);
    h.move_to((work_badge.x, work_badge.y));
    h.settle();
    h.move_to(target);
    h.advance(std::time::Duration::from_secs(1));
    h.settle();
    let tooltip = h.only(Role::Tooltip).rect();
    assert!(h.all(Role::Label).iter().any(|label| {
        label.name() == Some(long_email)
            && label.rect().x >= tooltip.x
            && label.rect().y >= tooltip.y
            && label.rect().bottom() <= tooltip.bottom()
            && label.rect().right() <= tooltip.right()
    }));
    h.key(Key::Escape);
    h.settle();
    assert!(h.all(Role::Tooltip).is_empty());
    h.move_to((work_badge.x, work_badge.y));
    h.settle();
    h.move_to(target);
    h.advance(std::time::Duration::from_secs(1));
    h.settle();
    h.only(Role::Tooltip);
    h.click_at(target);
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().key(), Some(1));
    h.secondary_click_at(target);
    h.settle();
    h.get(Role::MenuItem, zh::ADD_STAR);
}

#[test]
fn inbox_context_menu_hover_highlight_tracks_pointer_immediately() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("work@example.org");
    account.id = "work".into();
    account.paused = true;
    account.primary = true;
    account.save(&db, None).unwrap();
    db.0.execute_batch(
        "INSERT INTO folders VALUES('work','INBOX',1);
         INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
         VALUES (1,'work','INBOX',1,1,200,'林','lin@example.org','第一封','',1,0,0);",
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let setup = Setup::new()
        .size(1280, 800)
        .motion(true)
        .fonts(options().fonts)
        .theme(Palette::theme(false));
    let mut h = Harness::with(
        setup,
        Posta {
            inbox: Some(live.inbox().unwrap()),
            live: Some(live),
            ..Posta::default()
        },
    );
    h.ctx.set_locale(cpui::Locale::zh_cn());
    h.ctx
        .set_themes(Palette::theme(false), Palette::theme(true));
    h.settle();

    let row = h.get(Role::Label, "第一封").rect();
    h.secondary_click_at((row.x + 20.0, row.y + row.h / 2.0));
    h.settle();

    let first = h.get(Role::MenuItem, crate::i18n::label!("reply")).rect();
    let lower = h.get(Role::MenuItem, crate::i18n::label!("archive")).rect();
    h.move_to((first.x + 20.0, first.y + first.h / 2.0));
    let at_first = h.snapshot().pixels.clone();
    let out = h.move_to((lower.x + 20.0, lower.y + lower.h / 2.0));
    let immediate = h.snapshot().pixels.clone();
    assert!(
        immediate != at_first,
        "hovering another menu item should move the highlight"
    );
    assert!(
        !out.repaint,
        "menu hover highlight should settle immediately without sliding"
    );
    h.settle();
    assert!(
        immediate == h.snapshot().pixels,
        "menu highlight should match settled pixels on the first frame"
    );
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
fn ac29_switch_language_theme_and_preserve_mail() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let mut h = window(1280);
    h.settle();
    capture(&h, "ac29-zh");
    let before = h.app.inbox.as_ref().unwrap().selected;
    h.click(Role::Button, "切换语言");
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("简体中文"));
    h.key(Key::End);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("English"));
    h.key(Key::Enter);
    h.settle();
    assert_eq!(h.app.settings.language, Language::English);
    assert!(
        !h.app.preferences.quick.active(),
        "menu still open after Enter"
    );
    assert_eq!(h.focused().unwrap().name(), Some("Switch language"));
    assert_eq!(h.app.inbox.as_ref().unwrap().selected, before);
    assert_eq!(crate::zh::subject(""), "(No subject)");
    assert_eq!(crate::zh::subject("无主题"), "无主题");
    assert_eq!(crate::zh::attachment_name("附件"), "附件");
    assert_eq!(crate::zh::attachment_name(""), "Attachment");
    let status = crate::components::tray::TrayStatus::default();
    assert_eq!(status.tooltip(), "Posta · 0 unread · 0 due");
    for (count, expected) in [
        (0, "0 new messages"),
        (1, "1 new message"),
        (2, "2 new messages"),
    ] {
        assert_eq!(
            cpui::i18n::Message::new("new-message-count")
                .arg("count", count)
                .to_string(),
            expected
        );
    }
    for language in [Language::Chinese, Language::English] {
        crate::i18n::init(language);
        for (header, original) in [
            ("", ""),
            ("Subject:\r\n", ""),
            ("Subject: 无主题\r\n", "无主题"),
            ("Subject: 设置\r\n", "设置"),
        ] {
            let raw = format!("From: sender@example.org\r\n{header}To: me@example.org\r\n\r\n归档");
            let mail = crate::mail::parse(raw.as_bytes()).unwrap();
            assert_eq!(mail.subject, original);
            for reply in [false, true] {
                let mut editor =
                    crate::components::editor::Editor::reply(&mail, None, reply, false);
                let prefix = if reply { "回复：" } else { "转发：" };
                let expected = format!("{prefix}{original}");
                assert_eq!(editor.subject, expected);
                editor.draft.content.account = "test".into();
                editor.from = "me@example.org".into();
                editor.to = "sender@example.org".into();
                let (_, wire) = editor.draft.prepare().unwrap();
                assert_eq!(crate::mail::parse(&wire).unwrap().subject, expected);
            }
        }
    }
    capture(&h, "ac29-en");
    h.click(Role::Button, "Switch theme");
    h.settle();
    h.key(Key::End);
    h.key(Key::Enter);
    h.settle();
    assert!(h.ctx.theme().is_dark());
    for width in [480, 759, 760, 1079, 1080, 1280] {
        h.resize(width, 600);
        h.settle();
        let theme = h.get(Role::Button, "Switch theme").rect();
        let language = h.get(Role::Button, "Switch language").rect();
        assert!(
            theme.right() <= language.x && language.right() <= h.ctx.maximize_button().unwrap().x
        );
        h.click(Role::Button, "Switch language");
        h.settle();
        let option = h.get(Role::MenuItemCheckBox, "English").rect();
        assert!(option.x >= 0. && option.right() <= width as f32 && option.bottom() <= 600.);
        if width == 480 {
            capture(&h, "ac29-en-narrow");
        }
        h.key(Key::Escape);
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some("Switch language"));
    }
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "简体中文");
    h.settle();
    assert_eq!(h.app.settings.language, Language::Chinese);
    assert_eq!(status.tooltip(), "Posta · 0 封未读 · 0 项到期");
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
fn ac29_wizard_and_settings_apply_only_the_selected_field() {
    use crate::settings::{Language, Mode, Settings};
    crate::i18n::init(Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(480);
    h.resize(480, 600);
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.save_settings = true;
    h.settle();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert_eq!(
        Settings::load_from(dir.path()).unwrap().language,
        Language::English
    );
    capture(&h, "ac29-wizard-en");
    h.click(Role::Button, "Switch theme");
    h.settle();
    h.click(Role::MenuItemCheckBox, "Dark");
    h.settle();
    assert_eq!(Settings::load_from(dir.path()).unwrap().mode, Mode::Dark);
    h.click(Role::Button, "IMAP / POP3");
    h.settle();
    h.click(Role::TextInput, "Email username");
    h.type_text("reader");
    h.click(Role::TextInput, "Email domain");
    h.type_text("example.org");
    h.settle();
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "简体中文");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, crate::i18n::label!("account-username"))
            .node
            .value(),
        Some("reader")
    );
    assert_eq!(
        h.get(Role::TextInput, crate::i18n::label!("account-domain"))
            .node
            .value(),
        Some("example.org")
    );
    h.app.live.as_mut().unwrap().wizard = None;
    h.app.preferences.enter(0);
    h.app.settings.compact = true;
    h.app.settings.zoom = 1;
    h.settle();
    h.click(Role::Button, "界面语言 · 简体中文");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert!(h.app.settings.compact);
    assert_eq!(h.app.settings.zoom, 1);
    let disk = Settings::load_from(dir.path()).unwrap();
    assert_eq!(disk.language, Language::English);
    assert!(!disk.compact);
    assert_eq!(disk.zoom, 0);
    capture(&h, "ac29-settings-en");
    h.click(Role::Button, "Theme · Dark");
    h.settle();
    h.click(Role::MenuItemCheckBox, "System default");
    h.settle();
    assert_eq!(Settings::load_from(dir.path()).unwrap().mode, Mode::System);
    h.click(Role::Button, "Save settings");
    h.settle();
    let saved = Settings::load_from(dir.path()).unwrap();
    assert_eq!(saved.zoom, 1);
    assert!(saved.compact);
    assert_eq!(saved.language, Language::English);
    assert_eq!(saved.mode, Mode::System);
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
fn ac29_expanded_editor_keeps_selection_and_menu_keys() {
    use crate::settings::Language;
    for width in [480, 1280] {
        crate::i18n::init(Language::Chinese);
        let mut h = window(width);
        h.resize(width, if width == 480 { 600 } else { 800 });
        h.settle();
        h.click(Role::Button, zh::NEW);
        h.settle();
        let editor = h.app.editor.as_mut().unwrap();
        editor.body = "abcde".into();
        editor.subject = "设置".into();
        editor.signature = "归档".into();
        editor.to = "mail@example.org".into();
        editor
            .draft
            .files
            .push(crate::mail::attachment::Attachment::new("附件", vec![42u8]));
        editor.selection = Some(1..4);
        editor.restore = true;
        h.settle();
        h.click(Role::Button, "切换语言");
        h.settle();
        h.click(Role::MenuItemCheckBox, "English");
        h.settle();
        h.click(Role::Button, "Switch theme");
        h.settle();
        h.key(Key::End);
        h.key(Key::Enter);
        h.settle();
        h.click(Role::Button, "Switch language");
        h.settle();
        capture(&h, &format!("ac29-compose-{width}"));
        h.key(Key::Escape);
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some("Switch language"));
        let editor = h.app.editor.as_ref().unwrap();
        assert!(!editor.collapsed);
        assert_eq!(editor.subject, "设置");
        assert_eq!(editor.to, "mail@example.org");
        assert_eq!(editor.signature, "归档");
        assert_eq!(&*editor.draft.files[0].data, &[42u8]);
        assert_eq!(editor.selection, Some(1..4));
        h.key(Key::Tab);
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some("Message body"));
        h.type_text("甲");
        assert_eq!(h.app.editor.as_ref().unwrap().body, "a甲e");
        h.click(Role::Button, "Minimize composer");
        h.settle();
        h.click(Role::Button, "Switch language");
        h.settle();
        h.click(Role::MenuItemCheckBox, "简体中文");
        h.settle();
        h.click(Role::Button, zh::RESUME);
        h.settle();
        h.type_text("乙");
        assert_eq!(h.app.editor.as_ref().unwrap().body, "a甲乙e");
        h.app.editor.as_mut().unwrap().request_discard();
        h.settle();
        assert!(h.get(Role::Button, "切换语言").node.is_disabled());
        h.key(Key::Escape);
        h.settle();
        assert!(!h.get(Role::Button, "切换语言").node.is_disabled());
        assert!(!h.app.editor.as_ref().unwrap().collapsed);
    }
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
fn ac29_title_bar_at_all_breakpoints_and_scales() {
    use crate::platform::{ContrastColors, VisualPreferences};
    use crate::settings::Language;
    use cpui::Color;
    for language in [Language::Chinese, Language::English] {
        crate::i18n::init(language);
        let english = language == Language::English;
        let (theme, lang) = if english {
            ("Switch theme", "Switch language")
        } else {
            ("切换主题", "切换语言")
        };
        for scale in [1., 1.25, 1.5, 2.] {
            let mut h = Harness::with(
                Setup::new()
                    .size(480, 600)
                    .scale(scale)
                    .fonts(options().fonts)
                    .theme(Palette::theme(false)),
                Posta {
                    inbox: Some(Inbox::sample()),
                    ..Posta::default()
                },
            );
            h.app.settings.language = language;
            let contrast = ContrastColors {
                background: Color::hex(0x000000),
                text: Color::hex(0xffffff),
                highlight: Color::hex(0x00ffff),
                highlighted_text: Color::hex(0x000000),
            };
            let (light, high) = Palette::themes(VisualPreferences {
                reduce_motion: true,
                contrast: Some(contrast),
            });
            for width in [480, 759, 760, 1079, 1080, 1280] {
                h.resize(width, 600);
                for style in [Palette::theme(false), Palette::theme(true), light, high] {
                    h.ctx.set_themes(style, style);
                    h.settle();
                    let search = h.get(Role::TextInput, crate::i18n::label!("search")).rect();
                    let sync = h.get(Role::Button, crate::i18n::label!("sync")).rect();
                    let a = h.get(Role::Button, theme).rect();
                    let b = h.get(Role::Button, lang).rect();
                    let max = h.ctx.maximize_button().unwrap();
                    let close = h.get(Role::Button, crate::i18n::label!("close")).rect();
                    assert!(search.w > 0. && search.right() < sync.x && sync.right() <= a.x);
                    assert!(a.w >= 28. && a.right() <= b.x && b.right() < max.x);
                    assert!(max.right() <= close.x && close.right() <= width as f32 + 1.);
                    let bar = crate::components::MailLayout::new(width as f32, false);
                    assert!(bar.drag_start() + bar.right_controls() + 30. <= width as f32);
                }
                h.click(Role::Button, theme);
                h.settle();
                let rect = h
                    .get(
                        Role::MenuItemCheckBox,
                        if english {
                            "System default"
                        } else {
                            "跟随系统"
                        },
                    )
                    .rect();
                assert!(rect.x >= 0. && rect.right() <= width as f32 + 1. && rect.bottom() < 600.);
                if width == 480 && scale == 2. && english {
                    capture(&h, "ac29-contrast");
                }
                h.key(Key::Escape);
                h.settle();
                assert_eq!(h.focused().unwrap().name(), Some(theme));
            }
        }
    }
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language. Run in an isolated test process."]
fn ac29_menu_navigation_and_preedit_preserve_search() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let mut h = window(1280);
    h.settle();
    h.click(Role::TextInput, zh::SEARCH);
    h.type_text("设置");
    h.settle();
    h.click(Role::Button, "切换主题");
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("跟随系统"));
    h.key(Key::Up);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("黑暗"));
    h.key(Key::Down);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("跟随系统"));
    h.key(Key::End);
    h.key(Key::Home);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("跟随系统"));
    h.key(Key::Tab);
    h.settle();
    assert!(!h.app.preferences.quick.active());
    assert_eq!(h.focused().unwrap().name(), Some("切换语言"));
    h.key(Key::Space);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("简体中文"));
    h.key(Key::Down);
    h.key(Key::Space);
    h.settle();
    assert_eq!(h.app.settings.language, Language::English);
    h.click(Role::TextInput, "Search mail");
    h.ctx.input.preedit = "gui".into();
    for key in [Key::Up, Key::Down, Key::Enter, Key::Escape] {
        h.ctx.input.preedit = "gui".into();
        h.ctx.input.push_key(key);
        h.frame();
        assert!(!h.app.preferences.quick.active());
        assert_eq!(h.app.inbox.as_ref().unwrap().query, "设置");
    }
    h.ctx.input.preedit.clear();
    h.click(Role::Button, "Switch language");
    h.settle();
    h.shortcut(Shortcut::new(Key::Tab).shift());
    h.settle();
    assert!(!h.app.preferences.quick.active());
    assert_eq!(h.focused().unwrap().name(), Some("Switch theme"));
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::Button, "Switch theme");
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "English").is_none());
    assert!(h.find(Role::MenuItemCheckBox, "Light").is_some());
    h.click(Role::Button, "Switch theme");
    h.settle();
    assert!(!h.app.preferences.quick.active());
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_filtered_reader_preserves_list_and_expanded_quote() {
    use crate::settings::Language;
    let paragraphs = (0..80)
        .map(|i| format!("<p>归档 · 段落 {i}</p>"))
        .collect::<String>();
    let raw = format!(
        "From: Lin <lin@example.org>\r\nSubject: 设置\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>原文</p><blockquote>{paragraphs}</blockquote>"
    );
    for width in [480, 1280] {
        crate::i18n::init(Language::Chinese);
        let mut h = window(width);
        h.resize(width, if width == 480 { 600 } else { 800 });
        let inbox = h.app.inbox.as_mut().unwrap();
        inbox.samples[0] = mail::parse(raw.as_bytes()).unwrap();
        inbox.filter = inbox::Filter::Unread;
        inbox.query = "设置".into();
        inbox.refresh();
        h.settle();
        h.scroll_at((330., 397.), 0., 728.);
        h.settle();
        let top = h.app.top;
        assert!(top.0 > 0);
        h.click_at((330., 397.));
        h.settle();
        let selected = h.app.inbox.as_ref().unwrap().selected.unwrap();
        h.click(Role::Button, zh::QUOTE);
        h.settle();
        h.scroll_at((width as f32 - 150., 425.), 0., 960.);
        h.settle();
        let paragraph = |h: &Harness<Posta>| {
            h.all(Role::Label)
                .into_iter()
                .find(|e| {
                    e.name().is_some_and(|s| s.starts_with("归档 · 段落 "))
                        && (250.0..430.0).contains(&e.rect().y)
                })
                .map(|e| e.name().unwrap().to_owned())
        };
        let visible = paragraph(&h).expect("reading quoted text");
        assert_ne!(visible, "归档 · 段落 0");
        h.click(Role::Button, zh::NEW);
        h.settle();
        let editor = h.app.editor.as_mut().unwrap();
        editor.body = "abcdef".into();
        editor.subject = "设置".into();
        editor.selection = Some(1..3);
        editor.restore = true;
        h.settle();
        h.click(Role::Button, "收起编辑器");
        h.settle();
        for (button, item) in [
            ("切换语言", "English"),
            ("Switch theme", "Dark"),
            ("Switch language", "简体中文"),
        ] {
            h.click(Role::Button, button);
            h.settle();
            h.click(Role::MenuItemCheckBox, item);
            h.settle();
            let inbox = h.app.inbox.as_ref().unwrap();
            assert_eq!(inbox.selected, Some(selected));
            assert_eq!(inbox.query, "设置");
            assert!(inbox.filter == inbox::Filter::Unread);
            assert_eq!(inbox.current().unwrap().subject, "设置");
            let rect = h.get(Role::Label, &visible).rect();
            assert!((140.0..520.0).contains(&rect.y), "{width} {item} {rect:?}");
            assert_eq!(h.app.top.0, top.0);
            assert!((h.app.top.1 - top.1).abs() < 1.);
        }
        h.click(Role::Button, zh::RESUME);
        h.settle();
        h.type_text("甲");
        assert_eq!(h.app.editor.as_ref().unwrap().body, "a甲def");
    }
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_switch_during_send_buffer_keeps_deadline_and_draft() {
    use crate::settings::Language;
    crate::i18n::init(Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("sender@example.org");
    account.can_send = true;
    account.undo = 60;
    account.save(&store, None).unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.compose(Editor::mailto(
        "to@example.org".into(),
        "设置".into(),
        "归档".into(),
    ));
    h.settle();
    h.click(Role::Button, zh::SEND);
    h.settle();
    let pending = store.holds().unwrap();
    assert_eq!(pending.len(), 1);
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert!(
        h.all(Role::Label)
            .iter()
            .any(|l| l.name().is_some_and(|s| s.starts_with("Sending in ")))
    );
    assert_eq!(store.holds().unwrap(), pending);
    h.click(Role::Button, "Undo send");
    h.settle();
    assert!(store.holds().unwrap().is_empty());
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.subject, "设置");
    assert_eq!(editor.body, "归档");
    h.app.editor.as_mut().unwrap().subject.clear();
    h.settle();
    h.click(Role::Button, "Send");
    h.settle();
    assert!(h.get(Role::Button, "Switch theme").node.is_disabled());
    assert!(h.get(Role::Button, "Switch language").node.is_disabled());
    assert!(store.holds().unwrap().is_empty());
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "Switch language");
    h.settle();
    h.get(Role::MenuItemCheckBox, "English");
    h.key(Key::Escape);
    h.settle();
    assert!(!h.app.editor.as_ref().unwrap().collapsed);
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_wizard_relocalizes_the_completed_connection_failure() {
    crate::i18n::init(crate::settings::Language::Chinese);
    use crate::{
        account::{
            Account,
            loopback::{probe_smtp, reject_uidl},
        },
        components::wizard::Wizard,
    };
    let dir = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let mut account = Account::preset("pop@example.org");
    account.pop = true;
    account.paused = true;
    account.save(&live.store, None).unwrap();
    let (incoming, receive) = reject_uidl();
    let (outgoing, send) = probe_smtp(true, "synthetic");
    account.incoming = incoming;
    account.outgoing = outgoing;
    live.wizard = Some(Wizard::new(Some(&account)));
    let mut h = window(480);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
    h.type_text("synthetic");
    h.click(Role::Button, "测试连接");
    wait_for_wizard_action(&mut h, zh::SWITCH_IMAP);
    receive.join().unwrap();
    send.join().unwrap();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    h.get(Role::Label, crate::i18n::label!("uidl-missing"));
    h.get(Role::Button, crate::i18n::label!("switch-imap"));
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "简体中文");
    h.settle();
    h.get(Role::Label, crate::i18n::label!("uidl-missing"));
    h.get(Role::Button, zh::SWITCH_IMAP);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_progress_and_errors_follow_language_without_restarting_sync() {
    crate::i18n::init(crate::settings::Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("reader@example.org");
    profile.label = "工作".into();
    profile.interval = u32::MAX;
    profile.save(&db, None).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    let worker = live.workers.get_mut(&profile.id).unwrap();
    worker.passwords = Some("test".into());
    worker.status = crate::i18n::Notice::Syncing;
    worker.last_success = Some("12-16 09:25".into());
    worker.progress = Some(crate::sync::SyncProgress {
        folder: "INBOX".into(),
        processed: 50,
        total: Some(120),
    });
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    assert!(h.find(Role::Label, "42%").is_none());
    let statuses = |h: &Harness<Posta>, label: &str| {
        h.all(Role::Label)
            .into_iter()
            .filter(|e| e.name() == Some(label))
            .count()
    };
    assert_eq!(statuses(&h, "正在同步…"), 1);
    h.click(Role::Button, "正在同步…");
    h.settle();
    h.get(Role::Label, "42%");
    h.click(Role::Button, crate::i18n::label!("close"));
    h.settle();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert!(h.find(Role::Label, "42%").is_none());
    assert_eq!(statuses(&h, "Syncing…"), 1);
    h.click(Role::Button, "Syncing…");
    h.settle();
    h.get(Role::Label, "42%");
    h.click(Role::Button, crate::i18n::label!("close"));
    h.settle();
    let worker = h
        .app
        .live
        .as_mut()
        .unwrap()
        .workers
        .get_mut(&profile.id)
        .unwrap();
    let progress = worker.progress.take().unwrap();
    assert_eq!((progress.processed, progress.total), (50, Some(120)));
    let reason = crate::outbox::Error::Auth;
    worker.status = crate::i18n::Notice::Error(reason);
    h.settle();
    let english = reason.message();
    assert_eq!(statuses(&h, english), 1);
    h.get(Role::Button, "1 account needs attention");
    // English attention summary must keep all right-side title-bar buttons in bounds even with a wide sidebar.
    for (width, nav) in [(1080, 290.0), (821, 216.0)] {
        h.resize(width, 800);
        h.app.nav = nav;
        h.settle();
        let search = h.get(Role::TextInput, "Search mail").rect();
        let summary = h.get(Role::Button, "1 account needs attention").rect();
        let refresh = h.get(Role::Button, crate::i18n::label!("refresh")).rect();
        let close = h.get(Role::Button, "Close").rect();
        assert!(
            search.w > 60.0 && search.right() < summary.x,
            "width={width} search={search:?} summary={summary:?}"
        );
        assert!(
            summary.right() <= refresh.x && close.right() <= width as f32 + 1.0,
            "width={width} summary={summary:?} refresh={refresh:?} close={close:?}"
        );
    }
    h.resize(1280, 800);
    h.app.nav = 216.0;
    h.settle();
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "简体中文");
    h.settle();
    assert_ne!(reason.message(), english);
    assert_eq!(statuses(&h, reason.message()), 1);
    h.get(Role::Button, "1 个账户异常");
    assert!(h.find(Role::Label, english).is_none());
    assert!(h.find(Role::Button, "1 account needs attention").is_none());
}

#[test]
fn ac29_persistent_save_failure_allows_a_second_exit() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = Posta {
        live: Some(live::Live::open(dir.path().to_owned()).unwrap()),
        save_settings: true,
        ..Posta::default()
    };
    std::fs::write(dir.path().join("config"), []).unwrap();
    assert!(!app.close_requested(Window::MAIN));
    assert!(app.close_requested(Window::MAIN));
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_save_error_restarts_with_last_successful_choice() {
    use crate::settings::{Language, Mode, Settings};
    crate::i18n::init(Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let mut h = window(480);
    h.app.live = Some(live::Live::open(root.to_owned()).unwrap());
    h.app.save_settings = true;
    h.settle();
    let config = root.join("config");
    let backup = root.join("backup");
    Settings::default().save(root).unwrap();
    std::fs::rename(&config, &backup).unwrap();
    std::fs::write(&config, []).unwrap();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    h.get(
        Role::Label,
        "Could not save settings. This change applies only to this session.",
    );
    assert_eq!(h.app.settings.language, Language::English);
    assert!(!h.app.close_requested(Window::MAIN));
    std::fs::remove_file(&config).unwrap();
    std::fs::rename(&backup, &config).unwrap();
    h.click(Role::Button, "Switch theme");
    h.settle();
    h.click(Role::MenuItemCheckBox, "Dark");
    h.settle();
    let disk = Settings::load_from(root).unwrap();
    assert_eq!(disk.language, Language::Chinese);
    assert_eq!(disk.mode, Mode::Dark);
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert_eq!(
        Settings::load_from(root).unwrap().language,
        Language::English
    );
    assert!(!h.app.preferences.quick.failed);
    assert!(h.app.close_requested(Window::MAIN));
    assert_eq!(
        Settings::load_from(root).unwrap().language,
        Language::English
    );
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_english_reply_keeps_preedit_keys_in_the_editor() {
    crate::i18n::init(crate::settings::Language::Chinese);
    let mut h = window(1280);
    h.settle();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    h.click(Role::Button, "Reply");
    h.settle();
    let before = h.app.editor.as_ref().unwrap().body.clone();
    let selected = h.app.inbox.as_ref().unwrap().selected;
    h.click(Role::MultilineTextInput, "Message body");
    h.compose("pin");
    for key in [Key::Up, Key::Down, Key::Enter, Key::Escape] {
        h.key(key);
        let editor = h.app.editor.as_ref().unwrap();
        assert_eq!(editor.body, before);
        assert!(!editor.collapsed);
        assert_eq!(h.app.inbox.as_ref().unwrap().selected, selected);
    }
    h.compose("");
    h.settle();
    h.type_text("拼");
    assert!(h.app.editor.as_ref().unwrap().body.contains('拼'));
    crate::i18n::init(crate::settings::Language::Chinese);
}

#[test]
#[ignore = "AC-29 changes process-wide CPUI language."]
fn ac29_theme_follows_system_only_in_automatic_mode() {
    use crate::settings::{Language, Mode};
    crate::i18n::init(Language::Chinese);
    let mut h = window(480);
    h.resize(480, 600);
    h.ctx.set_system_dark(false);
    h.settle();
    assert_eq!(h.app.settings.mode, Mode::System);
    assert!(!h.ctx.theme().is_dark());
    h.ctx.set_system_dark(true);
    h.settle();
    assert!(h.ctx.theme().is_dark());
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    for (item, mode) in [
        ("Light", Mode::Light),
        ("Dark", Mode::Dark),
        ("System default", Mode::System),
    ] {
        h.click(Role::Button, "Switch theme");
        h.settle();
        h.click(Role::MenuItemCheckBox, item);
        h.settle();
        for dark in [false, true, false] {
            h.ctx.set_system_dark(dark);
            h.settle();
            let expected = match mode {
                Mode::Light => false,
                Mode::Dark => true,
                Mode::System => dark,
            };
            assert_eq!(
                h.ctx.theme().is_dark(),
                expected,
                "{mode:?} system dark={dark}"
            );
            assert_eq!(h.app.settings.mode, mode);
            assert_eq!(h.app.settings.language, Language::English);
        }
    }
    crate::i18n::init(Language::Chinese);
}

#[test]
#[ignore = "AC-30 changes process-wide CPUI language. Run in an isolated test process."]
fn ac30_failed_font_save_keeps_the_previous_setting_until_retry() {
    use crate::settings::{FontChoice, Language, SavedSettings, Settings};

    for (language, save, error) in [
        (
            Language::English,
            "Save settings",
            "Could not read or save settings. Check access permissions and try again.",
        ),
        (
            Language::Chinese,
            "保存设置",
            "无法读取或保存设置。请检查访问权限后重试。",
        ),
    ] {
        crate::i18n::init(language);
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let mut h = window(1280);
        let mut live = live::Live::open(root.to_owned()).unwrap();
        live.wizard = None;
        h.app.inbox = Some(live.inbox().unwrap());
        h.app.live = Some(live);
        h.app.save_settings = true;
        h.app.settings.language = language;
        h.app.saved = SavedSettings::new(&h.app.settings);
        h.app.settings.save(root).unwrap();
        h.app.preferences.enter(0);
        h.app.settings.font = FontChoice::System;
        h.settle();

        let config = root.join("config");
        let backup = root.join("backup");
        std::fs::rename(&config, &backup).unwrap();
        std::fs::write(&config, []).unwrap();
        h.click(Role::Button, save);
        h.settle();
        h.get(Role::Label, error);
        std::fs::remove_file(&config).unwrap();
        std::fs::rename(&backup, &config).unwrap();
        assert_eq!(
            Settings::load_from(root).unwrap().font,
            FontChoice::Recommended
        );

        h.app.preferences.enter(0);
        h.settle();
        h.click(Role::Button, save);
        h.settle();
        assert_eq!(Settings::load_from(root).unwrap().font, FontChoice::System);
    }
}

#[test]
fn ac30_keyboard_reaches_fonts_beyond_the_visible_rows() {
    use crate::{components::font_picker::FontPicker, fonts, settings::FontChoice};
    #[derive(Default)]
    struct Form {
        picker: FontPicker,
        font: FontChoice,
    }
    impl App for Form {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            self.picker.show(ui, &mut self.font);
        }
    }
    let list = (0..250).map(|i| format!("Family {i:03}")).collect();
    let mut form = Form::default();
    form.picker
        .set_test_state(fonts::ResolvedFonts::default(), Some(list));
    let mut h = Harness::with(Setup::new().size(480, 600).fonts(options().fonts), form);
    h.settle();
    h.click(Role::ComboBox, "字体");
    h.settle();
    for _ in 0..24 {
        h.key(Key::Down);
        h.settle();
    }
    assert_eq!(h.focused().unwrap().name(), Some("Family 021"));
    h.key(Key::Enter);
    h.settle();
    assert_eq!(h.app.font, FontChoice::Family("Family 021".into()));
    assert_eq!(h.focused().unwrap().name(), Some("字体"));
    h.key(Key::Down);
    h.settle();
    assert_eq!(h.app.font, FontChoice::Family("Family 022".into()));
}

#[test]
fn ac30_long_font_options_show_their_full_names_before_selection() {
    use crate::fonts::{Platform, filter_families, resolve_with};
    use crate::settings::FontChoice;

    let mut h = window(480);
    let dir = tempfile::tempdir().unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    live.wizard = None;
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    let first = format!("{} Regular", "LongFamilyName".repeat(6));
    let second = format!("{} Semibold", "LongFamilyName".repeat(6));
    let families = filter_families([first.as_str(), second.as_str(), "Segoe UI"]);
    let startup = resolve_with(&FontChoice::Recommended, &families, Platform::Windows);
    h.app
        .preferences
        .font
        .set_test_state(startup, Some(families));
    h.app.preferences.enter(0);
    h.settle();
    h.click(Role::ComboBox, "字体");
    h.settle();
    for name in [&first, &second] {
        h.hover(Role::ListBoxOption, name);
        h.advance(std::time::Duration::from_secs(1));
        h.settle();
        let tooltip = h.only(Role::Tooltip).rect();
        let full_name = h.get(Role::Label, name).rect();
        assert!(full_name.right() <= tooltip.right() && tooltip.right() <= 480.);
        assert!(full_name.h > 32., "the long family name should wrap");
        assert_eq!(h.app.settings.font, FontChoice::Recommended);
    }
    capture(&h, "font-options-480");
    h.click(Role::ListBoxOption, &second);
    h.settle();
    assert_eq!(
        h.get(Role::ComboBox, "字体").node.value(),
        Some(second.as_str())
    );
    assert_eq!(h.app.settings.font, FontChoice::Family(second));
}

#[test]
fn ac30_font_settings_selection_reset_focus_and_quick_save_isolation() {
    use crate::{
        fonts::{Platform, filter_families, resolve_with},
        settings::{FontChoice, Language, Mode, Settings},
    };
    crate::i18n::init(Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(1280);
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.save_settings = true;
    h.app.live.as_mut().unwrap().wizard = None;

    let long_family = "Super Extra Ultra Long Custom Family Name For Truncation Check 12345";
    let families = filter_families([
        "Noto Sans SC",
        "Segoe UI",
        "Microsoft YaHei UI",
        "SimSun",
        "Consolas",
        long_family,
    ]);
    let startup = resolve_with(&FontChoice::Recommended, &families, Platform::Windows);
    h.app
        .preferences
        .font
        .set_test_state(startup, Some(families));
    h.app.preferences.enter(0);
    h.settle();

    // Default state: Recommended selected, active preview shown, no reset button or pending line.
    let select = h.get(Role::ComboBox, "字体");
    assert_eq!(select.node.value(), Some("推荐字体（默认）"));
    assert!(
        h.find(Role::Label, "当前生效：Segoe UI · Noto Sans SC")
            .is_some()
    );
    assert!(h.find(Role::Button, "恢复默认").is_none());

    // Pressing Escape while the font dropdown is open closes only the dropdown, not Settings.
    h.click(Role::ComboBox, "字体");
    h.settle();
    assert!(h.find(Role::ListBoxOption, "SimSun").is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.preferences.open);
    assert!(h.find(Role::ListBoxOption, "SimSun").is_none());
    assert_eq!(h.focused().unwrap().name(), Some("字体"));

    // Select System native font: reset appears, pending next-launch notice appears, active stays.
    h.click(Role::ComboBox, "字体");
    h.settle();
    h.click(
        Role::ListBoxOption,
        "系统原生字体（Windows：Segoe UI · 微软雅黑）",
    );
    h.settle();
    assert_eq!(h.app.settings.font, FontChoice::System);
    assert!(h.find(Role::Button, "恢复默认").is_some());
    assert!(
        h.find(Role::Label, "当前生效：Segoe UI · Noto Sans SC")
            .is_some()
    );
    assert!(
        h.find(
            Role::Label,
            "下次启动将应用：系统原生字体（Windows：Segoe UI · 微软雅黑）"
        )
        .is_some()
    );

    // Quick-saving Theme before clicking "Save settings" must NOT prematurely write pending font.
    h.click(Role::Button, "主题 · 跟随系统");
    h.settle();
    h.click(Role::MenuItemCheckBox, "黑暗");
    h.settle();
    let disk = Settings::load_from(dir.path()).unwrap();
    assert_eq!(disk.mode, Mode::Dark);
    assert_eq!(disk.font, FontChoice::Recommended);
    assert_eq!(h.app.settings.font, FontChoice::System);

    // Long family name renders cleanly and exposes full value to accessibility.
    h.app.settings.font = FontChoice::Family(long_family.into());
    h.settle();
    assert_eq!(
        h.get(Role::ComboBox, "字体").node.value(),
        Some(long_family)
    );

    // Clicking "Reset to default" resets to Recommended, hides reset, shows feedback, and restores focus.
    h.click(Role::Button, "恢复默认");
    h.settle();
    assert_eq!(h.app.settings.font, FontChoice::Recommended);
    assert!(h.find(Role::Button, "恢复默认").is_none());
    assert!(h.find(Role::Label, "已恢复推荐字体").is_some());
    assert_eq!(h.focused().unwrap().name(), Some("字体"));

    // Select custom font and save via "Save settings".
    h.click(Role::ComboBox, "字体");
    h.settle();
    h.click(Role::ListBoxOption, "SimSun");
    h.settle();
    assert_eq!(h.app.settings.font, FontChoice::Family("SimSun".into()));
    assert!(h.find(Role::Label, "下次启动将应用：SimSun").is_some());

    h.click(Role::Button, "保存设置");
    h.settle();
    let saved = Settings::load_from(dir.path()).unwrap();
    assert_eq!(saved.font, FontChoice::Family("SimSun".into()));
    assert_eq!(saved.mode, Mode::Dark);
}

#[test]
fn ac30_unavailable_saved_font_stays_visible_and_preserved_across_unrelated_saves() {
    use crate::{
        fonts::{Platform, filter_families, resolve_with},
        settings::{FontChoice, Language, Settings},
    };
    crate::i18n::init(Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let initial = Settings {
        font: FontChoice::Family("MyDeletedFont".into()),
        ..Settings::default()
    };
    initial.save(dir.path()).unwrap();

    let mut h = window(1280);
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.settings = initial.clone();
    h.app.saved = crate::settings::SavedSettings::new(&initial);
    h.app.save_settings = true;
    h.app.live.as_mut().unwrap().wizard = None;

    let families = filter_families(["Noto Sans SC", "Segoe UI", "Microsoft YaHei UI", "SimSun"]);
    let startup = resolve_with(&initial.font, &families, Platform::Windows);
    assert_eq!(startup.unavailable.as_deref(), Some("MyDeletedFont"));
    assert_eq!(startup.active_summary(), "Segoe UI · Noto Sans SC");
    h.app
        .preferences
        .font
        .set_test_state(startup, Some(families));
    h.app.preferences.enter(0);
    h.settle();

    // Dropdown shows unavailable entry (never blank), notice and reset button are visible.
    assert_eq!(
        h.get(Role::ComboBox, "字体").node.value(),
        Some("MyDeletedFont（不可用）")
    );
    assert!(h.find(Role::Button, "恢复默认").is_some());
    assert!(
        h.find(
            Role::Label,
            "已保存字体“MyDeletedFont”当前不可用，已回落至推荐字体规则。可重新选择、恢复默认，或在重新安装该字体后重启。"
        )
        .is_some()
    );

    // Changing only zoom and saving preserves the saved unavailable family on disk.
    h.app.settings.zoom = 2;
    h.settle();
    h.click(Role::Button, "保存设置");
    h.settle();
    let after_zoom = Settings::load_from(dir.path()).unwrap();
    assert_eq!(after_zoom.zoom, 2);
    assert_eq!(after_zoom.font, FontChoice::Family("MyDeletedFont".into()));

    // Reopening and clicking "Reset to default" + Save replaces it with Recommended.
    h.app.preferences.enter(0);
    h.settle();
    h.click(Role::Button, "恢复默认");
    h.settle();
    assert!(
        h.find(Role::Label, "下次启动将应用：推荐字体（默认）")
            .is_some()
    );
    h.click(Role::Button, "保存设置");
    h.settle();
    assert_eq!(
        Settings::load_from(dir.path()).unwrap().font,
        FontChoice::Recommended
    );
}

#[test]
fn ac30_font_picker_async_loading_responsive_widths_contrast_and_mixed_rendering() {
    use crate::{
        fonts::{Platform, filter_families, resolve_current, resolve_with},
        settings::{FontChoice, Language, Settings},
    };
    crate::i18n::init(Language::Chinese);

    // 1. Background loading state does not block UI, refreshes once families arrive,
    // and never triggers Preferences maintenance completion (cleaning_account / live.reload).
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(480);
    h.resize(480, 600);
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.live.as_mut().unwrap().wizard = None;
    let (tx, rx) = std::sync::mpsc::channel();
    let max_family = "LongCustomFontFamilyName".repeat(5); // 120 chars
    let startup_list = filter_families([
        "Segoe UI",
        "Microsoft YaHei UI",
        "SimSun",
        max_family.as_str(),
    ]);
    let startup = resolve_with(
        &FontChoice::Family(max_family.clone()),
        &startup_list,
        Platform::Windows,
    );
    h.app.settings.font = FontChoice::Family(max_family.clone());
    h.app.preferences.font.set_test_loading(startup, rx);
    h.app.preferences.cleaning_account = Some("acc-1".into());
    h.app.preferences.enter(0);
    h.settle();
    assert!(h.find(Role::Label, "正在读取系统已安装字体…").is_some());

    tx.send(startup_list).unwrap();
    assert!(!h.app.preferences.update());
    assert_eq!(h.app.preferences.cleaning_account.as_deref(), Some("acc-1"));
    h.settle();
    assert!(h.find(Role::Label, "正在读取系统已安装字体…").is_none());
    h.app.preferences.cleaning_account = None;

    // 2. Narrow (480), threshold (560), medium (760), wide (1280) widths with a 120-char active
    // custom font: select, reset button, and active preview text all stay within window bounds,
    // and Tab order stays "Font select -> Reset to default" at both narrow and wide widths.
    let active_label = format!("当前生效：{max_family}");
    for (width, height) in [(480, 600), (560, 640), (760, 720), (1280, 800)] {
        h.resize(width, height);
        h.settle();
        let select = h.get(Role::ComboBox, "字体").rect();
        assert!(select.w > 80. && select.right() <= width as f32 + 1.0);
        let reset = h.get(Role::Button, "恢复默认").rect();
        assert!(reset.right() <= width as f32 + 1.0);
        let active = h.get(Role::Label, &active_label).rect();
        assert!(active.right() <= width as f32 + 1.0);
        if width < 560 {
            assert!(select.y < reset.y);
        }
    }
    for (width, height) in [(480, 600), (1280, 800)] {
        h.resize(width, height);
        h.settle();
        h.click(Role::ComboBox, "字体");
        h.settle();
        h.key(Key::Escape);
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some("字体"));
        h.key(Key::Tab);
        h.settle();
        assert_eq!(h.focused().unwrap().name(), Some("恢复默认"));
    }
    let (hc_light, hc_dark) = Palette::themes(platform::VisualPreferences {
        reduce_motion: true,
        contrast: Some(platform::ContrastColors {
            background: cpui::Color::hex(0x000000),
            text: cpui::Color::hex(0xffffff),
            highlight: cpui::Color::hex(0x1aebff),
            highlighted_text: cpui::Color::hex(0x000000),
        }),
    });
    h.ctx.set_themes(hc_light, hc_dark);
    h.settle();
    assert!(h.find(Role::ComboBox, "字体").is_some());

    // 3. Real Windows font assembly via Settings::window + mixed CJK / Latin / Emoji / Mono mail.
    let installed = crate::fonts::installed_families();
    assert!(crate::fonts::find_exact(installed, "Segoe UI").is_some());
    assert!(crate::fonts::find_exact(installed, "Consolas").is_some());
    let body_text = "早上好，林夏 · Good morning 1234567890 😀🎉 𠀀";
    let raw_mail = concat!(
        "From: \"林夏\" <lin@example.com>\r\n",
        "To: me@example.com\r\n",
        "Subject: =?UTF-8?B?5a2X5L2T5rWL6K+V?=\r\n",
        "Content-Type: text/html; charset=utf-8\r\n",
        "\r\n",
        "<html><head><link rel=\"stylesheet\" href=\"https://fonts.example.invalid/css2?family=Inter\"></head>",
        "<body style=\"font-family:'EvilRemoteFont',serif\">",
        "<p>早上好，林夏 · Good morning 1234567890 😀🎉 𠀀</p>",
        "</body></html>"
    )
    .as_bytes();
    let raw_text = String::from_utf8_lossy(raw_mail);
    for (choice, scale) in [
        (FontChoice::Recommended, 1.0_f32),
        (FontChoice::System, 1.5),
        (FontChoice::Family("SimSun".into()), 2.0),
    ] {
        let resolved = resolve_current(&choice);
        let opts = Settings {
            font: choice.clone(),
            ..Settings::default()
        }
        .window(options());
        assert_eq!(opts.fonts, resolved.font_set());
        assert_eq!(opts.fonts.cjk_language.as_deref(), Some("zh-CN"));

        let mut reader = Harness::with(
            Setup::new()
                .size(1080, 720)
                .scale(scale)
                .fonts(opts.fonts)
                .theme(Palette::theme(false)),
            Posta {
                inbox: Some(Inbox::sample()),
                local: Some(LocalMail::file(mail::parse(raw_mail).unwrap())),
                reading: true,
                ..Posta::default()
            },
        );
        reader.ctx.set_locale(cpui::Locale::zh_cn());
        reader.settle();
        let body = reader.get(Role::Label, body_text).rect();
        assert!(body.w > 0.0 && body.h > 0.0);
        assert!(reader.find(Role::Label, raw_text.as_ref()).is_none());
        // Switch to raw source view (monospaced) via the real More menu and verify rendered content.
        reader.click(Role::Button, crate::i18n::label!("more"));
        reader.settle();
        reader.click(Role::MenuItem, crate::i18n::label!("raw"));
        reader.settle();
        assert!(reader.find(Role::Label, body_text).is_none());
        let raw = reader.get(Role::Label, raw_text.as_ref()).rect();
        assert!(raw.w > 0.0 && raw.h > 0.0);
    }
}

#[test]
#[ignore = "AC-30 changes process-wide CPUI language. Run in an isolated test process."]
fn ac30_font_settings_english_ui() {
    use crate::{
        fonts::{Platform, filter_families, resolve_with},
        settings::{FontChoice, Language},
    };
    crate::i18n::init(Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(1280);
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.app.live.as_mut().unwrap().wizard = None;

    let families = filter_families(["Noto Sans SC", "Segoe UI", "Microsoft YaHei UI", "SimSun"]);
    let startup = resolve_with(
        &FontChoice::Family("GhostFont".into()),
        &families,
        Platform::Windows,
    );
    h.app.settings.font = FontChoice::Family("GhostFont".into());
    h.app
        .preferences
        .font
        .set_test_state(startup, Some(families));
    h.app.preferences.enter(0);
    h.settle();
    assert_eq!(
        h.get(Role::ComboBox, "字体").node.value(),
        Some("GhostFont（不可用）")
    );
    h.click(Role::Button, "界面语言 · 简体中文");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();

    assert_eq!(
        h.get(Role::ComboBox, "Font").node.value(),
        Some("GhostFont (Unavailable)")
    );
    assert!(h.find(Role::Button, "Reset to default").is_some());
    assert!(h.find(Role::Label, "Font preview").is_some());
    assert!(
        h.find(Role::Label, "Active now: Segoe UI · Noto Sans SC")
            .is_some()
    );
    assert!(
        h.find(
            Role::Label,
            "Saved font “GhostFont” is unavailable; using the recommended fallback. Choose another font, reset to default, or reinstall it and restart."
        )
        .is_some()
    );

    h.click(Role::Button, "Reset to default");
    h.settle();
    assert!(
        h.find(Role::Label, "Restored the recommended font")
            .is_some()
    );
    assert!(
        h.find(Role::Label, "Next launch will use: Recommended (default)")
            .is_some()
    );
    assert_eq!(h.focused().unwrap().name(), Some("Font"));

    h.click(Role::Button, "Language · English");
    h.settle();
    h.click(Role::MenuItemCheckBox, "简体中文");
    h.settle();
    assert_eq!(
        h.get(Role::ComboBox, "字体").node.value(),
        Some("推荐字体（默认）")
    );
    h.get(Role::Label, "已恢复推荐字体");
    h.get(Role::Label, "下次启动将应用：推荐字体（默认）");
    h.get(Role::Label, "当前生效：Segoe UI · Noto Sans SC");
    h.click(Role::Button, "界面语言 · 简体中文");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    h.get(Role::Label, "Restored the recommended font");

    // Verify 480 width in English has no clipping/overflow and no raw Fluent IDs.
    h.resize(480, 600);
    h.settle();
    let select = h.get(Role::ComboBox, "Font").rect();
    assert!(select.w > 80. && select.right() <= 481.0);
    for raw_id in [
        "settings-font",
        "font-recommended",
        "font-system-native",
        "font-reset",
        "font-policy",
        "font-preview",
        "font-active-current",
        "font-pending-next-launch",
        "font-unavailable-option",
        "font-unavailable-notice",
        "font-loading",
        "font-restored",
    ] {
        assert!(
            h.find(Role::Label, raw_id).is_none(),
            "raw id leaked: {raw_id}"
        );
    }
    crate::i18n::init(Language::Chinese);
}

#[test]
fn ac31_account_changes_and_onboarding_commit_together() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let store = crate::outbox::Store::open(root).unwrap();
    let mut profile = crate::account::Account::preset("reader@example.org");
    assert!(!store.onboarding_complete().unwrap());
    profile.save(&store, None).unwrap();
    assert!(store.onboarding_complete().unwrap());

    // A profile saved before onboarding was recorded must survive a failed removal. Such a
    // mailbox carries no schema version either, which is what makes `open` create the table.
    store
        .0
        .execute_batch("DROP TABLE onboarding; PRAGMA user_version=0;")
        .unwrap();
    drop(store);
    let mut live = live::Live::open(root.to_owned()).unwrap();
    assert!(live.wizard.is_none());
    assert!(!live.store.onboarding_complete().unwrap());
    let usage = live.store.usage(&profile.id).unwrap();
    live.store
        .0
        .execute_batch(
            "CREATE TRIGGER fail_onboarding BEFORE INSERT ON onboarding
         BEGIN SELECT RAISE(ABORT, 'write failed'); END;",
        )
        .unwrap();
    assert!(live.store.remove_account(&profile, &usage).is_err());
    assert_eq!(crate::account::Account::load(&live.store).unwrap().len(), 1);
    live.store
        .0
        .execute_batch("DROP TRIGGER fail_onboarding")
        .unwrap();
    live.store.remove_account(&profile, &usage).unwrap();
    drop(live);
    let reopened = live::Live::open(root.to_owned()).unwrap();
    assert!(reopened.accounts.is_empty());
    assert!(reopened.wizard.is_none());
}

#[test]
fn a_local_change_shows_in_the_next_frame_without_indexing_the_mailbox() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("reader@example.org");
    profile.save(&store, None).unwrap();
    store
        .0
        .execute_batch(&format!(
            "INSERT INTO folders VALUES('{id}','INBOX',1);
            INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
            VALUES('{id}','INBOX',1,1,100,'林夏','a@example.org','第一封','',1,0,0),
                   ('{id}','INBOX',1,2,90,'林夏','a@example.org','第二封','',1,0,0);",
            id = profile.id
        ))
        .unwrap();
    drop(store);
    let mut h = window(1280);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    let row = |h: &Harness<Posta>, key: i64| {
        let inbox = h.app.inbox.as_ref().unwrap();
        let id = inbox
            .headers
            .iter()
            .position(|head| inbox.records[head.sample].key == key)
            .unwrap();
        (inbox.headers[id].starred, inbox.headers[id].unread)
    };
    let keys = |h: &Harness<Posta>| {
        let inbox = h.app.inbox.as_ref().unwrap();
        inbox
            .headers
            .iter()
            .map(|head| inbox.records[head.sample].key)
            .collect::<Vec<_>>()
    };
    assert_eq!((row(&h, 1), row(&h, 2)), ((false, true), (false, true)));
    assert_eq!(h.app.inbox.as_ref().unwrap().unread, [2]);
    for (change, after, unread) in [
        (crate::organize::Change::Star(true), (true, true), vec![2]),
        (crate::organize::Change::Read(true), (true, false), vec![1]),
    ] {
        let live = h.app.live.as_mut().unwrap();
        live.store.change(1, change).unwrap();
        live.touch([1]);
        h.frame();
        assert_eq!(row(&h, 1), after);
        assert_eq!(h.app.inbox.as_ref().unwrap().unread, unread);
    }
    // Nothing asked for a snapshot: the mailbox was not indexed again.
    assert!(!h.app.live.as_ref().unwrap().reading());

    // Let a snapshot finish reading the old state, but leave its result in the channel.
    let (tx, ready) = mpsc::channel();
    h.app.live.as_mut().unwrap().snapshot = true;
    h.app
        .poll_inbox(cpui::Waker::new(move || tx.send(()).unwrap()));
    ready.recv_timeout(Duration::from_secs(5)).unwrap();
    let live = h.app.live.as_mut().unwrap();
    live.store
        .change(2, crate::organize::Change::Read(true))
        .unwrap();
    live.touch([2]);
    h.frame();
    assert_eq!(row(&h, 2), (false, false));
    assert_eq!(h.app.inbox.as_ref().unwrap().unread, [0]);
    acceptance::snapshot(&mut h);
    assert_eq!(h.app.inbox.as_ref().unwrap().unread, [0]);

    // A record the mailbox no longer holds cannot be reread: the list needs a snapshot.
    let live = h.app.live.as_mut().unwrap();
    live.store
        .0
        .execute("DELETE FROM messages WHERE key=1", [])
        .unwrap();
    live.touch([1]);
    h.frame();
    assert!(h.app.live.as_ref().unwrap().reading());
    acceptance::snapshot(&mut h);
    h.settle();
    assert_eq!(keys(&h), [2]);
}

#[test]
fn a_long_mail_lays_out_only_the_paragraphs_near_view() {
    use base64::Engine as _;

    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("reader@example.org");
    profile.save(&store, None).unwrap();
    store
        .0
        .execute("INSERT INTO folders VALUES(?1,'INBOX',1)", [&profile.id])
        .unwrap();
    let pair = |i: usize| {
        format!(
            "<p>段落 {i} 这是一段用于测量的正文。</p><p><a href=\"https://example.org/{i}\">链接 {i}</a></p>"
        )
    };
    // The last twenty pairs are in a quote, closed until the reader opens it.
    let html = (0..100).map(pair).collect::<String>()
        + &format!(
            "<blockquote>{}</blockquote>",
            (100..120).map(pair).collect::<String>()
        );
    let mail = format!(
        "From: Lin <lin@example.org>\r\nTo: me@example.org\r\nSubject: 长邮件\r\nMIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
        base64::engine::general_purpose::STANDARD.encode(html.as_bytes())
    );
    store
        .0
        .execute(
            "INSERT INTO messages(account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment,body)
             VALUES(?1,'INBOX',1,1,100,'林夏','lin@example.org','长邮件','摘要',1,0,0,?2)",
            rusqlite::params![profile.id, mail.as_bytes()],
        )
        .unwrap();
    drop(store);
    let mut h = window(1280);
    h.app.setup(Some(dir.path().to_owned()));
    h.app.jump = Some(0);
    acceptance::wait_until(&mut h, |app| {
        app.live.as_ref().is_some_and(|live| {
            !live.reading_body() && live.loaded == Some(1) && live.body.is_some()
        })
    });
    h.settle();
    h.frame();
    h.frame();
    // Scrolls down until what is named is in view, as a reader does.
    let reach = |h: &mut Harness<Posta>, role: Role, name: &str| {
        for _ in 0..40 {
            if h.find(role, name)
                .is_some_and(|e| e.rect().y >= 0. && e.rect().bottom() <= 800.)
            {
                return;
            }
            h.scroll_at((800., 460.), 0., 600.);
            h.settle();
        }
        panic!("{name} never came into view");
    };
    // Far from view a paragraph leaves the room it takes, and is not laid out.
    assert!(h.find(Role::Link, "链接 0").is_some());
    assert!(h.find(Role::Link, "链接 99").is_none());
    reach(&mut h, Role::Link, "链接 99");
    assert!(h.find(Role::Link, "链接 0").is_none());
    // The paragraphs of a closed quote were never laid out, and have no height to stand in
    // at: opened, each is laid out where it comes into view.
    reach(&mut h, Role::Button, zh::QUOTE);
    h.click(Role::Button, zh::QUOTE);
    h.settle();
    reach(&mut h, Role::Link, "链接 119");
    assert!(h.find(Role::Link, "链接 0").is_none());
}

#[test]
fn ac31_failed_startup_retries_the_same_profile_without_completing_setup() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    store
        .0
        .execute("INSERT INTO profiles VALUES('broken','{}')", [])
        .unwrap();
    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    assert!(h.find(Role::Label, "无法读取账户").is_some());
    assert!(h.app.live.is_none());
    store.0.execute("DELETE FROM profiles", []).unwrap();
    h.click(Role::Button, "重试");
    acceptance::snapshot(&mut h);
    h.settle();
    assert!(h.app.live.as_ref().unwrap().wizard.is_some());
    assert!(!store.onboarding_complete().unwrap());
}

#[test]
fn ac31_welcome_checks_addresses_and_skip_is_independent_of_validation() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::CHOOSE_DOMAIN));
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "继续");
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::ACCOUNT_USERNAME));
    h.click(Role::Button, zh::CHOOSE_DOMAIN);
    h.settle();
    h.click(Role::MenuItem, "qq.com");
    h.settle();
    h.click(Role::TextInput, zh::ACCOUNT_USERNAME);
    h.ctx.input.text.push_str("Reader@iCloud.com");
    h.shortcut(Shortcut::command('v'));
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("icloud.com")
    );
    h.key(Key::Enter);
    h.settle();
    assert!(h.find(Role::Label, "连接iCloud").is_some());
    assert!(h.find(Role::Button, "跳过").is_none());
    h.click(Role::Button, "上一步");
    h.settle();
    h.click(Role::TextInput, zh::ACCOUNT_DOMAIN);
    h.shortcut(Shortcut::command('a'));
    h.type_text("bad domain");
    h.click(Role::Button, "继续");
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some(zh::ACCOUNT_DOMAIN));
    h.click(Role::Button, "跳过");
    h.settle();
    let live = h.app.live.as_ref().unwrap();
    assert!(live.accounts.is_empty() && live.workers.is_empty() && live.entries.is_empty());
    assert!(live.wizard.is_none() && live.store.onboarding_complete().unwrap());
    assert!(
        live::Live::open(dir.path().to_owned())
            .unwrap()
            .wizard
            .is_none()
    );
}

#[test]
#[ignore = "AC-31 changes process-wide CPUI language. Run in an isolated test process."]
fn ac31_skip_failure_and_retry_are_independent_of_settings() {
    crate::i18n::init(crate::settings::Language::Chinese);
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(1280);
    h.app.setup(Some(dir.path().to_owned()));
    h.app.save_settings = true;
    h.settle();
    h.app
        .live
        .as_ref()
        .unwrap()
        .store
        .0
        .execute_batch("PRAGMA query_only=ON")
        .unwrap();
    h.click(Role::Button, "跳过");
    h.settle();
    assert!(
        h.find(Role::Label, "本次已跳过，重启后仍会显示欢迎页")
            .is_some()
    );
    let config = dir.path().join("config");
    std::fs::write(&config, []).unwrap();
    h.click(Role::Button, "切换语言");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert!(h.app.preferences.quick.failed);
    std::fs::remove_file(&config).unwrap();
    assert!(h.get(Role::Button, "Sync").node.is_disabled());
    assert!(h.get(Role::Button, "Compose").node.is_disabled());
    assert!(
        live::Live::open(dir.path().to_owned())
            .unwrap()
            .wizard
            .is_some()
    );
    h.app
        .live
        .as_ref()
        .unwrap()
        .store
        .0
        .execute_batch("PRAGMA query_only=OFF")
        .unwrap();
    h.click(Role::Button, "Retry");
    h.settle();
    assert!(h.find(Role::Button, "Retry").is_none());
    assert!(
        live::Live::open(dir.path().to_owned())
            .unwrap()
            .wizard
            .is_none()
    );
    assert!(h.app.preferences.quick.failed);
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "English");
    h.settle();
    assert!(!h.app.preferences.quick.failed);
    assert_eq!(
        crate::settings::Settings::load_from(dir.path())
            .unwrap()
            .language,
        crate::settings::Language::English
    );
    assert!(h.app.message.is_none());
    capture(&h, "ac31-inbox-en");
    h.resize(480, 600);
    h.settle();
    capture(&h, "ac31-inbox-en-narrow");
    h.click(Role::Button, "Switch language");
    h.settle();
    h.click(Role::MenuItemCheckBox, "简体中文");
    h.settle();
    assert!(h.find(Role::Label, "尚未添加邮箱").is_some());
}

#[test]
fn ac31_empty_inbox_guards_actions_and_restores_add_account_focus() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    h.resize(480, 600);
    h.settle();
    capture(&h, "ac31-welcome");
    h.click(Role::Button, "跳过");
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    assert!(h.get(Role::TextInput, "搜索邮件").node.is_disabled());
    capture(&h, "ac31-inbox");
    for key in ['n', 'r', 'l', 'f', 'e', 'k'] {
        h.shortcut(Shortcut::command(key));
        h.settle();
    }
    for key in [Key::F5, Key::F8, Key::Escape] {
        h.key(key);
        h.settle();
    }
    assert!(h.app.editor.is_none() && !h.app.focus_search);
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    h.click(Role::Button, "添加邮箱");
    h.settle();
    assert!(h.find(Role::Button, "跳过").is_none());
    h.click(Role::Button, "取消");
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    h.click(Role::Button, "展开导航");
    h.settle();
    h.click(Role::Button, "设置");
    h.settle();
    h.click(Role::Button, "账户管理");
    h.settle();
    assert!(h.find(Role::Label, "尚未添加邮箱").is_some());
    h.click(Role::Button, "添加邮箱");
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Label, "全部收件箱").is_some());
    for width in [759, 760, 1079, 1080, 1280] {
        h.resize(width, 800);
        h.settle();
        assert_eq!(h.find(Role::Button, "展开导航").is_some(), width < 1080);
        assert_eq!(h.find(Role::Button, "同步").is_some(), width >= 760);
    }
    h.click(Role::Button, "收起导航");
    h.settle();
    h.click(Role::Button, "展开导航");
    h.settle();
    assert!(h.find(Role::Button, "收起导航").is_some());
    capture(&h, "ac31-inbox-wide");
    let sidebar_add = h
        .all(Role::Button)
        .into_iter()
        .find(|button| button.name() == Some("添加邮箱") && button.rect().x < h.app.nav)
        .unwrap();
    h.click_at(sidebar_add.center());
    h.settle();
    assert!(h.find(Role::Button, "取消").is_some());
    h.key(Key::Escape);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    assert_eq!(h.focused().unwrap().rect(), sidebar_add.rect());
    h.resize(480, 600);
    h.settle();
    h.click(Role::Button, "展开导航");
    h.settle();
    h.key(Key::Escape);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("展开导航"));
    h.click(Role::Button, "展开导航");
    h.settle();
    let drawer_add = h
        .all(Role::Button)
        .into_iter()
        .find(|button| button.name() == Some("添加邮箱") && button.rect().x < 60.)
        .unwrap();
    h.click_at(drawer_add.center());
    h.settle();
    assert!(h.find(Role::Button, "取消").is_some());
    h.key(Key::Escape);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
}

#[test]
fn ac31_local_eml_keeps_wizard_input_and_disables_sending() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    type_welcome_email(&mut h, "Reader", "icloud.com");
    h.app.load("assets/mail/ride.eml".into());
    acceptance::wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    capture(&h, "ac31-local");
    for label in ["回复", "转发"] {
        assert!(h.get(Role::Button, label).node.is_disabled());
    }
    for key in ['n', 'r', 'l', 'k'] {
        h.shortcut(Shortcut::command(key));
        h.settle();
        assert!(h.app.editor.is_none() && h.app.local.is_some());
    }
    h.click(Role::Button, "更多");
    h.settle();
    assert!(h.get(Role::MenuItem, "全部回复").node.is_disabled());
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.local.is_some() && h.find(Role::MenuItem, "全部回复").is_none());
    h.shortcut(Shortcut::command('f'));
    h.settle();
    assert!(h.find(Role::TextInput, zh::FIND).is_some());
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.local.is_some());
    assert!(h.find(Role::TextInput, zh::FIND).is_none());
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.local.is_none());
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_USERNAME).node.value(),
        Some("Reader")
    );
    assert!(h.find(Role::Button, "跳过").is_some());
    assert!(
        !h.app
            .live
            .as_ref()
            .unwrap()
            .store
            .onboarding_complete()
            .unwrap()
    );
    h.app.load(dir.path().join("missing.eml"));
    acceptance::wait_until(&mut h, |app| app.loading.is_none());
    h.settle();
    assert!(h.find(Role::Label, zh::READ_FAILED).is_some());
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_DOMAIN).node.value(),
        Some("icloud.com")
    );
}

fn pending_mailto(app: &Posta) -> Option<&platform::Mailto> {
    app.live.as_ref()?.wizard.as_ref()?.pending_mailto.as_ref()
}

fn sample_link() -> platform::Mailto {
    platform::Mailto {
        to: "user@example.org".into(),
        cc: "copy@example.org".into(),
        bcc: "hidden@example.org".into(),
        subject: "Appointment".into(),
        body: "Hello".into(),
    }
}

#[test]
fn opening_defers_mail_actions_until_the_selected_sender_is_available() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut work = crate::account::Account::preset("work@example.org");
    work.primary = true;
    let mut home = crate::account::Account::preset("home@example.org");
    home.signature = "生活签名".into();
    for profile in [&mut work, &mut home] {
        profile.paused = true;
        profile.can_send = true;
        profile.save(&db, None).unwrap();
    }
    for event in [Activation::Compose(sample_link()), Activation::NewMessage] {
        let mut h = window(480);
        h.app.inbox = None;
        h.app.open(Some(dir.path().to_owned()));
        let mailto = matches!(event, Activation::Compose(_));
        cpui::doctest::update(|app| {
            h.app
                .handle_activations(vec![Activation::Account(home.id.clone())], app);
            let queued = h.app.pending_activations.as_ptr();
            h.app.handle_activations(vec![], app);
            assert_eq!(queued, h.app.pending_activations.as_ptr());
            h.app.handle_activations(vec![event], app);
        });
        assert!(h.app.editor.is_none());
        acceptance::snapshot(&mut h);
        cpui::doctest::update(|app| h.app.handle_activations(vec![Activation::Inbox], app));
        assert!(matches!(
            h.app.inbox.as_ref().unwrap().folder,
            inbox::Folder::Inbox
        ));
        let editor = h.app.editor.as_ref().unwrap();
        assert_eq!(editor.draft.content.account, home.id);
        assert_eq!(editor.from, home.email);
        assert_eq!(editor.signature, home.signature);
        assert_eq!(editor.to, if mailto { "user@example.org" } else { "" });
        assert!(h.app.pending_activations.is_empty());
    }
}

#[test]
fn failed_opening_keeps_only_the_mailto_for_retry() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    store
        .0
        .execute("INSERT INTO profiles VALUES('broken','{}')", [])
        .unwrap();
    let mut h = window(480);
    h.app.inbox = None;
    h.app.open(Some(dir.path().to_owned()));
    cpui::doctest::update(|app| {
        h.app.handle_activations(
            vec![
                Activation::NewMessage,
                Activation::Compose(sample_link()),
                Activation::Open("assets/mail/ride.eml".into()),
            ],
            app,
        );
        assert!(h.app.loading.is_some());
    });
    acceptance::snapshot(&mut h);
    cpui::doctest::update(|app| h.app.handle_activations(vec![], app));
    assert!(h.app.startup_failure.is_some());
    assert!(h.app.pending_activations.is_empty());
    assert_eq!(h.app.mailto_prompt, Some(sample_link()));
    assert!(h.app.editor.is_none());
    store.0.execute("DELETE FROM profiles", []).unwrap();
    h.click(Role::Button, "重试");
    assert!(h.app.editor.is_none());
    acceptance::snapshot(&mut h);
    h.settle();
    assert!(h.find(Role::Button, "添加邮箱").is_some());
    assert_eq!(h.app.mailto_prompt, Some(sample_link()));
    assert!(h.app.editor.is_none());
}

#[test]
fn ac31_link_can_be_dismissed_skipped_cancelled_or_abandoned_on_exit() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    type_welcome_email(&mut h, "Reader", "icloud.com");
    h.app.open_link(sample_link());
    h.settle();
    capture(&h, "ac31-mailto");
    assert!(
        h.find(
            Role::Label,
            "添加可发信的邮箱后，将为你填入邮件链接中的内容。"
        )
        .is_some()
    );
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.mailto_prompt.is_none() && pending_mailto(&h.app).is_none());
    h.app.open_link(sample_link());
    h.settle();
    h.click(Role::Button, "添加邮箱");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, zh::ACCOUNT_USERNAME).node.value(),
        Some("Reader")
    );
    assert!(pending_mailto(&h.app).is_some());
    h.click(Role::Button, "跳过");
    h.settle();
    assert!(pending_mailto(&h.app).is_none() && h.app.editor.is_none());
    for quit in [false, true] {
        h.app.open_link(sample_link());
        h.settle();
        h.click(Role::Button, "添加邮箱");
        h.settle();
        assert!(pending_mailto(&h.app).is_some());
        if quit {
            assert!(h.app.close_requested(Window::MAIN));
        } else {
            h.click(Role::Button, "取消");
            h.settle();
        }
        assert!(pending_mailto(&h.app).is_none() && h.app.editor.is_none());
    }
}

#[test]
fn ac31_mailto_only_prefills_once_after_sending_is_configured() {
    use crate::account::{
        Account,
        loopback::{probe_smtp, serve_pop},
    };
    use crate::components::wizard::Wizard;

    for can_send in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let mut h = window(480);
        h.app.setup(Some(dir.path().to_owned()));
        let mut account = Account::preset("mail@example.org");
        account.pop = true;
        account.paused = true;
        let (incoming, receive) = serve_pop(4, 3);
        let (outgoing, send) = probe_smtp(can_send, "synthetic");
        account.incoming = incoming;
        account.outgoing = outgoing;
        h.app.live.as_mut().unwrap().wizard = Some(Wizard::new(Some(&account)));
        h.settle();
        h.click(Role::PasswordInput, zh::INCOMING_PASSWORD);
        h.type_text("synthetic");
        h.app.open_link(sample_link());
        h.settle();
        h.click(Role::Button, "添加邮箱");
        h.settle();
        h.click(Role::Button, "测试连接");
        let save = if can_send {
            "保存并同步"
        } else {
            "仅保存收信"
        };
        wait_for_wizard_action(&mut h, save);
        receive.join().unwrap();
        send.join().unwrap();
        h.click(Role::Button, save);
        h.settle();
        let live = h.app.live.as_ref().unwrap();
        assert_eq!(live.accounts.len(), 1);
        assert!(live.store.onboarding_complete().unwrap());
        assert_eq!(live.store.pending_letters().unwrap(), 0);
        assert!(pending_mailto(&h.app).is_none());
        if can_send {
            let editor = h.app.editor.as_ref().unwrap();
            let link = sample_link();
            assert_eq!(editor.to, link.to);
            assert_eq!(editor.cc, link.cc);
            assert_eq!(editor.bcc, link.bcc);
            assert_eq!(editor.subject, link.subject);
            assert_eq!(editor.body, link.body);
            assert!(editor.draft.files.is_empty());
            assert_eq!(editor.draft.content.account, account.id);
            h.app.editor = None;
            h.settle();
        } else {
            assert!(
                h.find(Role::Label, "请补全发信配置后重新打开邮件链接。")
                    .is_some()
            );
            h.click(Role::Button, "补全发信配置");
            h.settle();
            assert!(h.find(Role::PasswordInput, zh::INCOMING_PASSWORD).is_some());
        }
        assert!(h.app.editor.is_none());
    }
}

#[test]
fn ac31_cancel_add_returns_to_settings_and_removing_last_account_opens_empty_inbox() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("reader@example.org");
    account.label = "订阅".into();
    account.paused = true;
    account.save(&db, None).unwrap();
    let mut h = window(1280);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    assert!(h.find(Role::Label, "尚未添加邮箱").is_none());
    h.app.load("assets/mail/ride.eml".into());
    acceptance::wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    h.click(Role::Button, "添加邮箱");
    h.settle();
    assert!(h.find(Role::Button, "取消").is_some());
    h.click(Role::Button, "取消");
    h.settle();
    assert!(h.find(Role::Label, "周六的骑行路线").is_some());
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    h.click(Role::Button, zh::BACK);
    h.settle();
    h.click(Role::Button, zh::SETTINGS);
    h.settle();
    h.click(Role::Link, zh::ACCOUNT_SETTINGS);
    h.settle();
    h.click(Role::Button, "添加邮箱");
    h.settle();
    assert!(h.find(Role::Button, "跳过").is_none());
    h.key(Key::Escape);
    h.settle();
    assert!(h.app.preferences.open);
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    for action in [zh::CANCEL, zh::REMOVE_ACCOUNT] {
        h.click(Role::Button, "移除账户订阅");
        h.settle();
        h.click(Role::Button, action);
        h.settle();
    }
    assert!(h.find(Role::Label, "尚未添加邮箱").is_some());
    assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
    assert!(h.app.live.as_ref().unwrap().workers.is_empty());
    assert!(h.app.close_requested(Window::MAIN));
    drop(h);
    let mut restarted = window(480);
    restarted.app.setup(Some(dir.path().to_owned()));
    restarted.settle();
    assert!(restarted.find(Role::Label, "尚未添加邮箱").is_some());
}

#[test]
fn ac31_removing_an_account_discards_its_wizard_behind_local_mail() {
    for keep_another in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::outbox::Store::open(dir.path()).unwrap();
        let mut account = crate::account::Account::preset("reader@example.org");
        account.label = "订阅".into();
        account.paused = true;
        account.save(&db, None).unwrap();
        if keep_another {
            let mut other = crate::account::Account::preset("other@example.org");
            other.paused = true;
            other.save(&db, None).unwrap();
        }
        let mut h = window(1280);
        h.app.setup(Some(dir.path().to_owned()));
        h.settle();
        let open_accounts = |h: &mut Harness<Posta>| {
            h.click(Role::Button, zh::SETTINGS);
            h.settle();
            h.click(Role::Link, zh::ACCOUNT_SETTINGS);
            h.settle();
        };
        open_accounts(&mut h);
        h.click(Role::Button, "编辑账户订阅");
        h.settle();
        assert!(h.find(Role::PasswordInput, zh::INCOMING_PASSWORD).is_some());

        h.app.load("assets/mail/ride.eml".into());
        acceptance::wait_until(&mut h, |app| app.local.is_some());
        h.settle();
        open_accounts(&mut h);
        let remove = |h: &mut Harness<Posta>| {
            h.click(Role::Button, "移除账户订阅");
            h.settle();
            h.click(Role::Button, zh::REMOVE_ACCOUNT);
            h.settle();
        };
        db.0.execute_batch(
            "CREATE TRIGGER fail_removal BEFORE DELETE ON profiles
             BEGIN SELECT RAISE(ABORT, 'write failed'); END;",
        )
        .unwrap();
        remove(&mut h);
        assert!(h.app.preferences.open);
        assert!(h.app.live.as_ref().unwrap().wizard.is_some());
        db.0.execute_batch("DROP TRIGGER fail_removal").unwrap();

        remove(&mut h);
        let remaining = crate::account::Account::load(&db).unwrap();
        assert!(remaining.iter().all(|saved| saved.id != account.id));
        assert!(h.find(Role::PasswordInput, zh::INCOMING_PASSWORD).is_none());
        if keep_another {
            assert_eq!(remaining.len(), 1);
            assert!(h.find(Role::Button, "账户设置").is_some());
        } else {
            assert!(remaining.is_empty());
            assert!(h.find(Role::Label, "尚未添加邮箱").is_some());
            assert_eq!(h.focused().unwrap().name(), Some("添加邮箱"));
        }
    }
}

#[test]
fn ac31_replacing_the_wizard_from_settings_discards_the_previous_mailto() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(1280);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    type_welcome_email(&mut h, "Reader", "icloud.com");
    h.app.open_link(sample_link());
    h.settle();
    h.click(Role::Button, "添加邮箱");
    h.settle();
    assert!(pending_mailto(&h.app).is_some());

    h.app.load("assets/mail/ride.eml".into());
    acceptance::wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    h.click(Role::Button, zh::SETTINGS);
    h.settle();
    h.click(Role::Link, zh::ACCOUNT_SETTINGS);
    h.settle();
    h.click(Role::Button, "添加邮箱");
    h.settle();
    assert!(h.find(Role::Button, "取消").is_some());
    assert!(pending_mailto(&h.app).is_none());
}

#[test]
fn ac31_retrying_startup_keeps_an_open_eml_above_the_first_run_wizard() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    store
        .0
        .execute("INSERT INTO profiles VALUES('broken','{}')", [])
        .unwrap();
    let mut h = window(480);
    h.app.setup(Some(dir.path().to_owned()));
    h.app.load("assets/mail/ride.eml".into());
    acceptance::wait_until(&mut h, |app| app.local.is_some());
    h.settle();
    assert!(h.find(Role::Label, "无法读取账户").is_some());

    store.0.execute("DELETE FROM profiles", []).unwrap();
    h.click(Role::Button, "重试");
    acceptance::snapshot(&mut h);
    h.settle();
    assert!(h.find(Role::Label, "周六的骑行路线").is_some());
    assert!(h.get(Role::Button, "回复").node.is_disabled());
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::Button, "跳过").is_some());
    assert!(!store.onboarding_complete().unwrap());
}

#[test]
fn refresh_tooltip_background_covers_full_label() {
    let dir = tempfile::tempdir().unwrap();
    let store = crate::outbox::Store::open(dir.path()).unwrap();
    let mut account = crate::account::Account::preset("work@example.org");
    account.paused = true;
    account.save(&store, None).unwrap();
    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    live.wizard = None;
    let mut h = window(1216);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();

    struct Measure {
        text: String,
        width: f32,
    }
    impl cpui::App for Measure {
        fn ui(&mut self, ui: &mut Ui<'_>) {
            let font = cpui::Font::ui(ui.theme().font_size_sm);
            self.width = ui.font_system().measure(font, &self.text);
        }
    }
    let label = crate::i18n::label!("refresh").to_owned();
    let mut measure = Harness::with(
        Setup::new()
            .size(100, 100)
            .fonts(options().fonts)
            .theme(Palette::theme(false)),
        Measure {
            text: label.clone(),
            width: 0.0,
        },
    );
    measure.frame();

    h.hover(Role::Button, &label);
    h.advance(std::time::Duration::from_secs(1));
    let tooltip = h.only(Role::Tooltip).rect();
    let text = h.get(Role::Label, &label).rect();
    assert!(
        text.w >= measure.app.width.ceil(),
        "tooltip label should keep its full measured width: {} < {}",
        text.w,
        measure.app.width
    );
    assert!(
        text.right() <= tooltip.right() - 8.0 + 0.5,
        "tooltip background should cover the full label: {text:?} in {tooltip:?}"
    );
    assert!(tooltip.right() <= 1216.0);
}

#[test]
fn compose_footer_uses_single_inset_and_collapsed_bar_matches_header() {
    let mut h = window(1280);
    h.click(Role::Button, zh::NEW);
    h.settle();
    let send = h.get(Role::Button, zh::SEND).rect();
    let body = h.get(Role::MultilineTextInput, zh::BODY).rect();
    assert!(
        (send.x - body.x).abs() <= 2.0,
        "footer send button should align with the 16px content inset: send={send:?}, body={body:?}"
    );
    assert!(
        (800.0 - 16.0 - send.bottom() - 9.0).abs() <= 2.5,
        "footer should have 9px bottom padding inside the panel: {send:?}"
    );
    h.click(Role::Button, zh::MINIMIZE);
    h.settle();
    let resume = h.get(Role::Button, zh::RESUME).rect();
    assert!(
        resume.y >= 800.0 - 46.0 && resume.bottom() <= 800.0,
        "collapsed draft bar should fit flush in 46px at the bottom: {resume:?}"
    );
    let top_gap = resume.y - (800.0 - 46.0);
    let bottom_gap = 800.0 - resume.bottom();
    assert!(
        (top_gap - bottom_gap).abs() <= 1.0,
        "collapsed draft controls should sit centered in the 46px bar: top={top_gap}, bottom={bottom_gap}"
    );
}

#[test]
fn hidden_html_is_excluded_from_copy_and_quoted_plain_text() {
    let mut h = html_reader(
        r#"<p style="display:none; visibility:visible">preview</p>
        <p style="visibility:hidden; display:block">hidden</p>
        <p>正文</p>"#,
    );
    h.click(Role::Button, zh::MORE);
    h.settle();
    let copied = h.click(Role::MenuItem, zh::COPY);
    assert_eq!(copied.clipboard.as_deref(), Some("正文"));
    let mail = &h.app.local.as_ref().unwrap().letter;
    assert_eq!(mail.html_text, "正文");
    for reply in [true, false] {
        let editor = crate::components::editor::Editor::reply(mail, None, reply, false);
        assert_eq!(editor.draft.content.body, "\n\n> 正文");
    }
}

#[test]
fn styled_html_email_renders_cards_pre_and_clickable_cta_in_both_themes() {
    let raw = concat!(
        "Subject: Styled Notice\r\n",
        "Content-Type: text/html; charset=utf-8\r\n\r\n",
        "<style>",
        ".card{background-color:#eef4ff;border:1px solid #c6dafc;border-radius:8px;padding:12px}",
        ".btn{background-color:#0066cc;color:#ffffff}",
        "</style>",
        "<p class=\"card\">部署已完成，分支 <code>main</code> 已更新。</p>",
        "<pre>cargo test\n  ok</pre>",
        "<hr>",
        "<p class=\"card\"><a class=\"btn\" href=\"https://example.org/release\">查看详情</a></p>"
    );
    for dark in [false, true] {
        let mut h = Harness::with(
            Setup::new()
                .size(640, 720)
                .fonts(options().fonts)
                .theme(Palette::theme(dark)),
            Posta {
                inbox: Some(Inbox::sample()),
                local: Some(LocalMail::file(mail::parse(raw.as_bytes()).unwrap())),
                reading: true,
                ..Posta::default()
            },
        );
        h.settle();
        capture(
            &h,
            if dark {
                "mail-styled-dark"
            } else {
                "mail-styled-light"
            },
        );
        h.click(Role::Link, "查看详情");
        h.settle();
        assert!(h.find(Role::Label, "https://example.org/release").is_some());
    }
}

#[test]
fn auth_failure_offers_credential_update_entry_in_sidebar_and_sync_dialog() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("alpha@example.org");
    profile.label = "工作".into();
    profile.interval = u32::MAX;
    profile.can_send = true;
    profile.save(&db, None).unwrap();

    let mut live = live::Live::open(dir.path().to_owned()).unwrap();
    {
        let worker = live.workers.get_mut(&profile.id).unwrap();
        worker.passwords = Some("test".into());
        worker.status = crate::i18n::Notice::Error(crate::outbox::Error::Network);
    }
    let mut h = window(1280);
    h.app.inbox = Some(live.inbox().unwrap());
    h.app.live = Some(live);
    h.settle();
    // Transient network errors should not show the credential update button.
    assert!(h.find(Role::Button, "更新授权码").is_none());

    // An authentication failure surfaces a direct entry in both the sidebar and sync dialog.
    {
        let worker = h
            .app
            .live
            .as_mut()
            .unwrap()
            .workers
            .get_mut(&profile.id)
            .unwrap();
        worker.last_success = Some("12-16 09:25".into());
        worker.status = crate::i18n::Notice::Error(crate::outbox::Error::Auth);
    }
    h.settle();
    let last_sync = crate::i18n::message("last-sync")
        .arg("last", "12-16 09:25")
        .to_string();
    assert!(h.find(Role::Label, &last_sync).is_none());
    assert!(h.find(Role::Button, "更新授权码").is_some());

    // Entry from the title-bar "sync status" dialog closes the dialog and opens the wizard.
    h.click(Role::Button, "1 个账户异常");
    h.settle();
    assert!(h.find(Role::Label, &last_sync).is_some());
    h.click(Role::Button, "更新授权码");
    h.settle();
    assert!(h.find(Role::Label, &last_sync).is_none());
    assert!(
        h.app
            .live
            .as_ref()
            .unwrap()
            .wizard
            .as_ref()
            .is_some_and(|w| w.edits_account(&profile.id))
    );
    assert!(h.find(Role::PasswordInput, zh::INCOMING_PASSWORD).is_some());

    // Closing the wizard returns to the mailbox with the sync dialog closed,
    // and the sidebar entry also opens the wizard.
    h.click(Role::Button, zh::CANCEL);
    h.settle();
    assert!(h.app.live.as_ref().unwrap().wizard.is_none());
    assert!(h.find(Role::Label, &last_sync).is_none());
    h.click(Role::Button, "更新授权码");
    h.settle();
    assert!(
        h.app
            .live
            .as_ref()
            .unwrap()
            .wizard
            .as_ref()
            .is_some_and(|w| w.edits_account(&profile.id))
    );
}

#[test]
fn manual_wizard_security_toggle_keeps_custom_port() {
    let dir = tempfile::tempdir().unwrap();
    let mut h = window(1280);
    h.app.setup(Some(dir.path().to_owned()));
    h.settle();
    h.click(Role::Button, zh::MANUAL_PROTOCOLS);
    h.settle();

    // Enter a custom SMTP port before choosing STARTTLS.
    h.click(Role::TextInput, "发信 · SMTP · 端口");
    h.shortcut(Shortcut::command('a'));
    h.type_text("2525");
    h.settle();
    h.click(Role::ComboBox, "发信 · SMTP · 加密方式");
    h.settle();
    h.click(Role::ListBoxOption, "强制 STARTTLS");
    h.settle();
    assert_eq!(
        h.get(Role::TextInput, "发信 · SMTP · 端口").node.value(),
        Some("2525")
    );
}

#[test]
fn list_header_density_icon_and_sort_menu_reflect_state() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("work@example.org");
    profile.id = "work".into();
    profile.label = "工作".into();
    profile.paused = true;
    profile.save(&db, None).unwrap();
    db.0.execute_batch(
        "
        INSERT INTO folders VALUES('work','INBOX',1);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES (1,'work','INBOX',1,1,130,'甲','a@example.org','最新普通邮件','正文预览一',1,0,0),
               (2,'work','INBOX',1,2,120,'乙','b@example.org','已加星标邮件','正文预览二',0,1,0),
               (3,'work','INBOX',1,3,110,'丙','c@example.org','高优先级邮件','正文预览三',0,0,0);
        INSERT INTO priorities(message,value) VALUES(3,1);
        ",
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    h.settle();

    let rect_pixels = |h: &Harness<Posta>, rect: cpui::Rect| {
        let frame = h.snapshot();
        let x0 = rect.x.floor().max(0.) as usize;
        let y0 = rect.y.floor().max(0.) as usize;
        let x1 = (rect.right().ceil() as usize).min(frame.width as usize);
        let y1 = (rect.bottom().ceil() as usize).min(frame.height as usize);
        let mut pixels = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1 {
            for x in x0..x1 {
                pixels.push(frame.pixels[y * frame.width as usize + x] & 0xffffff);
            }
        }
        pixels
    };

    // Header icon buttons share identical height and vertical alignment.
    let sort_rect = h.get(Role::Button, "排序方式 · 时间倒序").rect();
    let folder_rect = h.get(Role::Button, "文件夹操作").rect();
    let more_rect = h.get(Role::Button, "列表操作").rect();
    let density_rect = h
        .get(Role::Button, "列表密度：舒适 · 3 行（切换为紧凑）")
        .rect();
    for other in [folder_rect, more_rect, density_rect] {
        assert!(
            (sort_rect.y - other.y).abs() < 1.0 && (sort_rect.h - other.h).abs() < 1.0,
            "list header icon buttons should align: {sort_rect:?} vs {other:?}"
        );
    }

    // List density icon and label update when toggling between comfortable and compact modes.
    let comfortable_pixels = rect_pixels(&h, density_rect);
    assert!(!h.app.settings.compact);
    h.click(Role::Button, "列表密度：舒适 · 3 行（切换为紧凑）");
    h.settle();
    assert!(h.app.settings.compact);
    assert!(
        h.find(Role::Button, "列表密度：舒适 · 3 行（切换为紧凑）")
            .is_none()
    );
    let compact_rect = h
        .get(Role::Button, "列表密度：紧凑 · 2 行（切换为舒适）")
        .rect();
    let compact_pixels = rect_pixels(&h, compact_rect);
    assert_ne!(
        comfortable_pixels, compact_pixels,
        "density toggle icon should visually change between comfortable and compact"
    );
    h.click(Role::Button, "列表密度：紧凑 · 2 行（切换为舒适）");
    h.settle();
    assert!(!h.app.settings.compact);
    assert!(
        h.find(Role::Button, "列表密度：舒适 · 3 行（切换为紧凑）")
            .is_some()
    );

    // Sort dropdown lists all three modes with descriptions and checked state, exposes aria
    // expanded/collapsed state, and keeps Esc/Tab/keyboard/out-of-range behavior intact.
    assert_eq!(
        h.get(Role::Button, "排序方式 · 时间倒序")
            .node
            .description(),
        Some("已收起，当前选项为时间倒序")
    );
    let default_sort_pixels = rect_pixels(&h, sort_rect);
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    assert_eq!(
        h.get(Role::Button, "排序方式 · 时间倒序")
            .node
            .description(),
        Some("已展开，当前选项为时间倒序")
    );
    let newest = h.get(Role::MenuItemCheckBox, "时间倒序");
    let starred = h.get(Role::MenuItemCheckBox, "星标优先");
    let priority = h.get(Role::MenuItemCheckBox, "优先级从高到低");
    assert_eq!(newest.node.description(), Some("按收取时间从新到旧排列"));
    assert_eq!(
        starred.node.description(),
        Some("已加星标置顶，组内按时间倒序")
    );
    assert_eq!(
        priority.node.description(),
        Some("按高、普通、低分组，组内按时间倒序")
    );
    assert_eq!(newest.node.toggled(), Some(cpui::accesskit::Toggled::True));
    assert_eq!(
        starred.node.toggled(),
        Some(cpui::accesskit::Toggled::False)
    );
    assert_eq!(
        priority.node.toggled(),
        Some(cpui::accesskit::Toggled::False)
    );

    // Esc closes only the sort menu without resetting 3-pane reading or stealing focus to the list.
    h.app.reading = true;
    h.app.reader.set_plain(true);
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "时间倒序").is_none());
    assert!(h.app.reading);
    assert!(h.app.focus_row.is_none());
    assert_eq!(h.focused().unwrap().name(), Some("排序方式 · 时间倒序"));

    // A focused sort menu owns the keyboard even with a scrollable message behind it.
    let raw = format!(
        "From: Alice <alice@example.org>\r\nSubject: Agenda\r\n\r\n{}",
        "Meeting notes\r\n".repeat(100)
    );
    h.app.local = Some(LocalMail::file(crate::mail::parse(raw.as_bytes()).unwrap()));
    h.settle();
    let header = h.get(Role::Button, zh::DETAILS).rect();
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "时间倒序").is_some());
    h.key(Key::PageDown);
    h.settle();
    assert_eq!(h.get(Role::Button, zh::DETAILS).rect(), header);
    for shortcut in [
        Shortcut::command('r'),
        Shortcut::command('r').shift(),
        Shortcut::command('l'),
    ] {
        h.shortcut(shortcut);
        h.settle();
        assert!(h.app.editor.is_none());
        assert_eq!(h.focused().unwrap().name(), Some("时间倒序"));
    }
    h.key(Key::Escape);
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "时间倒序").is_none());
    assert!(h.app.local.is_some());
    assert_eq!(h.focused().unwrap().name(), Some("排序方式 · 时间倒序"));
    h.key(Key::PageDown);
    h.settle();
    assert!(h.get(Role::Button, zh::DETAILS).rect().y < header.y);
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    h.key(Key::PageUp);
    h.settle();
    assert!(h.get(Role::Button, zh::DETAILS).rect().y < header.y);
    h.key(Key::Escape);
    h.settle();
    h.app.local = None;
    h.app.reading = false;
    h.settle();

    // Tab closes the sort menu and moves focus to the next header button.
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    h.key(Key::Tab);
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "星标优先").is_none());
    assert_eq!(h.focused().unwrap().name(), Some("文件夹操作"));

    // Keyboard open + End + Enter switches sort mode and returns focus to the trigger.
    h.shortcut(Shortcut::new(Key::Tab).shift());
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("排序方式 · 时间倒序"));
    h.key(Key::Enter);
    h.settle();
    h.key(Key::End);
    h.settle();
    assert_eq!(h.focused().unwrap().name(), Some("优先级从高到低"));
    h.key(Key::Enter);
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "优先级从高到低").is_none());
    assert_eq!(h.app.inbox.as_ref().unwrap().library.criteria.sort, 2);
    assert_eq!(h.app.inbox.as_ref().unwrap().row_key(0), Some(3));
    assert_eq!(
        h.focused().unwrap().name(),
        Some("排序方式 · 优先级从高到低")
    );

    h.click(Role::Button, "排序方式 · 优先级从高到低");
    h.settle();
    h.click(Role::MenuItemCheckBox, "星标优先");
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "星标优先").is_none());
    assert_eq!(h.app.inbox.as_ref().unwrap().library.criteria.sort, 1);
    assert_eq!(h.app.inbox.as_ref().unwrap().row_key(0), Some(2));
    assert_eq!(h.focused().unwrap().name(), Some("排序方式 · 星标优先"));
    let starred_sort_rect = h.get(Role::Button, "排序方式 · 星标优先").rect();
    // Move pointer away from the trigger so hover fill does not mask the icon accent check.
    h.move_to((10., 10.));
    h.settle();
    let starred_sort_pixels = rect_pixels(&h, starred_sort_rect);
    assert_ne!(
        default_sort_pixels, starred_sort_pixels,
        "non-default sort should highlight the sort icon"
    );

    // Selecting highest priority updates ordering, label, and closes cleanly even at narrow width.
    h.resize(480, 600);
    h.settle();
    h.click(Role::Button, "排序方式 · 星标优先");
    h.settle();
    let narrow_option = h.get(Role::MenuItemCheckBox, "优先级从高到低").rect();
    assert!(
        narrow_option.x >= 0. && narrow_option.right() <= 480. && narrow_option.bottom() <= 600.,
        "sort dropdown should fit within 480px viewport: {narrow_option:?}"
    );
    h.click(Role::MenuItemCheckBox, "优先级从高到低");
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "优先级从高到低").is_none());
    assert_eq!(h.app.inbox.as_ref().unwrap().library.criteria.sort, 2);
    assert_eq!(h.app.inbox.as_ref().unwrap().row_key(0), Some(3));
    assert!(h.find(Role::Button, "排序方式 · 优先级从高到低").is_some());

    // Re-selecting the active mode still closes the menu and returns focus to the button.
    h.click(Role::Button, "排序方式 · 优先级从高到低");
    h.settle();
    h.click(Role::MenuItemCheckBox, "优先级从高到低");
    h.settle();
    assert!(h.find(Role::MenuItemCheckBox, "优先级从高到低").is_none());
    assert_eq!(
        h.focused().unwrap().name(),
        Some("排序方式 · 优先级从高到低")
    );

    // Out-of-range sort values fall back to newest-first like Inbox::refresh and repair on click.
    h.app.inbox.as_mut().unwrap().library.criteria.sort = 99;
    h.app.inbox.as_mut().unwrap().refresh();
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().row_key(0), Some(1));
    assert!(h.find(Role::Button, "排序方式 · 时间倒序").is_some());
    h.click(Role::Button, "排序方式 · 时间倒序");
    h.settle();
    h.click(Role::MenuItemCheckBox, "时间倒序");
    h.settle();
    assert_eq!(h.app.inbox.as_ref().unwrap().library.criteria.sort, 0);
    assert_eq!(db.view_sort("inbox").unwrap(), 0);
}

#[test]
fn search_bar_embeds_shortcut_hint_and_advanced_button() {
    let dir = tempfile::tempdir().unwrap();
    let db = crate::outbox::Store::open(dir.path()).unwrap();
    let mut profile = crate::account::Account::preset("work@example.org");
    profile.id = "work".into();
    profile.label = "工作".into();
    profile.paused = true;
    profile.save(&db, None).unwrap();
    db.0.execute_batch(
        "
        INSERT INTO folders VALUES('work','INBOX',1);
        INSERT INTO messages(key,account,folder,validity,uid,stamp,sender,address,subject,preview,unread,starred,attachment)
        VALUES (1,'work','INBOX',1,1,130,'甲','a@example.org','测试邮件','正文预览',1,0,0);
        ",
    )
    .unwrap();
    let live = live::Live::open(dir.path().to_owned()).unwrap();
    let inbox = live.inbox().unwrap();
    let mut h = window(1280);
    h.app.inbox = Some(inbox);
    h.app.live = Some(live);
    h.settle();

    let input = h.get(Role::TextInput, zh::SEARCH).rect();
    let hint = h.get(Role::Label, "Ctrl K").rect();
    let advanced = h.get(Role::Button, "高级搜索").rect();
    // Shortcut hint and compact 24px advanced-search button sit inline inside the 32px search bar.
    assert!(input.right() <= hint.x && hint.right() < advanced.x);
    assert!((advanced.w - 24.).abs() <= 0.5 && (advanced.h - 24.).abs() <= 0.5);
    let bar_center = advanced.y + advanced.h / 2.;
    assert!((input.y + input.h / 2. - bar_center).abs() <= 1.5);
    assert!((hint.y + hint.h / 2. - bar_center).abs() <= 1.5);
    capture(&h, "search-bar-light");

    // Clicking the embedded Ctrl K hint focuses the search input and lights up the outer frame.
    h.click_at((hint.x + hint.w / 2., hint.y + hint.h / 2.));
    h.settle();
    assert!(h.app.search_editing);
    assert_eq!(h.focused().unwrap().name(), Some(zh::SEARCH));
    capture(&h, "search-bar-light-focused");

    // Typing hides Ctrl K while keeping the embedded advanced search button functional.
    h.type_text("测试");
    h.settle();
    assert!(h.find(Role::Label, "Ctrl K").is_none());
    capture(&h, "search-bar-light-query");
    h.click(Role::Button, "高级搜索");
    h.settle();
    assert!(h.find(Role::Dialog, "高级搜索").is_some());

    // Dark theme preview: clear search, move focus & pointer away for an unfocused dark baseline.
    h.key(Key::Escape);
    h.settle();
    h.click(Role::Button, "退出搜索");
    h.settle();
    let row = h.all(Role::ListBoxOption).into_iter().next().unwrap();
    h.click_at(row.center());
    h.move_to((10., 10.));
    h.ctx.set_system_dark(true);
    h.settle();
    assert!(!h.app.search_editing);
    capture(&h, "search-bar-dark");
    h.shortcut(Shortcut::command('k'));
    h.settle();
    assert!(h.app.search_editing);
    capture(&h, "search-bar-dark-focused");

    // Narrow viewports hide Ctrl K while keeping usable text width (even with clearable text)
    // and keeping the embedded advanced-search button aligned before the drag strip.
    h.type_text("测试邮件");
    h.settle();
    for width in [760, 480] {
        h.resize(width, 600);
        h.settle();
        assert!(h.find(Role::Label, "Ctrl K").is_none());
        let narrow_input = h.get(Role::TextInput, zh::SEARCH).rect();
        let narrow_advanced = h.get(Role::Button, "高级搜索").rect();
        let narrow_refresh = h.get(Role::Button, crate::i18n::label!("refresh")).rect();
        assert!(
            narrow_input.w >= 50. && narrow_input.right() < narrow_advanced.x,
            "width={width}: input={narrow_input:?}, adv={narrow_advanced:?}"
        );
        assert!(
            narrow_advanced.right() + 24. <= narrow_refresh.x,
            "width={width}: adv={narrow_advanced:?}, refresh={narrow_refresh:?}"
        );
        assert!(
            (narrow_input.y + narrow_input.h / 2. - (narrow_advanced.y + narrow_advanced.h / 2.))
                .abs()
                <= 1.5
        );
    }

    // Empty no-account workspace hides Ctrl K and advanced search, blocks search focus,
    // and still reveals the disabled tooltip when hovering the outer search capsule margin.
    let empty_dir = tempfile::tempdir().unwrap();
    let mut empty_h = window(1280);
    empty_h.app.setup(Some(empty_dir.path().to_owned()));
    empty_h.settle();
    empty_h.click(Role::Button, "跳过");
    empty_h.settle();
    let disabled_input = empty_h.get(Role::TextInput, zh::SEARCH);
    assert!(disabled_input.node.is_disabled());
    assert_eq!(disabled_input.node.description(), Some("添加邮箱后可搜索"));
    let disabled_rect = disabled_input.rect();
    assert!(empty_h.find(Role::Label, "Ctrl K").is_none());
    assert!(empty_h.find(Role::Button, "高级搜索").is_none());
    empty_h.move_to((disabled_rect.x + 12., disabled_rect.y - 4.));
    empty_h.advance(Duration::from_secs(1));
    empty_h.settle();
    empty_h.only(Role::Tooltip);
    assert!(empty_h.find(Role::Label, "添加邮箱后可搜索").is_some());
    empty_h.click_at(disabled_input.center());
    empty_h.settle();
    assert!(!empty_h.app.search_editing);
}
