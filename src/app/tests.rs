use super::*;
use cpui_test::{Harness, Role, Setup};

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
    h.ctx
        .set_themes(Palette::theme(false), Palette::theme(true));
    h
}

#[test]
fn composition_cannot_discard_a_draft() {
    let mut h = window(1280);
    h.click(Role::Button, zh::NEW);
    h.settle();
    h.click_at((790.0, 380.0));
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
    h.click_at((780.0, 390.0));
    h.type_text("周六会面");
    h.key(Key::Left);
    h.ctx.input.dropped.push("assets/mail/code.eml".into());
    h.frame();
    h.click(Role::Button, zh::MINIMIZE);
    h.click(Role::Button, zh::THEME);
    h.click(Role::Button, zh::RESUME);
    h.settle();
    h.type_text("见");
    let editor = h.app.editor.as_ref().unwrap();
    assert_eq!(editor.files.len(), 1);
    assert_eq!(editor.body, "周六会见面");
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
    h.click(Role::Button, zh::NEW);
    h.settle();
    capture(&h, "compose");
    h.click(Role::Button, zh::MINIMIZE);
    h.click(Role::Button, zh::THEME);
    h.settle();
    assert!(h.ctx.theme().is_dark());
    assert_eq!(h.snapshot().pixels[20 * 1280 + 800] & 0xffffff, 0x1f2023);
    capture(&h, "dark");
    h.resize(480, 600);
    h.settle();
    capture(&h, "narrow");
}

fn capture(h: &Harness<Posta>, name: &str) {
    let snap = h.snapshot();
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
