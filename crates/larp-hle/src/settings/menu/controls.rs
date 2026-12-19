//! Mouse, keyboard and key binding rows. With the native PC keymap on the
//! bindings are the title's own (`keymappings.xml`, `crate::keymap`); else
//! they are the live mouse and keyboard store (`controls.ini`,
//! `crate::modules::gameinput::mouse`). Two switches of the native path live
//! in `settings.ini` and apply at the next start.

use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};

use larp_overlay::settings::Control;

use crate::keymap::{self, Preset};
use crate::modules::gameinput::mouse::{self, AutoCenterMode, Profile};
use crate::settings::{State, save_raw_choice};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Id {
    /// `native_kbm` in settings.ini (next start).
    NativeKbm,
    /// `flight_mouse` in settings.ini (next start).
    FlightMouse,
    Profile,
    Enabled,
    Sensitivity,
    InvertY,
    WheelInvert,
    VehicleAutoCenter,
    KeyboardDriving,
    NativePreset,
    /// `keymap::CORE_CONTROLS[i]`.
    NativeBind(usize),
    NativeResetVodka,
    /// `mouse::CONTROLS[i]`.
    Bind(usize),
    ResetDefaults,
}

impl Id {
    /// A row that listens for the next key when pressed.
    pub(super) fn binding(self) -> Option<super::RebindTarget> {
        match self {
            Id::NativeBind(i) => Some(super::RebindTarget::Native(i)),
            Id::Bind(i) => Some(super::RebindTarget::Legacy(i)),
            _ => None,
        }
    }

    /// A row that resets a whole store when pressed twice.
    pub(super) fn reset_all(self) -> bool {
        matches!(self, Id::ResetDefaults | Id::NativeResetVodka)
    }
}

/// The bindings are the title's own: the native keymap is on and the
/// virtual pad does not keep its keyboard binds.
pub(super) fn native() -> bool {
    keymap::requested() && !keymap::legacy_pad_keys()
}

const SENS_STEPS: &[f32] = &[0.20, 0.35, 0.50, 0.75, 1.00, 1.25, 1.50, 2.00, 2.50, 3.00, 4.00, 5.00];

type Save = Result<PathBuf, String>;

static PROFILE_NAMES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| Profile::ALL.iter().map(|p| p.label()).collect());
static PRESET_NAMES: LazyLock<Vec<&'static str>> =
    LazyLock::new(|| Preset::ALL.iter().map(|p| p.label()).collect());

/// The F10 order of the auto-center modes.
const AUTO_CENTER: [AutoCenterMode; 3] = [AutoCenterMode::Off, AutoCenterMode::Auto, AutoCenterMode::On];

