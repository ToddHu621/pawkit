//! User-selected office desk surfaces, stored independently of the pet and desktop theme.

use super::PawColor;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OfficeColorPart {
    KeyboardCase,
    MainKeys,
    FunctionKeys,
    PatternKeys,
    MouseCase,
    MouseButtons,
    MouseWheel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct OfficeKeyboardColors {
    #[serde(serialize_with = "serialize_hex")]
    pub case: PawColor,
    #[serde(serialize_with = "serialize_hex")]
    pub main_keys: PawColor,
    #[serde(serialize_with = "serialize_hex")]
    pub function_keys: PawColor,
    #[serde(serialize_with = "serialize_hex")]
    pub pattern_keys: PawColor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct OfficeMouseColors {
    #[serde(serialize_with = "serialize_hex")]
    pub case: PawColor,
    #[serde(serialize_with = "serialize_hex")]
    pub buttons: PawColor,
    #[serde(serialize_with = "serialize_hex")]
    pub wheel: PawColor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
pub struct OfficeDeskColors {
    pub keyboard: OfficeKeyboardColors,
    pub mouse_linked: bool,
    pub mouse_manual: Option<OfficeMouseColors>,
}

impl Default for OfficeKeyboardColors {
    fn default() -> Self {
        Self {
            case: PawColor::new(247, 240, 229),
            main_keys: PawColor::new(251, 246, 235),
            function_keys: PawColor::new(78, 62, 101),
            pattern_keys: PawColor::new(230, 214, 242),
        }
    }
}

impl Default for OfficeMouseColors {
    fn default() -> Self {
        Self {
            case: PawColor::new(250, 241, 232),
            buttons: PawColor::new(103, 87, 126),
            wheel: PawColor::new(211, 196, 222),
        }
    }
}

impl Default for OfficeDeskColors {
    fn default() -> Self {
        Self {
            keyboard: OfficeKeyboardColors::default(),
            mouse_linked: true,
            mouse_manual: None,
        }
    }
}

impl PawColor {
    /// Applies this surface's change from its base to an originally related shade.
    pub fn shifted_from(self, base: Self, original: Self) -> Self {
        let shift = |current, base, shade| i32::from(current) - i32::from(base) + i32::from(shade);
        Self::from_rgb_clamped(
            shift(self.r, base.r, original.r),
            shift(self.g, base.g, original.g),
            shift(self.b, base.b, original.b),
        )
    }
}

impl OfficeDeskColors {
    pub fn effective_mouse(&self) -> OfficeMouseColors {
        if !self.mouse_linked {
            if let Some(manual) = self.mouse_manual {
                return manual;
            }
        }
        let original = OfficeMouseColors::default();
        let keyboard = OfficeKeyboardColors::default();
        OfficeMouseColors {
            case: self
                .keyboard
                .case
                .shifted_from(keyboard.case, original.case),
            buttons: self
                .keyboard
                .function_keys
                .shifted_from(keyboard.function_keys, original.buttons),
            wheel: self
                .keyboard
                .pattern_keys
                .shifted_from(keyboard.pattern_keys, original.wheel),
        }
    }

    pub fn set_linked(&mut self, linked: bool) {
        if !linked && self.mouse_manual.is_none() {
            self.mouse_manual = Some(self.effective_mouse());
        }
        self.mouse_linked = linked;
    }

    pub fn color(&self, part: OfficeColorPart) -> PawColor {
        match part {
            OfficeColorPart::KeyboardCase => self.keyboard.case,
            OfficeColorPart::MainKeys => self.keyboard.main_keys,
            OfficeColorPart::FunctionKeys => self.keyboard.function_keys,
            OfficeColorPart::PatternKeys => self.keyboard.pattern_keys,
            OfficeColorPart::MouseCase => self.effective_mouse().case,
            OfficeColorPart::MouseButtons => self.effective_mouse().buttons,
            OfficeColorPart::MouseWheel => self.effective_mouse().wheel,
        }
    }

    pub fn set_color(&mut self, part: OfficeColorPart, value: PawColor) -> bool {
        if self.color(part) == value {
            return false;
        }
        match part {
            OfficeColorPart::KeyboardCase => self.keyboard.case = value,
            OfficeColorPart::MainKeys => self.keyboard.main_keys = value,
            OfficeColorPart::FunctionKeys => self.keyboard.function_keys = value,
            OfficeColorPart::PatternKeys => self.keyboard.pattern_keys = value,
            OfficeColorPart::MouseCase
            | OfficeColorPart::MouseButtons
            | OfficeColorPart::MouseWheel => {
                if self.mouse_linked {
                    return false;
                }
                let mut mouse = self.effective_mouse();
                match part {
                    OfficeColorPart::MouseCase => mouse.case = value,
                    OfficeColorPart::MouseButtons => mouse.buttons = value,
                    OfficeColorPart::MouseWheel => mouse.wheel = value,
                    _ => unreachable!(),
                }
                self.mouse_manual = Some(mouse);
            }
        }
        true
    }
}

fn serialize_hex<S: Serializer>(color: &PawColor, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&color.to_hex())
}

impl<'de> Deserialize<'de> for OfficeDeskColors {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        // Invalid individual colours must never discard the rest of settings.json.
        let value = Value::deserialize(deserializer)?;
        let read_color = |object: &Value, key: &str, fallback| {
            object[key]
                .as_str()
                .and_then(PawColor::from_hex)
                .unwrap_or(fallback)
        };
        let base = OfficeKeyboardColors::default();
        let keyboard = &value["keyboard"];
        let mut colors = Self {
            keyboard: OfficeKeyboardColors {
                case: read_color(keyboard, "case", base.case),
                main_keys: read_color(keyboard, "main_keys", base.main_keys),
                function_keys: read_color(keyboard, "function_keys", base.function_keys),
                pattern_keys: read_color(keyboard, "pattern_keys", base.pattern_keys),
            },
            mouse_linked: true,
            mouse_manual: None,
        };
        let manual = &value["mouse_manual"];
        if manual.is_object() {
            let base = OfficeMouseColors::default();
            colors.mouse_manual = Some(OfficeMouseColors {
                case: read_color(manual, "case", base.case),
                buttons: read_color(manual, "buttons", base.buttons),
                wheel: read_color(manual, "wheel", base.wheel),
            });
        }
        colors.set_linked(value["mouse_linked"].as_bool().unwrap_or(true));
        Ok(colors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Settings;
    use serde_json::json;

    #[test]
    fn office_color_defaults_match_the_original_seven_surfaces_and_old_settings() {
        let old: Settings = serde_json::from_value(json!({"office_mode": true})).unwrap();
        assert!(old.office_mode);
        let colors = old.office_desk_colors;
        assert_eq!(colors, OfficeDeskColors::default());
        assert_eq!(colors.effective_mouse(), OfficeMouseColors::default());
        assert_eq!(
            serde_json::to_value(colors).unwrap(),
            json!({
                "keyboard": {"case":"#F7F0E5","main_keys":"#FBF6EB","function_keys":"#4E3E65","pattern_keys":"#E6D6F2"},
                "mouse_linked": true, "mouse_manual": null
            })
        );
        assert_eq!(
            serde_json::to_value(colors.effective_mouse()).unwrap(),
            json!({
                "case":"#FAF1E8", "buttons":"#67577E", "wheel":"#D3C4DE"
            })
        );
    }

    #[test]
    fn office_color_mouse_follows_three_surfaces_and_remembers_manual_choices() {
        use OfficeColorPart::*;
        let mut colors = OfficeDeskColors::default();
        let original_mouse = colors.effective_mouse();
        colors.set_color(MainKeys, PawColor::new(0, 0, 0));
        assert_eq!(colors.effective_mouse(), original_mouse);
        colors.set_color(KeyboardCase, PawColor::new(100, 50, 18));
        colors.set_color(FunctionKeys, PawColor::new(255, 255, 255));
        colors.set_color(PatternKeys, PawColor::new(0, 0, 0));
        let paired = colors.effective_mouse();
        assert_eq!(paired.case, PawColor::new(103, 51, 21));
        assert_eq!(paired.buttons, PawColor::new(255, 255, 255));
        assert_eq!(paired.wheel, PawColor::new(0, 0, 0));
        assert!(!colors.set_color(MouseCase, PawColor::new(1, 2, 3)));
        colors.set_linked(false);
        assert_eq!(paired, colors.effective_mouse());
        colors.set_color(MouseCase, PawColor::new(1, 2, 3));
        let manual = colors.effective_mouse();
        colors.set_linked(true);
        colors.set_color(KeyboardCase, PawColor::new(200, 220, 100));
        assert_ne!(colors.effective_mouse().case, manual.case);
        let mut reopened: OfficeDeskColors =
            serde_json::from_value(serde_json::to_value(colors).unwrap()).unwrap();
        assert_eq!(reopened, colors);
        reopened.set_linked(false);
        assert_eq!(reopened.effective_mouse(), manual);
    }

    #[test]
    fn office_color_bad_fields_recover_locally_and_preserve_sibling_settings() {
        let settings: Settings = serde_json::from_value(json!({
            "office_mode": true, "office_desk_colors": {
                "keyboard": {"case":"#102030","main_keys":"#XYZ","pattern_keys":false},
                "mouse_linked":false, "mouse_manual":{"case":"#112233","buttons":[]}
            }
        }))
        .unwrap();
        assert!(settings.office_mode);
        let colors = settings.office_desk_colors;
        assert_eq!(colors.keyboard.case, PawColor::new(16, 32, 48));
        assert_eq!(
            colors.keyboard.main_keys,
            OfficeKeyboardColors::default().main_keys
        );
        assert_eq!(
            colors.keyboard.pattern_keys,
            OfficeKeyboardColors::default().pattern_keys
        );
        assert_eq!(colors.effective_mouse().case, PawColor::new(17, 34, 51));
        assert_eq!(
            colors.effective_mouse().buttons,
            OfficeMouseColors::default().buttons
        );
        for malformed in [json!(null), json!(17), json!([])] {
            let s: Settings =
                serde_json::from_value(json!({"office_mode":true,"office_desk_colors":malformed}))
                    .unwrap();
            assert!(s.office_mode);
            assert_eq!(s.office_desk_colors, OfficeDeskColors::default());
        }
        let independent: OfficeDeskColors = serde_json::from_value(json!({
            "keyboard":{"case":"#102030"}, "mouse_linked":false
        }))
        .unwrap();
        assert_eq!(
            independent.mouse_manual,
            Some(independent.effective_mouse())
        );
        assert_eq!(
            independent.effective_mouse().case,
            PawColor::new(19, 33, 51)
        );
    }
}
