use super::*;
use crate::config::PawColor;
use crate::shell::office_input::ActiveKey;
use std::time::Instant;

#[test]
fn office_desk_palette_preserves_native_surfaces_and_mouse_materials() {
    let standard = OfficeDeskColors::default();
    let palette = DeskPalette::new(&standard, false);
    assert_eq!(palette.case.face, rgb(247, 240, 229));
    assert_eq!(palette.case.tray, rgb(123, 109, 148));
    assert_eq!(palette.cap(KeyColor::Ivory).faces[0], rgb(251, 246, 235));
    assert_eq!(palette.cap(KeyColor::Plum).faces[0], rgb(78, 62, 101));
    assert_eq!(palette.cap(KeyColor::Pattern).faces[0], rgb(230, 214, 242));
    assert_eq!(
        palette.pattern_lines[0],
        [rgb(167, 135, 193), rgb(133, 102, 175)]
    );
    assert_eq!(palette.mouse.body, rgb(250, 241, 232));
    assert_eq!(palette.mouse.buttons[0], rgb(103, 87, 126));
    assert_eq!(
        palette.mouse.wheel,
        [rgb(211, 196, 222), rgb(144, 184, 229)]
    );
    assert!(palette.mouse.button_outline.is_none());
    assert_eq!(
        DeskPalette::new(&standard, true).mouse.wheel[1],
        rgb(231, 167, 108)
    );
}

#[test]
fn office_custom_inks_remain_readable_when_approaching_and_pressing_pale_or_dark_keys() {
    for fill in [
        PawColor::new(255, 255, 255),
        PawColor::new(0, 0, 0),
        PawColor::new(114, 117, 120),
        PawColor::new(144, 184, 229),
    ] {
        let mut colors = OfficeDeskColors::default();
        colors.keyboard.main_keys = fill;
        colors.keyboard.function_keys = fill;
        colors.keyboard.pattern_keys = fill;
        for tabby in [false, true] {
            let palette = DeskPalette::new(&colors, tabby);
            for kind in [KeyColor::Ivory, KeyColor::Plum, KeyColor::Pattern] {
                let cap = palette.cap(kind);
                for (face, ink) in cap.faces.into_iter().zip(cap.inks) {
                    assert!(palette::contrast(face, ink) >= 4.5, "{face:?} and {ink:?}");
                }
                assert_ne!(cap.faces[0], cap.faces[1]);
                assert_ne!(cap.faces[0], cap.faces[2]);
            }
        }
    }
}

#[test]
fn office_key_stays_up_until_contact_and_recolors_cached_letters_in_place() {
    let layout = DeskLayout::from_origin(Pos2::new(45.0, 24.0), 1.0, [0.0; 2]);
    let mut devices = DevicePaint::default();
    let context = egui::Context::default();
    crate::ui::theme::install_fonts_and_theme(&context);
    let mut colors = OfficeDeskColors::default();
    let mut input = OfficeFrame::default();
    let index = KEYS.iter().position(|key| key.code == b'A').unwrap();

    let render = |devices: &mut DevicePaint,
                  colors: &OfficeDeskColors,
                  input: &OfficeFrame,
                  contacts,
                  approaching| {
        let feedback = DeskFeedback {
            contacts,
            approaching,
            hovered: false,
            highlight: None,
        };
        context.run(Default::default(), |ctx| {
            let paint = ctx.layer_painter(egui::LayerId::background());
            devices.paint(
                &paint,
                layout,
                colors,
                false,
                input,
                DeskFeedback { ..feedback },
            );
        })
    };
    let inspect = |drawn: &egui::FullOutput, devices: &DevicePaint, state: KeyState| {
        let key = &devices.keyboard.as_ref().unwrap().keys[index];
        let cap = devices.palette.as_ref().unwrap().2.cap(KeyColor::Ivory);
        let depth = usize::from(state == KeyState::Pressed);
        let face = cap.faces[state as usize];
        assert!(drawn
            .shapes
            .iter()
            .any(|entry| matches!(&entry.shape, Shape::Path(path)
            if path.points.as_slice() == &key.top[depth] && path.fill == face)));
        let ink = drawn
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                Shape::Text(text) if text.galley.text() == "A" => text.override_text_color,
                _ => None,
            })
            .unwrap();
        assert_eq!(ink, cap.inks[state as usize]);
        ink
    };

    let rest = render(&mut devices, &colors, &input, [None; 2], [None; 2]);
    let before = inspect(&rest, &devices, KeyState::Rest);
    let geometry = devices.keyboard.as_ref().unwrap().keys.as_ptr();
    input.keys.push(ActiveKey {
        code: b'A',
        pressed_at: Instant::now(),
        held: true,
    });
    let approach = render(&mut devices, &colors, &input, [None; 2], [None; 2]);
    inspect(&approach, &devices, KeyState::Primed);

    // A short press can already be released by the time the paw reaches its destination.
    input.keys.clear();
    let flight = render(&mut devices, &colors, &input, [None; 2], [Some(b'A'), None]);
    inspect(&flight, &devices, KeyState::Primed);
    let contact = render(
        &mut devices,
        &colors,
        &input,
        [Some(b'A'), None],
        [Some(b'A'), None],
    );
    inspect(&contact, &devices, KeyState::Pressed);
    input.private_input = true;
    let private = render(
        &mut devices,
        &colors,
        &input,
        [Some(b'A'), None],
        [Some(b'A'), None],
    );
    inspect(&private, &devices, KeyState::Rest);

    input.private_input = false;
    colors.keyboard.main_keys = PawColor::new(12, 14, 16);
    let dark = render(&mut devices, &colors, &input, [None; 2], [None; 2]);
    let after = inspect(&dark, &devices, KeyState::Rest);
    assert_ne!(before, after);
    assert_eq!(devices.keyboard.as_ref().unwrap().keys.as_ptr(), geometry);
}