enum Field {
    Slider {
        steps: &'static [f32],
        decimals: usize,
        default: f32,
        get: fn() -> f32,
        set: fn(f32) -> Save,
    },
    Switch {
        default: bool,
        get: fn() -> bool,
        set: fn(bool) -> Save,
    },
    Stepper {
        names: &'static [&'static str],
        default: usize,
        get: fn() -> usize,
        set: fn(usize) -> Save,
    },
    /// An on/off key of settings.ini, read at the next start.
    Setting { key: &'static str, default: bool },
    /// The native keymap's preset; `None` when the file matches none.
    Preset,
    Key(Option<&'static mouse::ControlMeta>),
    NativeKey(Option<&'static keymap::CoreControl>),
    Reset,
    NativeReset,
}

fn entry(id: Id) -> (&'static str, &'static str, Field) {
    use Field::*;
    match id {
        Id::NativeKbm => (
            "Native PC keyboard and mouse",
            "The game's own PC keyboard and mouse controls with action-aware key icons. \
             Off uses the virtual controller and controls.ini.",
            Setting { key: "native_kbm", default: true },
        ),
        Id::FlightMouse => (
            "Aircraft flight mouse",
            "Steer planes and helicopters with the mouse while in a pilot seat.",
            Setting { key: "flight_mouse", default: false },
        ),
        Id::NativePreset => (
            "Keymap preset",
            "Applies a preset to all 933 actions in keymappings.xml. Custom means the file matches none.",
            Preset,
        ),
        Id::NativeBind(i) => {
            let c = keymap::CORE_CONTROLS.get(i);
            let (label, about) = c.map_or(("Key binding", "This action is unavailable."), |c| (c.label, c.about));
            (label, about, NativeKey(c))
        }
        Id::NativeResetVodka => (
            "Reset to VODKA PC preset",
            "Restores all 933 native keymap actions in keymappings.xml to the VODKA PC preset.",
            NativeReset,
        ),
        Id::Profile => (
            "Controls profile",
            "A preset or your own bindings in controls.ini. A preset replaces every binding.",
            Stepper {
                names: &PROFILE_NAMES,
                default: 0,
                get: || Profile::ALL.iter().position(|&p| p == mouse::profile()).unwrap_or(0),
                set: |i| mouse::set_profile(Profile::ALL[i]),
            },
        ),
        Id::Enabled => (
            "Mouse and keyboard",
            "Turns mouse look and the keyboard's virtual controller on or off.",
            Switch { default: true, get: mouse::live_enabled, set: mouse::set_live_enabled },
        ),
        Id::Sensitivity => (
            "Mouse sensitivity",
            "Mouse look speed. The [ and ] keys also change this while you play.",
            Slider {
                steps: SENS_STEPS, decimals: 2, default: 1.0,
                get: mouse::look_sensitivity, set: mouse::set_sensitivity,
            },
        ),
        Id::InvertY => (
            "Invert mouse Y axis",
            "Moving the mouse up looks down.",
            Switch { default: false, get: mouse::look_invert_y, set: mouse::set_invert_y },
        ),
        Id::WheelInvert => (
            "Invert scroll wheel",
            "Turns the scroll wheel's direction around.",
            Switch { default: false, get: mouse::wheel_invert, set: mouse::set_wheel_invert },
        ),
        Id::KeyboardDriving => (
            "Keyboard vehicle controls",
            "W/S gas and brake or throttle, Shift/Ctrl lean or pitch, Space handbrake, Q/E yaw, G gear.",
            Switch { default: true, get: mouse::keyboard_driving_wanted, set: mouse::set_keyboard_driving },
        ),
        Id::VehicleAutoCenter => (
            "Camera auto-center",
            "When the vehicle camera moves back behind you. Auto waits 1.5 seconds after you move the mouse. \
             Once active, press F8 to switch modes.",
            Stepper {
                names: &["Off", "Auto", "Original"],
                default: 2,
                get: || AUTO_CENTER.iter().position(|&m| m == mouse::vehicle_auto_center_mode()).unwrap_or(2),
                set: |i| mouse::set_vehicle_auto_center_mode(AUTO_CENTER[i]),
            },
        ),
        Id::Bind(i) => {
            let meta = mouse::CONTROLS.get(i);
            let (label, about) = meta.map_or(("Key binding", "This action is unavailable."), |m| (m.label, m.about));
            (label, about, Key(meta))
        }
        Id::ResetDefaults => (
            "Reset mouse and keyboard",
            "Restores every mouse and keyboard setting and every key binding in controls.ini.",
            Reset,
        ),
    }
}

pub(super) fn words(id: Id) -> (&'static str, &'static str) {
    let (label, about, _) = entry(id);
    (label, about)
}

/// No control is fixed by the environment (upstream's `LARP_PROMPTS`
/// stepper has no row here: our prompt choice follows the input gates).
pub(super) fn fixed(_id: Id) -> Option<(&'static str, &'static str)> {
    None
}

fn nearest(steps: &[f32], value: f32) -> usize {
    steps.iter().enumerate()
        .min_by(|(_, a), (_, b)| (*a - value).abs().total_cmp(&(*b - value).abs()))
        .map_or(0, |(i, _)| i)
}

fn setting_on(s: &State, key: &str, default: bool) -> bool {
    match s.file.entries().find(|e| e.key == key).map(|e| e.value.trim().to_ascii_lowercase()).as_deref() {
        Some("on" | "true" | "1" | "yes") => true,
        Some("off" | "false" | "0" | "no") => false,
        _ => default,
    }
}

fn preset_index() -> Option<usize> {
    keymap::detect_preset().and_then(|p| Preset::ALL.iter().position(|&x| x == p))
}

pub(super) fn index(s: &State, id: Id) -> usize {
    match entry(id).2 {
        Field::Slider { steps, get, .. } => nearest(steps, get()),
        Field::Switch { get, .. } => usize::from(get()),
        Field::Stepper { get, .. } => get(),
        Field::Setting { key, default } => usize::from(setting_on(s, key, default)),
        Field::Preset => preset_index().unwrap_or(0),
        Field::Key(_) | Field::NativeKey(_) | Field::Reset | Field::NativeReset => 0,
    }
}

pub(super) fn count(id: Id) -> usize {
    match entry(id).2 {
        Field::Slider { steps, .. } => steps.len(),
        Field::Switch { .. } | Field::Setting { .. } => 2,
        Field::Stepper { names, .. } => names.len(),
        Field::Preset => Preset::ALL.len(),
        Field::Key(_) | Field::NativeKey(_) | Field::Reset | Field::NativeReset => 0,
    }
}

pub(super) fn control(s: &State, id: Id, shown: Option<usize>, listening: bool) -> Control {
    match entry(id).2 {
        Field::Slider { steps, decimals, get, .. } => {
            // Hotkeys and file edits can land between steps. Snap just the handle until the player edits it.
            let value = shown.and_then(|i| steps.get(i).copied()).unwrap_or_else(get);
            let i = nearest(steps, value);
            let fraction = i as f32 / (steps.len() - 1) as f32;
            let value = if value == steps[i] {
                format!("{value:.decimals$}")
            } else {
                format!("{value:.6}").trim_end_matches('0').trim_end_matches('.').to_owned()
            };
            Control::Slider { value, fraction }
        }
        Field::Switch { get, .. } => Control::Switch(shown.map_or_else(get, |i| i != 0)),
        Field::Setting { key, default } => Control::Switch(shown.map_or_else(|| setting_on(s, key, default), |i| i != 0)),
        Field::Stepper { names, get, .. } => {
            let index = shown.unwrap_or_else(get).min(names.len() - 1);
            Control::Stepper { value: names[index].to_owned(), index, count: names.len() }
        }
        Field::Preset => {
            let names = &PRESET_NAMES;
            match shown.or_else(preset_index) {
                Some(i) => {
                    let index = i.min(names.len() - 1);
                    Control::Stepper { value: names[index].to_owned(), index, count: names.len() }
                }
                None => Control::Stepper { value: "Custom".to_owned(), index: 0, count: names.len() },
            }
        }
        Field::Key(meta) => {
            let text = if listening {
                "Press a key".to_owned()
            } else {
                meta.map_or_else(String::new, |m| mouse::format_binding(m.key))
            };
            Control::Key { text, listening }
        }
        Field::NativeKey(core) => {
            let text = if listening {
                "Press a key".to_owned()
            } else if core.is_some() {
                keymap::core_control_display(native_index(id))
            } else {
                String::new()
            };
            Control::Key { text, listening }
        }
        Field::Reset | Field::NativeReset => Control::Button("Reset".to_owned()),
    }
}

fn native_index(id: Id) -> usize {
    match id {
        Id::NativeBind(i) => i,
        _ => 0,
    }
}

fn default_key(meta: &mouse::ControlMeta) -> &'static str {
    if meta.default_text == "none" { "(unbound)" } else { meta.default_text }
}

pub(super) fn default_text(id: Id) -> String {
    match entry(id).2 {
        Field::Slider { default, decimals, .. } => format!("{default:.decimals$}"),
        Field::Switch { default, .. } | Field::Setting { default, .. } => if default { "On" } else { "Off" }.to_owned(),
        Field::Stepper { default, names, .. } => names[default].to_owned(),
        Field::Preset => Preset::VodkaPc.label().to_owned(),
        Field::Key(Some(meta)) => default_key(meta).to_owned(),
        Field::NativeKey(Some(core)) => core.default_key.to_owned(),
        Field::Key(None) | Field::NativeKey(None) | Field::Reset | Field::NativeReset => String::new(),
    }
}

pub(super) fn is_default(s: &State, id: Id) -> bool {
    match entry(id).2 {
        // An inactive store has no saved choices to mark as changed.
        _ if active(id).is_err() => true,
        Field::Slider { default, get, .. } => get() == default,
        Field::Switch { default, get, .. } => get() == default,
        Field::Stepper { default, get, .. } => get() == default,
        Field::Setting { key, default } => setting_on(s, key, default) == default,
        Field::Preset => keymap::detect_preset() == Some(Preset::VodkaPc),
        Field::Key(Some(meta)) => mouse::format_binding(meta.key) == default_key(meta),
        Field::NativeKey(Some(core)) => {
            keymap::core_control_display(native_index(id)).eq_ignore_ascii_case(core.default_key)
        }
        Field::Key(None) | Field::NativeKey(None) | Field::Reset | Field::NativeReset => true,
    }
}

pub(super) fn next_start(id: Id) -> bool {
    match id {
        Id::NativeKbm | Id::FlightMouse => true,
        Id::VehicleAutoCenter => !crate::vehicle::auto_center_hook_active(),
        _ => false,
    }
}

/// The auto-center step this run started with, taken the first time F10 asks.
static STARTED_AUTO_CENTER: OnceLock<usize> = OnceLock::new();

/// The step shown differs from the one this run started with.
pub(super) fn waits_for_start(s: &State, id: Id, shown: Option<usize>) -> bool {
    if !next_start(id) {
        return false;
    }
    let gates = crate::input_gates::gates();
    let started = match id {
        Id::NativeKbm => usize::from(gates.kbm),
        Id::FlightMouse => usize::from(gates.flight_mouse),
        _ => *STARTED_AUTO_CENTER.get_or_init(|| index(s, Id::VehicleAutoCenter)),
    };
    shown.unwrap_or_else(|| index(s, id)) != started
}

/// Why the row cannot change now, if it cannot.
pub(super) fn active(id: Id) -> Result<(), &'static str> {
    match id {
        Id::NativeKbm | Id::FlightMouse | Id::VehicleAutoCenter => Ok(()),
        Id::NativePreset | Id::NativeBind(_) | Id::NativeResetVodka => {
            native().then_some(()).ok_or("The native PC keymap is off.")
        }
        _ => mouse::mnk_enabled().then_some(()).ok_or("Keyboard and mouse controls are off."),
    }
}

/// What the status line shows on these rows: the file they save to.
pub(super) fn file_status(id: Id) -> String {
    match id {
        Id::NativeKbm | Id::FlightMouse => "Saved to settings.ini, read at the next start.".to_owned(),
        Id::NativePreset | Id::NativeBind(_) | Id::NativeResetVodka => match keymap::file_path() {
            Some(p) => format!("File: {}", p.display()),
            None => "File: keymappings.xml".to_owned(),
        },
        _ => format!("File: {}", mouse::controls_path().display()),
    }
}

fn file_name(p: &Path) -> &str {
    p.file_name().and_then(|n| n.to_str()).unwrap_or("controls.ini")
}

fn save(id: Id, edit: impl FnOnce() -> Save) -> Result<(), String> {
    if let Err(reason) = active(id) {
        tracing::warn!(?id, reason, "mouse and keyboard controls unavailable");
        return Err(reason.to_owned());
    }
    edit().map(|_| ()).map_err(|error| {
        tracing::warn!(?id, %error, "could not save mouse and keyboard controls");
        match id {
            Id::NativePreset | Id::NativeBind(_) | Id::NativeResetVodka => {
                format!("Could not save keymappings.xml ({error}).")
            }
            Id::NativeKbm | Id::FlightMouse => "Could not save settings.ini. Check file access and try again.".to_owned(),
            _ => format!("Could not save the change to {} ({error}).", file_name(&mouse::controls_path())),
        }
    })
}

fn save_setting(s: &mut State, key: &str, on: bool) -> Save {
    let value = if on { "on" } else { "off" };
    save_raw_choice(&s.path, &mut s.file, key, value, larp_game::settings::Page::Untested)
        .map(|()| s.path.clone())
        .map_err(|e| e.to_string())
}

pub(super) fn apply(s: &mut State, id: Id, index: usize) -> Result<(), String> {
    let field = entry(id).2;
    save(id, || match field {
        Field::Slider { steps, set, .. } if index < steps.len() => set(steps[index]),
        Field::Switch { set, .. } if index < 2 => set(index != 0),
        Field::Stepper { names, set, .. } if index < names.len() => set(index),
        Field::Setting { key, .. } if index < 2 => save_setting(s, key, index != 0),
        Field::Preset if index < Preset::ALL.len() => keymap::apply_preset_and_save(Preset::ALL[index]),
        _ => Err(format!("invalid step {index}")),
    })
}

/// A legacy binding's default as a key text of controls.ini.
fn reset_binding(meta: &'static mouse::ControlMeta) -> Save {
    let text = if meta.default_text == "none" {
        "none".to_owned()
    } else {
        mouse::clean_binding(meta.default_text).ok_or_else(|| format!("no default for {}", meta.key))?
    };
    mouse::import_controls(&mouse::ControlsImport { binds: vec![(meta.key, text)], ..Default::default() })
}

/// The key code of a native binding's default (`CoreControl::default_key`).
fn native_default(core: &keymap::CoreControl) -> Option<u32> {
    keymap::parse_key(core.default_key).or_else(|| {
        keymap::bindable_keys()
            .into_iter()
            .map(|(param, _)| param)
            .find(|&param| keymap::human_key_name(param).eq_ignore_ascii_case(core.default_key))
    })
}

pub(super) fn reset(s: &mut State, id: Id) -> Result<(), String> {
    let field = entry(id).2;
    save(id, || match field {
        Field::Slider { default, set, .. } => set(default),
        Field::Switch { default, set, .. } => set(default),
        Field::Stepper { default, set, .. } => set(default),
        Field::Setting { key, default } => save_setting(s, key, default),
        Field::Preset | Field::NativeReset => keymap::apply_preset_and_save(Preset::VodkaPc),
        Field::Key(Some(meta)) => reset_binding(meta),
        Field::NativeKey(Some(core)) => {
            let key = native_default(core).ok_or_else(|| format!("no default key for {}", core.label))?;
            keymap::rebind_core_control(native_index(id), Some(key)).map(|(_, path, _)| path)
        }
        Field::Key(None) | Field::NativeKey(None) => Err("unknown key binding".to_owned()),
        Field::Reset => mouse::reset_defaults(),
    })
}

/// Binds legacy control `id` to `vk` (`None` clears it).
pub(super) fn bind(id: usize, vk: Option<u8>) -> Result<String, String> {
    let mut message = String::new();
    save(Id::Bind(id), || {
        let meta = mouse::CONTROLS.get(id).ok_or("unknown key binding")?;
        match vk {
            Some(vk) => mouse::rebind_control(meta.key, vk).map(|(name, path)| {
                message = format!("{} bound to {name}.", meta.label);
                path
            }),
            None => mouse::clear_control(meta.key).inspect(|_| message = format!("{} cleared.", meta.label)),
        }
    })
    .map(|()| message)
}

/// Binds native control `id` to key code `param` (`None` clears it).
pub(super) fn bind_native(id: usize, param: Option<u32>) -> Result<String, String> {
    let mut message = String::new();
    save(Id::NativeBind(id), || {
        let label = keymap::CORE_CONTROLS.get(id).ok_or("unknown key binding")?.label;
        keymap::rebind_core_control(id, param).map(|(name, path, conflict)| {
            message = match param {
                Some(_) if conflict => format!("{label} bound to {name} (also used by another action)."),
                Some(_) => format!("{label} bound to {name}."),
                None => format!("{label} cleared."),
            };
            path
        })
    })
    .map(|()| message)
}

/// A captured virtual key as a key code of keymappings.xml, if it can be bound.
pub(super) fn vk_to_native_param(vk: u8) -> Option<u32> {
    let param = match vk {
        0x10 => 0xA0,
        0x11 => 0xA2,
        0x12 => 0xA4,
        0x01 => 0x1000,
        0x02 => 0x1001,
        0x04 => 0x1002,
        0x05 => 0x1003,
        0x06 => 0x1004,
        other => u32::from(other),
    };
    let valid = (param < 0x100
        && !keymap::is_alias(param)
        && param != keymap::KEY_ESC_GAME
        && crate::inputnames::first_name(param).is_some())
        || (0x1000..=0x1004).contains(&param);
    valid.then_some(param)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process, thread};

    fn state(path: PathBuf) -> State {
        State {
            path,
            file: crate::settings::file::File::parse(""),
            opts: Vec::new(),
            menu: Default::default(),
            manager: None,
            live: false,
            applied: false,
        }
    }

    // The live store is initialized once per process. Give each test a fresh one and a private file.
    fn isolated(initial: Option<&str>, check: impl FnOnce(&Path)) {
        const CHILD: &str = "LARP_TEST_MENU_CONTROLS";
        if let Some(root) = env::var_os(CHILD) {
            let root = PathBuf::from(root);
            let path = root.join("controls.ini");
            assert_eq!(root.parent(), Some(env::temp_dir().as_path()));
            assert_eq!(env::var_os("LARP_CONTROLS_INI").as_deref(), Some(path.as_os_str()));
            check(&path);
            return;
        }
        let current = thread::current();
        let test = current.name().unwrap();
        let name = test.rsplit("::").next().unwrap();
        let root = env::temp_dir().join(format!("larp-controls-{}-{name}", process::id()));
        fs::create_dir(&root).unwrap();
        let path = root.join("controls.ini");
        fs::write(&path, initial.unwrap_or("")).unwrap();
        let output = process::Command::new(env::current_exe().unwrap())
            .args(["--exact", test, "--nocapture"])
            .env(CHILD, &root)
            .env_remove("LARP_CONTROLS")
            .env("LARP_NATIVE_KBM", "0")
            .env("LARP_CONTROLS_INI", &path)
            .env("LARP_DATA_DIR", &root)
            .output();
        fs::remove_dir_all(root).unwrap();
        let output = output.unwrap();
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && stdout.contains("1 passed;"),
            "{stdout}{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn edits_and_resets_use_the_live_defaults() {
        isolated(None, |path| {
            assert!(!native());
            active(Id::InvertY).unwrap();
            assert_eq!(mouse::controls_path(), path);
            let mut s = state(path.with_file_name("settings.ini"));
            for id in [Id::Sensitivity, Id::InvertY, Id::WheelInvert, Id::KeyboardDriving, Id::FlightMouse] {
                let original = control(&s, id, None, false);
                assert!(is_default(&s, id), "{id:?}");
                let next = (index(&s, id) + 1) % count(id);
                let preview = control(&s, id, Some(next), false);
                assert_ne!(preview, original, "{id:?}");
                assert!(is_default(&s, id));
                apply(&mut s, id, next).unwrap();
                assert!(!is_default(&s, id), "{id:?}");
                assert_eq!(index(&s, id), next);
                assert_eq!(control(&s, id, None, false), preview);
                reset(&mut s, id).unwrap();
                assert_eq!(control(&s, id, None, false), original, "{id:?}");
            }
            assert!(fs::read_to_string(&s.path).unwrap().contains("flight_mouse"));
            let i = mouse::CONTROLS.iter().position(|m| m.key == "jump").unwrap();
            bind(i, Some(6)).unwrap();
            assert_eq!(control(&s, Id::Bind(i), None, false), Control::Key { text: "Mouse5".into(), listening: false });
            assert_eq!(control(&s, Id::Bind(i), None, true), Control::Key { text: "Press a key".into(), listening: true });
            assert!(!is_default(&s, Id::Bind(i)));
            bind(i, None).unwrap();
            assert_eq!(mouse::format_binding("jump"), "(unbound)");
            reset(&mut s, Id::Bind(i)).unwrap();
            assert!(is_default(&s, Id::Bind(i)), "{}", mouse::format_binding("jump"));
            apply(&mut s, Id::InvertY, 1).unwrap();
            assert!(mouse::look_invert_y());
            reset(&mut s, Id::ResetDefaults).unwrap();
            assert!(!mouse::look_invert_y());
        });
    }

    #[test]
    fn inactive_store_refuses_edits() {
        isolated(Some("enabled = 0\n"), |path| {
            let mut s = state(path.with_file_name("settings.ini"));
            let reason = active(Id::InvertY).unwrap_err();
            assert!(is_default(&s, Id::Bind(0)));
            assert_eq!(apply(&mut s, Id::InvertY, 1).unwrap_err(), reason);
            assert_eq!(bind(0, None).unwrap_err(), reason);
            assert_eq!(reset(&mut s, Id::ResetDefaults).unwrap_err(), reason);
            assert_eq!(fs::read_to_string(path).unwrap(), "enabled = 0\n");
            // The settings.ini switches and the native rows do not need it.
            assert!(active(Id::NativeKbm).is_ok());
            assert!(active(Id::NativeBind(0)).is_err());
        });
    }

    #[test]
    fn native_rows_fit_and_map_keys() {
        for id in [Id::NativeKbm, Id::FlightMouse, Id::NativePreset, Id::NativeResetVodka]
            .into_iter()
            .chain((0..keymap::CORE_CONTROLS.len()).map(Id::NativeBind))
        {
            let (label, about) = words(id);
            assert!((1..=34).contains(&label.chars().count()), "{label}");
            assert!((1..=200).contains(&about.chars().count()), "{label}: {about}");
        }
        for core in keymap::CORE_CONTROLS {
            assert!(native_default(core).is_some(), "{}: {}", core.label, core.default_key);
        }
        assert_eq!(vk_to_native_param(0x10), Some(0xA0));
        assert_eq!(vk_to_native_param(0x01), Some(0x1000));
        assert_eq!(vk_to_native_param(b'W'), Some(u32::from(b'W')));
    }
}
