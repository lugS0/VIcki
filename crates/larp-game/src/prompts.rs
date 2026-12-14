//! Keyboard key caps or PlayStation symbols in place of the title's Xbox
//! button pictures.
//!
//! The title draws a control's prompt as an icon of one UI movie, picked by
//! an icon number, and has icons for gamepad controls only. [`key_caps`]
//! redraws that movie: each icon becomes the key that the keyboard's stand-in
//! gamepad binds to the icon's control. [`playstation`] redraws the letters
//! of the buttons as a PlayStation pad's symbols. A key cap of a mouse
//! button, the wheel or the mouse's movement shows a picture of a mouse
//! ([`mouse`], unless `LARP_PROMPT_MOUSE_ICONS=0`). [`hook`] hands the redrawn
//! movie to the title. The movie is recognised by its structure, and nothing
//! of it is kept here. Prompts do not follow rebinding; they follow a device
//! change only from the next load of the icon movie (`hook::Pick`), and the
//! title's animated prompts keep their own pictures.
//!
//! With `LARP_PROMPT_ICONS=native` ([`native_requested`]) the movie also
//! gets an icon of its own for each key and mouse source of the title
//! (`KEY_*` = icon `0x100 + virtual key`, `MOUSE_*` = `0x200 + n`; [`native`],
//! [`native_icon`]), and `larp_hle::prompticons` has the title pick them
//! from the action's own sources while the keyboard and mouse are in use;
//! the pad's icons keep the pad's pictures ([`Style::Stock`] or
//! [`Style::PlayStation`]).

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

use larp_core::pad::{
    PadControl, VK_BACK, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_RETURN, VK_RIGHT, VK_TAB, VK_UP,
    fallback_key,
};
use larp_formats::abc::{Abc, Body, Code, SPRITE_ASSET_ANCESTRY};
use larp_formats::gfx::{
    self, Change, Contour, Depth, Edge, Movie, Placement, Point, ShapeBody, Sprite,
};

#[cfg(windows)]
mod font;
#[cfg(windows)]
pub mod hook;
mod mouse;
mod mouse_icons;
#[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "only the Windows hook adds icons"))]
mod native;
mod playstation;

/// What the icon movie's button pictures become.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Key caps of the keys the keyboard's stand-in gamepad binds.
    KeyCaps,
    /// A PlayStation pad's symbols, in the title's own button frames.
    PlayStation,
    /// The title's own pad pictures, unchanged: for the native key icons
    /// ([`native_requested`]), which are added beside them.
    Stock,
}

impl Style {
    /// `movie` redrawn in this style, its lettering from `glyph`.
    #[cfg_attr(
        not(windows),
        expect(dead_code, reason = "only the Windows hook redraws the movie")
    )]
    pub(crate) fn redraw(
        self,
        movie: &[u8],
        glyph: &dyn Fn(char) -> Option<Glyph>,
    ) -> Result<Vec<u8>, Refusal> {
        match self {
            Self::KeyCaps => key_caps(movie, glyph),
            Self::PlayStation => playstation::playstation(movie, glyph),
            Self::Stock => read_icons(movie).map(|_| movie.to_vec()),
        }
    }
}

/// An offset from an image's base to an 8-byte pointer.
#[derive(Debug, Clone, Copy)]
pub struct PointerOffset(pub u32);

/// An offset from an image's base to a function's first instruction.
#[derive(Debug, Clone, Copy)]
pub struct CodeOffset(pub u32);

/// Where a build keeps what the hook needs.
#[derive(Debug, Clone, Copy)]
pub struct HookOffsets {
    /// The pointer through which the UI runtime calls the function that
    /// builds a movie's address from a request.
    pub movie_address_builder: PointerOffset,
    /// The function that assigns C text to a UI runtime string.
    pub string_assign: CodeOffset,
    /// The UI runtime's `ApplicationDomain.getDefinition(name)`, through
    /// which the title's movies look up each icon's class as they show it.
    pub class_lookup: CodeOffset,
    /// Its first instructions, whole, with no relative operand.
    pub class_lookup_entry: &'static [u8],
}

/// The icon numbers and the gamepad controls each one pictures: the
/// numbers in the class names of the icon movie's sprites (Series 1.0.2.1),
/// matched to the pictures the title's own icons show.
const ICONS: &[(u32, &[PadControl])] = {
    use PadControl as C;
    const LEFT: &[PadControl] = &[
        C::LeftStickUp,
        C::LeftStickLeft,
        C::LeftStickDown,
        C::LeftStickRight,
    ];
    const RIGHT: &[PadControl] = &[
        C::RightStickUp,
        C::RightStickLeft,
        C::RightStickDown,
        C::RightStickRight,
    ];
    const PAD: &[PadControl] = &[C::Up, C::Down, C::Left, C::Right];
    &[
        (4, &[C::Up]),
        (5, &[C::Down]),
        (6, &[C::Left]),
        (7, &[C::Right]),
        (8, PAD),
        (9, PAD),
        (10, &[C::Up, C::Down]),
        (11, &[C::Left, C::Right]),
        (12, &[C::LeftStickUp]),
        (13, &[C::LeftStickDown]),
        (14, &[C::LeftStickLeft]),
        (15, &[C::LeftStickRight]),
        (16, &[C::LeftStick]),
        (17, LEFT),
        (18, &[C::LeftStickUp, C::LeftStickDown]),
        (19, &[C::LeftStickLeft, C::LeftStickRight]),
        (20, LEFT),
        (21, &[C::RightStickUp]),
        (22, &[C::RightStickDown]),
        (23, &[C::RightStickLeft]),
        (24, &[C::RightStickRight]),
        (25, &[C::RightStick]),
        (26, RIGHT),
        (27, &[C::RightStickUp, C::RightStickDown]),
        (28, &[C::RightStickLeft, C::RightStickRight]),
        (29, RIGHT),
        (30, &[C::A]),
        (31, &[C::B]),
        (32, &[C::X]),
        (33, &[C::Y]),
        (34, &[C::LeftShoulder]),
        (35, &[C::LeftTrigger]),
        (36, &[C::RightShoulder]),
        (37, &[C::RightTrigger]),
        (38, &[C::Menu]),
        (39, &[C::View]),
        (58, LEFT),
        (59, RIGHT),
    ]
};

/// A movie with fewer icons than this is not the icon movie.
const FEWEST_ICONS: usize = 20;
/// Controls whose icons the icon movie has besides.
const FACE_BUTTONS: [PadControl; 4] = [PadControl::A, PadControl::B, PadControl::X, PadControl::Y];

/// One icon cell: 64 pixels of 20 twips, the size of the title's own icon
/// pictures (Series 1.0.2.1).
const CELL_TWIPS: i32 = 1280;
/// The cap's distance from the cell's edge and its corner radius.
const CAP_MARGIN_TWIPS: i32 = 50;
const CAP_RADIUS_TWIPS: i32 = 220;
/// The label's distance from the cell's edge.
const LABEL_MARGIN_TWIPS: i32 = 250;
/// The tallest a row of a label is drawn: half the cell, so that a letter
/// and a sign of one key are drawn the same height.
const TALLEST_ROW_TWIPS: f64 = 640.0;
/// The distance between a label's two rows, in ems.
const ROW_EMS: f64 = 1.05;
/// The round cap of the mouse's icons and of the stick keys' combined icons,
/// as the title's own round buttons (`Main_Button_17/26/30`, sprites
/// 147/135/20 of `input_icons.gfx`: a white disc 30..1250, a black ring of
/// 60 twips at 0..1280, a black glyph about 510 twips tall): the disc's radius, the
/// ring's inner and outer radii (around the cell's middle).
const ROUND_DISC_TWIPS: i32 = 610;
const ROUND_RING_TWIPS: [i32; 2] = [580, 640];
/// In the round cap: how tall a mouse picture is drawn, and the radius the
/// corners of a label's box stay inside (clear of the ring).
const ROUND_MOUSE_TWIPS: f64 = 620.0;
const ROUND_LABEL_RADIUS_TWIPS: f64 = 500.0;

const WHITE: [u8; 4] = [0xFF; 4];
const BLACK: [u8; 4] = [0, 0, 0, 0xFF];

/// A position in ems, x right; y up from the baseline in a glyph, down from
/// the first row's baseline once placed in a label.
pub(crate) type EmPoint = [f64; 2];

/// A character's outline, outer contours clockwise, and how far the pen
/// moves after it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Glyph {
    pub(crate) contours: Vec<Contour<EmPoint>>,
    pub(crate) advance_ems: f64,
}

/// Stand-ins for the wheel's two turns among the virtual keys of
/// [`use_bound_keys`]: codes Windows reserves and no key sends, so that the
/// bindings can name the wheel where it presses a control.
pub const WHEEL_UP_KEY: u8 = 0x0A;
pub const WHEEL_DOWN_KEY: u8 = 0x0B;

/// The label of a mouse picture ([`mouse`]): the mouse moved.
const MOVE_LABEL: &str = "\u{E108}";

/// Whether the mouse's buttons, wheel and movement are drawn as pictures
/// of a mouse ([`mouse`]), as the PC prompts of the studio's other title
/// show them, or named in text ("LMB"): `LARP_PROMPT_MOUSE_ICONS=0` names
/// them. Read once.
pub fn mouse_icons() -> bool {
    static MOUSE_ICONS: OnceLock<bool> = OnceLock::new();
    *MOUSE_ICONS.get_or_init(|| {
        let value = std::env::var("LARP_PROMPT_MOUSE_ICONS").unwrap_or_default();
        match value.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "on" | "yes" => true,
            "0" | "false" | "off" | "no" => false,
            // Unset: with the native icons only; the key caps of
            // `LARP_PROMPTS=keys` stay as they were.
            _ => native_requested(),
        }
    })
}

/// What a key cap shows for a virtual key; `None` for a key without one.
fn key_label(virtual_key: u8) -> Option<&'static str> {
    key_label_with(virtual_key, false)
}

/// [`key_label`], the mouse drawn as pictures when `mouse_icons`. Mouse
/// buttons (virtual keys 1, 2, 4, 5 and 6), the wheel's stand-ins and the
/// modifiers are there for the mouse and keyboard bindings
/// ([`use_bound_keys`]); the stand-in pad binds none of them.
fn key_label_with(virtual_key: u8, mouse_icons: bool) -> Option<&'static str> {
    const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ";
    const DIGITS: &str = "0123456789";
    Some(match virtual_key {
        0x01 if mouse_icons => "\u{E100}",
        0x02 if mouse_icons => "\u{E101}",
        0x04 if mouse_icons => "\u{E102}",
        0x05 if mouse_icons => "\u{E103}",
        0x06 if mouse_icons => "\u{E104}",
        WHEEL_UP_KEY if mouse_icons => "\u{E105}",
        WHEEL_DOWN_KEY if mouse_icons => "\u{E106}",
        0x01 => "LMB",
        0x02 => "RMB",
        0x04 => "MMB",
        0x05 => "M4",
        0x06 => "M5",
        WHEEL_UP_KEY => "MW\u{2191}",
        WHEEL_DOWN_KEY => "MW\u{2193}",
        VK_BACK => "\u{232B}",
        VK_TAB => "Tab",
        VK_RETURN => "\u{21B5}",
        0x10 | 0xA0 | 0xA1 => "Shift",
        0x11 | 0xA2 | 0xA3 => "Ctrl",
        0x12 | 0xA4 | 0xA5 => "Alt",
        0x14 => "Caps",
        VK_ESCAPE => "Esc",
        0x20 => "Space",
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x23 => "End",
        0x24 => "Home",
        VK_LEFT => "\u{2190}",
        VK_UP => "\u{2191}",
        VK_RIGHT => "\u{2192}",
        VK_DOWN => "\u{2193}",
        0x2D => "Ins",
        0x2E => "Del",
        0x70 => "F1",
        0x71 => "F2",
        0x72 => "F3",
        0x73 => "F4",
        0x74 => "F5",
        0x75 => "F6",
        0x76 => "F7",
        0x77 => "F8",
        0x78 => "F9",
        0x79 => "F10",
        0x7A => "F11",
        0x7B => "F12",
        b'0'..=b'9' => {
            let at = usize::from(virtual_key - b'0');
            DIGITS.get(at..=at)?
        }
        b'A'..=b'Z' => {
            // As the player's keyboard prints it ([`use_printed_letters`]).
            let letter = PRINTED.get().map_or(virtual_key, |p| p[usize::from(virtual_key - b'A')]);
            let at = usize::from(letter.wrapping_sub(b'A'));
            LETTERS.get(at..=at)?
        }
        _ => return None,
    })
}

/// The letter the player's keyboard prints where the US layout has each of A to Z, for
/// the letters read by their place (`larp_core::pad::LETTER_POSITIONS`): on AZERTY the
/// prompt for forward shows Z, the key pressed, not W. Unset: the US letters.
static PRINTED: OnceLock<[u8; 26]> = OnceLock::new();

/// Has the prompts name letters as `printed` gives them (`gameinput::printed_letters`).
/// Called before the hook is placed; `false` when given already.
pub fn use_printed_letters(printed: [u8; 26]) -> bool {
    PRINTED.set(printed).is_ok()
}

/// The keys F1's MOUSE AND KEYBOARD binds to each control (`bindings.ini`),
/// when it is on: the prompts show those in place of the stand-in pad's.
static BOUND_KEYS: OnceLock<Vec<(PadControl, Vec<u8>)>> = OnceLock::new();

/// Has the prompts show `keys` (each control's keys, first choice first)
/// instead of the stand-in pad's. Called before the hook is placed; `false`
/// when keys were given already. Right Stick directions explicitly left empty
/// render as directional mouse-movement vector icons; any other control that
/// none of its keys can name keeps its gamepad picture.
pub fn use_bound_keys(keys: Vec<(PadControl, Vec<u8>)>) -> bool {
    BOUND_KEYS.set(keys).is_ok()
}

#[cfg(test)]
fn input_labels(controls: &[PadControl]) -> Option<Vec<&'static str>> {
    labels_for(BOUND_KEYS.get().map(Vec::as_slice), controls)
}

/// The key a control shows first when it is among the control's bound keys:
/// A confirms, so its prompt names Enter rather than Shift (sprint), which
/// the bindings list before it.
const PREFERRED_KEYS: &[(PadControl, u8)] = &[(PadControl::A, VK_RETURN)];

/// The first virtual key bound to `control` that has a label; without custom
/// bindings, the stand-in pad's key.
fn control_key(bound: Option<&[(PadControl, Vec<u8>)]>, control: PadControl) -> Option<u8> {
    match bound {
        Some(bound) => bound
            .iter()
            .filter(|(bound_to, _)| *bound_to == control)
            .flat_map(|(_, keys)| keys)
            .copied()
            .find(|&key| key_label(key).is_some()),
        None => Some(fallback_key(control)).filter(|&key| key_label(key).is_some()),
    }
}

/// Labels for `controls` with the bound keys given: with them, a control shows
/// the first of its keys that has a label; without, the stand-in pad's key.
fn labels_for(
    bound: Option<&[(PadControl, Vec<u8>)]>,
    controls: &[PadControl],
) -> Option<Vec<&'static str>> {
    controls
        .iter()
        .map(|&control| control_key(bound, control).and_then(key_label))
        .collect()
}

// ---------------------------------------------------------------------------
// Native key icons (`LARP_PROMPT_ICONS=native`).
// ---------------------------------------------------------------------------

static NATIVE_DEFAULT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Sets the default for [`native_requested`] when `LARP_PROMPT_ICONS` is unset or blank.
pub fn set_native_default(on: bool) {
    NATIVE_DEFAULT.store(on, Ordering::Relaxed);
}

/// Whether the icon movie gets icons of its own for the title's key and
/// mouse sources, which `larp_hle::prompticons` has the title pick while
/// the keyboard and mouse are in use: `LARP_PROMPT_ICONS=native`. Read once.
pub fn native_requested() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        let value = std::env::var("LARP_PROMPT_ICONS").unwrap_or_default();
        let trimmed = value.trim().to_ascii_lowercase();
        if trimmed.is_empty() {
            NATIVE_DEFAULT.load(Ordering::Relaxed)
        } else {
            matches!(trimmed.as_str(), "native" | "1" | "on" | "true")
        }
    })
}

/// The first icon number of the keys (`KEY_*`: the virtual key is added)
/// and of the mouse (`MOUSE_*`: the source's place after `MOUSE_LEFT`).
pub const KEY_ICONS: u32 = 0x100;
pub const MOUSE_ICONS: u32 = 0x200;
/// The title's mouse sources: `MOUSE_LEFT` (0x1000) to `MOUSE_Y` (0x100b).
const MOUSE_SOURCE: u32 = 0x1000;
const MOUSE_SOURCES: u32 = 12;
/// The title's pad sources with an icon of one button: `PAD_LUP` to `PAD_START`.
const PAD_SOURCE: u32 = 0x3000;

/// The icon number of a source parameter of the title (`KEY_*` 0..=0xff,
/// `MOUSE_*` 0x1000..=0x100b), whether the movie has it or not.
pub fn native_number(param: u32) -> Option<u32> {
    match param {
        0..=0xFF => Some(KEY_ICONS + param),
        MOUSE_SOURCE..0x100C => Some(MOUSE_ICONS + param - MOUSE_SOURCE),
        _ => None,
    }
}

/// The virtual key (or wheel stand-in) [`key_label_with`] names a mouse
/// source by.
fn mouse_key(param: u32) -> Option<u8> {
    Some(match param {
        0x1000 => 0x01,
        0x1001 => 0x02,
        0x1002 => 0x04,
        0x1003 => 0x05,
        0x1004 => 0x06,
        0x1008 => WHEEL_UP_KEY,
        0x1009 => WHEEL_DOWN_KEY,
        _ => return None,
    })
}

/// The aliases of larp-hle's key routes (`keymap`): virtual keys no
/// keyboard sends, a routed key reaches the mapper as, in the order given;
/// each shows the key it stands for (as 0xE8 shows Esc). Windows' table
/// (learn.microsoft.com "Virtual-Key Codes"): 0x97..=0x9F "Unassigned"
/// (the first nine, as before), 0x3A..=0x40 "Undefined", 0x0E..=0x0F
/// "Unassigned"; the title's key table names none (larp-hle's test
/// `aliases_are_no_real_key`). The one list: larp-hle's `keymap` takes it.
pub const KEY_ALIAS_CODES: [u32; 18] =
    [0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9D, 0x9E, 0x9F, 0x3A, 0x3B, 0x3C, 0x3D, 0x3E, 0x3F, 0x40, 0x0E, 0x0F];
/// The key each alias stands for (0 = not given), by its place in [`KEY_ALIAS_CODES`].
static KEY_ALIASES: [AtomicU32; KEY_ALIAS_CODES.len()] = [const { AtomicU32::new(0) }; KEY_ALIAS_CODES.len()];

fn alias_cell(param: u32) -> Option<&'static AtomicU32> {
    KEY_ALIASES.get(KEY_ALIAS_CODES.iter().position(|&c| c == param)?)
}

/// larp-hle's `keymap` gives an alias: its icon shows `key`.
pub fn set_key_alias(alias: u32, key: u32) {
    if let Some(cell) = alias_cell(alias) {
        cell.store(key, Ordering::Relaxed);
    }
}

fn key_alias(param: u32) -> Option<u32> {
    let cell = alias_cell(param)?;
    match cell.load(Ordering::Relaxed) {
        0 => None,
        key => Some(key),
    }
}

/// What the icon of a source parameter shows: the key's name as a key cap
/// shows it, or a mouse picture ([`mouse_icons`]). `None` for a source
/// without one (the extra mouse buttons 3 to 5, keys without a name).
pub fn native_label(param: u32) -> Option<&'static str> {
    const NUMPAD: [&str; 10] = ["Num0", "Num1", "Num2", "Num3", "Num4", "Num5", "Num6", "Num7", "Num8", "Num9"];
    let mouse = mouse_icons();
    match param {
        0x100A | 0x100B => Some(if mouse { MOVE_LABEL } else { "Mouse" }),
        MOUSE_SOURCE..0x100C => key_label_with(mouse_key(param)?, mouse),
        // Not keys of the title's table: the mouse's virtual keys and the
        // wheel's stand-ins.
        0x01..=0x07 | 0x0A | 0x0B => None,
        0x13 => Some("Pause"),
        0x2C => Some("PrtSc"),
        0x60..=0x69 => NUMPAD.get(usize::try_from(param - 0x60).ok()?).copied(),
        0x6A => Some("Num*"),
        0x6B => Some("Num+"),
        0x6D => Some("Num-"),
        0x6E => Some("Num."),
        0x6F => Some("Num/"),
        0x90 => Some("NumLk"),
        0x91 => Some("ScrLk"),
        0xBA => Some(";"),
        0xBB => Some("="),
        0xBC => Some(","),
        0xBD => Some("-"),
        0xBE => Some("."),
        0xBF => Some("/"),
        0xC0 => Some("`"),
        0xDB => Some("["),
        0xDC => Some("\\"),
        0xDD => Some("]"),
        0xDE => Some("'"),
        0xFD => Some("Num\u{21B5}"),
        // Esc as the pause actions get it outside the menus (larp-hle's
        // `keymap::KEY_ESC_GAME`: an unassigned virtual key).
        0xE8 => Some("Esc"),
        // A routed key (larp-hle `keymap`): the key it stands for.
        _ if key_alias(param).is_some() => native_label(key_alias(param)?),
        0..=0xFF => key_label_with(u8::try_from(param).ok()?, mouse),
        _ => None,
    }
}

/// The native icon numbers the movie was given (bits of `0x100..0x400`:
/// keys, mouse, combined).
static NATIVE_DRAWN: [AtomicU64; 12] = [const { AtomicU64::new(0) }; 12];

fn drawn(number: u32) -> bool {
    drawn_bit(number).is_some_and(|(word, bit)| NATIVE_DRAWN[word].load(Ordering::Relaxed) & bit != 0)
}

/// The first icon number of the combined icons: the keys of one axis
/// action in one cap (`W` over `A S D`, `\u{2190} \u{2192}`, the mouse
/// moved), as the title's own combined pad icons 10 and 11 (`0x22d9860`).
pub const COMBO_ICONS: u32 = 0x300;
const MOST_COMBOS: usize = 0x100;
/// Between the keys of a combined icon.
const THIN_SPACE: char = '\u{2009}';

/// The key sets of the combined icons, each in the order up, left, down,
/// right of the axis it moves (for icon `COMBO_ICONS + index`).
static COMBOS: OnceLock<Vec<Vec<u32>>> = OnceLock::new();

/// The combined icons always drawn: the arrows, WASD, and the mouse moved
/// (`MOUSE_X` with `MOUSE_Y`).
fn default_combos() -> Vec<Vec<u32>> {
    vec![
        vec![0x26, 0x25, 0x28, 0x27],
        vec![0x25, 0x27],
        vec![0x26, 0x28],
        vec![0x57, 0x41, 0x53, 0x44],
        vec![0x41, 0x44],
        vec![0x57, 0x53],
        vec![0x100A, 0x100B],
    ]
}

/// Has the icon movie get a combined icon for each key set too (2 to 4
/// keys in the order up, left, down, right: the axis bindings of the
/// per-action key table), besides the default ones. Called before the movie
/// is drawn; `false` when sets were given already.
pub fn use_native_combos(combos: Vec<Vec<u32>>) -> bool {
    let mut all = default_combos();
    for combo in combos {
        if (2..=4).contains(&combo.len()) && !all.contains(&combo) && all.len() < MOST_COMBOS {
            all.push(combo);
        }
    }
    COMBOS.set(all).is_ok()
}

fn combos() -> &'static [Vec<u32>] {
    COMBOS.get_or_init(default_combos)
}

/// The drawn combined icon whose keys are all among `params` (the one of
/// most keys), with its keys.
pub fn native_combo(params: &[u32]) -> Option<(u32, &'static [u32])> {
    combos()
        .iter()
        .enumerate()
        .filter(|(_, keys)| keys.iter().all(|key| params.contains(key)))
        .filter_map(|(index, keys)| {
            let number = COMBO_ICONS + u32::try_from(index).ok()?;
            drawn(number).then_some((number, keys.as_slice()))
        })
        .max_by_key(|(_, keys)| keys.len())
}

/// The rows a combined icon shows: the mouse moved once; four keys as a
/// cross (up over left, down, right); else one row.
fn combo_rows(texts: &[&str]) -> (Vec<String>, bool) {
    let thin = THIN_SPACE.to_string();
    let mouse_only = texts.iter().flat_map(|text| text.chars()).all(mouse::is_mouse);
    if mouse_only {
        let mut unique: Vec<&str> = Vec::new();
        for text in texts {
            if !unique.contains(text) {
                unique.push(text);
            }
        }
        return (vec![unique.concat()], true);
    }
    match texts {
        [up, rest @ ..] if texts.len() == 4 => (vec![(*up).to_owned(), rest.join(&thin)], false),
        _ => (vec![texts.join(&thin)], false),
    }
}

fn drawn_bit(number: u32) -> Option<(usize, u64)> {
    let at = usize::try_from(number.checked_sub(KEY_ICONS)?).ok()?;
    (at < 64 * NATIVE_DRAWN.len()).then(|| (at / 64, 1u64 << (at % 64)))
}

/// The icon of a source parameter of the title, when the icon movie the
/// title loaded has it ([`native_requested`]).
pub fn native_icon(param: u32) -> Option<u32> {
    let number = native_number(param)?;
    let (word, bit) = drawn_bit(number)?;
    (NATIVE_DRAWN[word].load(Ordering::Relaxed) & bit != 0).then_some(number)
}

/// What a combined or single native icon shows, for the logs (mouse
/// pictures named).
pub fn native_icon_text(number: u32) -> String {
    let name = |param: u32| {
        native_label(param).map_or_else(
            || format!("{param:#x}"),
            |text| if text.chars().all(mouse::is_mouse) { "mouse picture".to_owned() } else { text.to_owned() },
        )
    };
    if number >= COMBO_ICONS {
        let keys = usize::try_from(number - COMBO_ICONS).ok().and_then(|at| combos().get(at));
        return keys.map_or_else(String::new, |keys| keys.iter().map(|&k| name(k)).collect::<Vec<_>>().join(" "));
    }
    let param = if number >= MOUSE_ICONS { MOUSE_SOURCE + number - MOUSE_ICONS } else { number - KEY_ICONS };
    name(param)
}

/// The pad control a pad source parameter of the title (`PAD_LUP` ..
/// `PAD_START`) is (table `0x619d170` of Series 1.0.2.1, study §1.4).
fn pad_control(param: u32) -> Option<PadControl> {
    use PadControl as C;
    const CONTROLS: [PadControl; 16] = [
        C::Up, C::Right, C::Down, C::Left, C::Y, C::B, C::A, C::X,
        C::LeftShoulder, C::LeftTrigger, C::LeftStick, C::RightShoulder, C::RightTrigger, C::RightStick,
        C::View, C::Menu,
    ];
    CONTROLS.get(usize::try_from(param.checked_sub(PAD_SOURCE)?).ok()?).copied()
}

/// The title's source parameter a virtual key of the stand-in pad's binds is.
fn key_param(virtual_key: u8) -> u32 {
    match virtual_key {
        0x01 => 0x1000,
        0x02 => 0x1001,
        0x04 => 0x1002,
        0x05 => 0x1003,
        0x06 => 0x1004,
        WHEEL_UP_KEY => 0x1008,
        WHEEL_DOWN_KEY => 0x1009,
        key => u32::from(key),
    }
}

/// While the stand-in pad still binds keys (until step N5): the icon of the
/// first key it binds to a pad source (preferred key first, as the key caps
/// pick it), when the movie has that icon; with the key's source parameter.
pub fn virtual_pad_icon(pad_param: u32) -> Option<(u32, u32)> {
    let control = pad_control(pad_param)?;
    let keys: Vec<u8> = match BOUND_KEYS.get() {
        Some(bound) => {
            let all = bound
                .iter()
                .filter(|(to, _)| *to == control)
                .flat_map(|(_, keys)| keys.iter().copied())
                .collect::<Vec<_>>();
            PREFERRED_KEYS
                .iter()
                .filter(|&&(wanted, key)| wanted == control && all.contains(&key))
                .map(|&(_, key)| key)
                .chain(all.iter().copied())
                .collect()
        }
        None => vec![fallback_key(control)],
    };
    keys.into_iter()
        .map(key_param)
        .find_map(|param| Some((native_icon(param)?, param)))
}

/// `movie` (the icon movie, as the style drew it) with an icon of its own
/// for each key and mouse source that has a label ([`native_label`]) whose
/// characters `glyph` (or the mouse pictures) has; the count added.
#[cfg_attr(not(any(windows, test)), expect(dead_code, reason = "only the Windows hook adds icons"))]
pub(crate) fn add_native_icons(
    movie: &[u8],
    glyph: &dyn Fn(char) -> Option<Glyph>,
) -> Result<(Vec<u8>, usize), &'static str> {
    let mut asked = HashSet::new();
    let mut glyphs: HashMap<char, Glyph> = HashMap::new();
    glyphs.insert(
        THIN_SPACE,
        Glyph {
            contours: Vec::new(),
            advance_ems: 0.3,
        },
    );
    let mut ask = |text: &str, glyphs: &mut HashMap<char, Glyph>| {
        for character in text.chars() {
            if asked.insert(character) {
                let found = if mouse::is_mouse(character) { mouse::glyph(character) } else { glyph(character) };
                if let Some(found) = found {
                    glyphs.insert(character, found);
                }
            }
        }
    };
    let mut icons = Vec::new();
    for param in (0..=0xFF).chain(MOUSE_SOURCE..MOUSE_SOURCE + MOUSE_SOURCES) {
        let (Some(number), Some(text)) = (native_number(param), native_label(param)) else {
            continue;
        };
        ask(text, &mut glyphs);
        // A mouse picture is round (the title's stick and face buttons); a
        // key keeps its square cap.
        let round = text.chars().all(mouse::is_mouse);
        let Some(label) = label_in(&[text], &glyphs, round) else {
            continue;
        };
        icons.push(capped(number, round, label));
    }
    for (index, keys) in combos().iter().enumerate() {
        let Some(texts) = keys.iter().map(|&key| native_label(key)).collect::<Option<Vec<&str>>>() else {
            continue;
        };
        let (rows, mouse_only) = combo_rows(&texts);
        for row in &rows {
            ask(row, &mut glyphs);
        }
        let round = round_combo(index, keys, mouse_only);
        let (Ok(index), Some(label)) = (u32::try_from(index), label_rows(&rows, &glyphs, mouse_only, round)) else {
            continue;
        };
        icons.push(capped(COMBO_ICONS + index, round, label));
    }
    let (out, added) = native::add_icons(movie, &icons)?;
    for number in &added {
        if let Some((word, bit)) = drawn_bit(*number) {
            NATIVE_DRAWN[word].fetch_or(bit, Ordering::Relaxed);
        }
    }
    Ok((out, added.len()))
}

/// Whether a combined icon gets the round cap: the mouse moved (`0x306`),
/// and the four keys of a whole stick other than the arrows (`0x303` WASD,
/// and a stick the user moved to other keys: what the stick minigames' HUD
/// shows for the left stick, larp-hle's `prompticons`). The arrows and the
/// two-key halves keep the keys' square.
fn round_combo(index: usize, keys: &[u32], mouse_only: bool) -> bool {
    mouse_only || (keys.len() == 4 && index != 0)
}

/// A new icon: the white cap (round or square) under the black label, the
/// round one with the title's black ring in the label's shape.
fn capped(number: u32, round: bool, label: Vec<Contour>) -> native::NewIcon {
    if round {
        let mut black = round_ring();
        black.extend(label);
        native::NewIcon {
            number,
            cap: vec![circle(ROUND_DISC_TWIPS, true)],
            label: black,
        }
    } else {
        native::NewIcon {
            number,
            cap: vec![cap()],
            label,
        }
    }
}

/// A circle round the cell's middle, of 8 quadratic arcs: clockwise on the
/// screen (y down) for a filled contour, the other way for a hole.
fn circle(radius: i32, clockwise: bool) -> Contour {
    let middle = f64::from(CELL_TWIPS) / 2.0;
    let r = f64::from(radius);
    // The control point of a 45-degree arc: on its middle line, at r / cos 22.5.
    let reach = r / std::f64::consts::FRAC_PI_8.cos();
    // Inside the cell by construction, so the conversion keeps the value.
    #[expect(clippy::cast_possible_truncation, reason = "a position inside one icon cell")]
    let at = |radius: f64, angle: f64| Point {
        x: (middle + radius * angle.cos()).round() as i32,
        y: (middle + radius * angle.sin()).round() as i32,
    };
    let step = if clockwise { std::f64::consts::FRAC_PI_4 } else { -std::f64::consts::FRAC_PI_4 };
    let start = at(r, 0.0);
    let mut edges: Vec<Edge> = (0..8)
        .map(|k| {
            let from = f64::from(k) * step;
            Edge::Curve {
                control: at(reach, from + step / 2.0),
                to: at(r, from + step),
            }
        })
        .collect();
    // The last arc ends exactly where the circle starts (closed).
    if let Some(Edge::Curve { to, .. }) = edges.last_mut() {
        *to = start;
    }
    Contour { start, edges }
}

/// The title's black ring of the round buttons: the outer circle filled,
/// the inner one a hole.
fn round_ring() -> Vec<Contour> {
    let [inner, outer] = ROUND_RING_TWIPS;
    vec![circle(outer, true), circle(inner, false)]
}

/// What one slot of a multi-control prompt renders as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SlotInput {
    Mouse(mouse_icons::MouseButton),
    Key(&'static str),
}

/// Split layout for a multi-control prompt icon so controls render as separate
/// keycaps or vector mouse icons instead of concatenating into a single label
/// (such as `XM4` or `TAlt`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MultiLayout {
    /// Two separated items side by side: left, then right.
    Horizontal2([SlotInput; 2]),
    /// Two separated items stacked vertically: top, then bottom.
    Vertical2([SlotInput; 2]),
    /// Inverted-T 4-way cluster: `up` centred above `left`, `down`, `right`.
    FourWay {
        up: SlotInput,
        left: SlotInput,
        down: SlotInput,
        right: SlotInput,
    },
}

impl MultiLayout {
    fn slots(&self) -> Vec<(SlotInput, [f64; 4])> {
        match *self {
            Self::Horizontal2([left, right]) => {
                // Spans -110..=1390 (narrower than PlayStation Touchpad's -128..=1408)
                // with a 100-twip centre gap (590..=690).
                let slot_box = |input: SlotInput, x0: f64, x1: f64| match input {
                    SlotInput::Mouse(_) => [x0, 140.0, x1, 1140.0],
                    SlotInput::Key(_) => [x0, 210.0, x1, 1070.0],
                };
                vec![
                    (left, slot_box(left, -110.0, 590.0)),
                    (right, slot_box(right, 690.0, 1390.0)),
                ]
            }
            Self::Vertical2([top, bottom]) => {
                // Stacked cleanly inside 20..=1260 with a 96-twip vertical gap (592..=688).
                let slot_box = |input: SlotInput, y0: f64, y1: f64| match input {
                    SlotInput::Mouse(_) => [260.0, y0 - 8.0, 1020.0, y1 + 8.0],
                    SlotInput::Key(text) => {
                        let width = match text.chars().count() {
                            0..=1 => 640.0,
                            2 => 860.0,
                            3 => 1020.0,
                            _ => 1180.0,
                        };
                        [640.0 - width / 2.0, y0, 640.0 + width / 2.0, y1]
                    }
                };
                vec![
                    (top, slot_box(top, 20.0, 592.0)),
                    (bottom, slot_box(bottom, 688.0, 1260.0)),
                ]
            }
            Self::FourWay {
                up,
                left,
                down,
                right,
            } => {
                // Inverted-T cluster across -140..=1420 (width 1560), vertical 20..=1260.
                const LEFT_EDGE: f64 = -140.0;
                const RIGHT_EDGE: f64 = 1420.0;
                const GAP_X: f64 = 64.0;
                let weight = |input: SlotInput| match input {
                    SlotInput::Mouse(_) => 1.04,
                    SlotInput::Key(text) => match text.chars().count() {
                        0..=1 => 1.0,
                        2 => 1.16,
                        _ => 1.30,
                    },
                };
                let (wl, wd, wr) = (weight(left), weight(down), weight(right));
                let avail = (RIGHT_EDGE - LEFT_EDGE) - 2.0 * GAP_X;
                let unit = avail / (wl + wd + wr);
                let (bw_l, bw_d, bw_r) = (wl * unit, wd * unit, wr * unit);
                let x_l0 = LEFT_EDGE;
                let x_l1 = x_l0 + bw_l;
                let x_d0 = x_l1 + GAP_X;
                let x_d1 = x_d0 + bw_d;
                let x_r0 = x_d1 + GAP_X;
                let x_r1 = x_r0 + bw_r;
                let up_cx = 0.5 * (x_d0 + x_d1);
                let bw_u = match up {
                    SlotInput::Mouse(_) => 500.0,
                    SlotInput::Key(text) => match text.chars().count() {
                        0..=1 => 500.0,
                        2 => 600.0,
                        _ => 720.0,
                    },
                };
                let row1_box = |input: SlotInput, x0: f64, x1: f64| match input {
                    SlotInput::Mouse(_) => [x0, 10.0, x1, 606.0],
                    SlotInput::Key(_) => [x0, 20.0, x1, 596.0],
                };
                let row2_box = |input: SlotInput, x0: f64, x1: f64| match input {
                    SlotInput::Mouse(_) => [x0, 670.0, x1, 1274.0],
                    SlotInput::Key(_) => [x0, 684.0, x1, 1260.0],
                };
                vec![
                    (up, row1_box(up, up_cx - bw_u / 2.0, up_cx + bw_u / 2.0)),
                    (left, row2_box(left, x_l0, x_l1)),
                    (down, row2_box(down, x_d0, x_d1)),
                    (right, row2_box(right, x_r0, x_r1)),
                ]
            }
        }
    }

    fn key_labels(&self) -> impl Iterator<Item = &'static str> {
        let items: [Option<SlotInput>; 4] = match *self {
            Self::Horizontal2([a, b]) | Self::Vertical2([a, b]) => [Some(a), Some(b), None, None],
            Self::FourWay {
                up,
                left,
                down,
                right,
            } => [Some(up), Some(left), Some(down), Some(right)],
        };
        items.into_iter().flatten().filter_map(|slot| match slot {
            SlotInput::Key(text) => Some(text),
            SlotInput::Mouse(_) => None,
        })
    }
}

fn resolve_slot(
    bound: Option<&[(PadControl, Vec<u8>)]>,
    control: PadControl,
) -> Option<SlotInput> {
    let vk = control_key(bound, control)?;
    if let Some(button) = mouse_icons::MouseButton::from_virtual_key(vk) {
        Some(SlotInput::Mouse(button))
    } else {
        Some(SlotInput::Key(key_label(vk)?))
    }
}

/// Resolves a multi-control prompt (`controls.len() >= 2`) into its split
/// directional layout, mapping both `PAD` (`[Up, Down, Left, Right]`) and
/// stick groups (`[Up, Left, Down, Right]`) onto physical directions.
fn multi_layout_for(
    bound: Option<&[(PadControl, Vec<u8>)]>,
    controls: &[PadControl],
) -> Option<MultiLayout> {
    use PadControl as C;
    match controls {
        [a, b] => {
            let sa = resolve_slot(bound, *a)?;
            let sb = resolve_slot(bound, *b)?;
            let vertical = matches!(
                (a, b),
                (C::Up, C::Down)
                    | (C::LeftStickUp, C::LeftStickDown)
                    | (C::RightStickUp, C::RightStickDown)
            );
            Some(if vertical {
                MultiLayout::Vertical2([sa, sb])
            } else {
                MultiLayout::Horizontal2([sa, sb])
            })
        }
        [_, _, _, _] => {
            let (mut up, mut left, mut down, mut right) = (None, None, None, None);
            for &control in controls {
                let slot = resolve_slot(bound, control)?;
                match control {
                    C::Up | C::LeftStickUp | C::RightStickUp => up = Some(slot),
                    C::Left | C::LeftStickLeft | C::RightStickLeft => left = Some(slot),
                    C::Down | C::LeftStickDown | C::RightStickDown => down = Some(slot),
                    C::Right | C::LeftStickRight | C::RightStickRight => right = Some(slot),
                    _ => return None,
                }
            }
            Some(MultiLayout::FourWay {
                up: up?,
                left: left?,
                down: down?,
                right: right?,
            })
        }
        _ => None,
    }
}

/// When an icon pictures a single control bound to a mouse button (`0x01`,
/// `0x02`, `0x04`, `0x05`, `0x06`), returns that button for vector mouse icon
/// rendering instead of a text keycap.
fn mouse_button_for(
    bound: Option<&[(PadControl, Vec<u8>)]>,
    controls: &[PadControl],
) -> Option<mouse_icons::MouseButton> {
    let &[control] = controls else {
        return None;
    };
    control_key(bound, control).and_then(mouse_icons::MouseButton::from_virtual_key)
}

/// When KB/M bindings explicitly leave directional Right Stick entries empty
/// (e.g. `right_stick_up..right = none`), returns the matching directional
/// vector mouse-movement icon so no gamepad `(R)` glyph leaks through.
fn mouse_move_for(
    bound: Option<&[(PadControl, Vec<u8>)]>,
    controls: &[PadControl],
) -> Option<mouse_icons::MouseMove> {
    use PadControl as C;
    use mouse_icons::MouseMove;

    let bound = bound?;
    let explicitly_unbound = controls.iter().all(|&c| {
        bound
            .iter()
            .find(|(ctrl, _)| *ctrl == c)
            .is_some_and(|(_, keys)| keys.is_empty())
    });
    if !explicitly_unbound {
        return None;
    }
    Some(match controls {
        [C::RightStickUp] => MouseMove::Up,
        [C::RightStickDown] => MouseMove::Down,
        [C::RightStickLeft] => MouseMove::Left,
        [C::RightStickRight] => MouseMove::Right,
        [C::RightStickUp, C::RightStickDown] => MouseMove::Vertical,
        [C::RightStickLeft, C::RightStickRight] => MouseMove::Horizontal,
        [
            C::RightStickUp,
            C::RightStickLeft,
            C::RightStickDown,
            C::RightStickRight,
        ] => MouseMove::All,
        _ => return None,
    })
}

/// A rounded key cap filling `box_twips = [left, top, right, bottom]`, clockwise.
#[expect(
    clippy::cast_possible_truncation,
    reason = "keycap bounds stay within GFx icon coordinates"
)]
fn cap_in_box([left, top, right, bottom]: [f64; 4]) -> Contour {
    let (low_x, high_x) = (left.round() as i32, right.round() as i32);
    let (low_y, high_y) = (top.round() as i32, bottom.round() as i32);
    let radius = (((high_x - low_x).min(high_y - low_y) as f64) * 0.21)
        .round()
        .max(1.0) as i32;
    let radius = radius.min((high_x - low_x) / 2 - 1).min((high_y - low_y) / 2 - 1);
    let point = |x, y| Point { x, y };
    let corner = |cx, cy, x, y| Edge::Curve {
        control: point(cx, cy),
        to: point(x, y),
    };
    Contour {
        start: point(low_x + radius, low_y),
        edges: vec![
            Edge::Line(point(high_x - radius, low_y)),
            corner(high_x, low_y, high_x, low_y + radius),
            Edge::Line(point(high_x, high_y - radius)),
            corner(high_x, high_y, high_x - radius, high_y),
            Edge::Line(point(low_x + radius, high_y)),
            corner(low_x, high_y, low_x, high_y - radius),
            Edge::Line(point(low_x, low_y + radius)),
            corner(low_x, low_y, low_x + radius, low_y),
        ],
    }
}

/// One key's text label fitted and centred inside `box_twips = [left, top, right, bottom]`.
fn label_in_box(
    text: &str,
    glyphs: &HashMap<char, Glyph>,
    [left, top, right, bottom]: [f64; 4],
) -> Option<Vec<Contour>> {
    let mut contours: Vec<Contour<EmPoint>> = Vec::new();
    let mut pen = 0.0;
    for character in text.chars() {
        let glyph = glyphs.get(&character)?;
        let place = |[x, y]: EmPoint| [x + pen, -y];
        contours.extend(glyph.contours.iter().map(|contour| contour.map(place)));
        pen += glyph.advance_ems;
    }
    let (min_x, max_x, min_y, max_y) = contours.iter().flat_map(Contour::points).fold(
        (f64::MAX, f64::MIN, f64::MAX, f64::MIN),
        |(lx, hx, ly, hy), [x, y]| (lx.min(x), hx.max(x), ly.min(y), hy.max(y)),
    );
    let (width, height) = (max_x - min_x, max_y - min_y);
    if !(width > 0.0 && height > 0.0) {
        return None;
    }
    let (bw, bh) = (right - left, bottom - top);
    let pad_x = (bw * 0.14).min(bh * 0.18);
    let pad_y = bh * 0.16;
    let room_w = (bw - 2.0 * pad_x).max(1.0);
    let room_h = (bh - 2.0 * pad_y).max(1.0);
    let scale = (room_w / width).min(room_h / height);
    let (cx, cy) = (0.5 * (left + right), 0.5 * (top + bottom));
    let (mx, my) = (0.5 * (min_x + max_x), 0.5 * (min_y + max_y));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "label coordinates stay within GFx icon coordinates"
    )]
    let twips = |[x, y]: EmPoint| Point {
        x: (cx + (x - mx) * scale).round() as i32,
        y: (cy + (y - my) * scale).round() as i32,
    };
    Some(
        contours
            .iter()
            .map(|contour| {
                let mut mapped = contour.map(twips);
                if let Some(last) = mapped.edges.last_mut() {
                    match last {
                        Edge::Line(to) => *to = mapped.start,
                        Edge::Curve { to, .. } => *to = mapped.start,
                    }
                }
                mapped
            })
            .collect(),
    )
}

/// Renders a split multi-control prompt (`Horizontal2`, `Vertical2`, or `FourWay`)
/// into `shapes` (back to front). Returns `None` if fewer than 2 shapes are
/// available or any keyboard glyph is missing.
fn render_multi_icon(
    layout: MultiLayout,
    shapes: &[u16],
    glyphs: &HashMap<char, Glyph>,
) -> Option<Vec<ShapeBody>> {
    let slots = layout.slots();
    // Resolve every keyboard label up front so a missing glyph leaves the icon untouched.
    let mut key_labels_out: Vec<Option<Vec<Contour>>> = Vec::with_capacity(slots.len());
    let mut has_mouse = false;
    for &(slot, rect) in &slots {
        match slot {
            SlotInput::Key(text) => key_labels_out.push(Some(label_in_box(text, glyphs, rect)?)),
            SlotInput::Mouse(_) => {
                has_mouse = true;
                key_labels_out.push(None);
            }
        }
    }

    if !has_mouse {
        let [back, front, ref rest @ ..] = *shapes else {
            return None;
        };
        let mut caps = Vec::with_capacity(slots.len());
        let mut labels = Vec::new();
        for ((_, rect), label_contours) in slots.iter().zip(key_labels_out) {
            caps.push(cap_in_box(*rect));
            if let Some(contours) = label_contours {
                labels.extend(contours);
            }
        }
        let mut bodies = Vec::with_capacity(shapes.len());
        bodies.push(gfx::shape(back, WHITE, &caps)?);
        bodies.push(gfx::shape(front, BLACK, &labels)?);
        for &extra in rest {
            bodies.push(gfx::shape(extra, BLACK, &[])?);
        }
        return Some(bodies);
    }

    // Mixed keycap + mouse (or multi-mouse) icon.
    match *shapes {
        [white_id, black_id, pink_id, ref rest @ ..] => {
            let mut white_contours = Vec::new();
            let mut black_contours = Vec::new();
            let mut pink_contours = Vec::new();
            for (&(slot, rect), label_contours) in slots.iter().zip(key_labels_out) {
                match slot {
                    SlotInput::Key(_) => {
                        white_contours.push(cap_in_box(rect));
                        if let Some(contours) = label_contours {
                            black_contours.extend(contours);
                        }
                    }
                    SlotInput::Mouse(button) => {
                        let comp = mouse_icons::composite_in_box(button, rect);
                        white_contours.extend(comp.white_underlay);
                        black_contours.extend(comp.black_frame);
                        pink_contours.extend(comp.active_pink);
                    }
                }
            }
            let mut bodies = Vec::with_capacity(shapes.len());
            bodies.push(gfx::shape(white_id, WHITE, &white_contours)?);
            bodies.push(gfx::shape(black_id, BLACK, &black_contours)?);
            bodies.push(gfx::shape(pink_id, mouse_icons::ACCENT_PINK, &pink_contours)?);
            for &extra in rest {
                bodies.push(gfx::shape(extra, BLACK, &[])?);
            }
            Some(bodies)
        }
        [white_id, pink_id] => {
            // 2-shape fallback: punch keyboard letters as CCW cutouts out of their
            // white keycaps and draw disjoint white mouse panels + accent active button.
            let mut white_contours = Vec::new();
            let mut pink_contours = Vec::new();
            for (&(slot, rect), label_contours) in slots.iter().zip(key_labels_out) {
                match slot {
                    SlotInput::Key(_) => {
                        white_contours.push(cap_in_box(rect));
                        if let Some(contours) = label_contours {
                            white_contours
                                .extend(contours.iter().map(mouse_icons::reverse_point_contour));
                        }
                    }
                    SlotInput::Mouse(button) => {
                        let comp = mouse_icons::composite_in_box(button, rect);
                        white_contours.extend(comp.white_inactive);
                        pink_contours.extend(comp.active_pink);
                    }
                }
            }
            Some(vec![
                gfx::shape(white_id, WHITE, &white_contours)?,
                gfx::shape(pink_id, mouse_icons::ACCENT_PINK, &pink_contours)?,
            ])
        }
        _ => None,
    }
}

/// The key cap: a rounded square, clockwise.
fn cap() -> Contour {
    let (low, high) = (CAP_MARGIN_TWIPS, CELL_TWIPS - CAP_MARGIN_TWIPS);
    let (near, far) = (low + CAP_RADIUS_TWIPS, high - CAP_RADIUS_TWIPS);
    let point = |x, y| Point { x, y };
    let corner = |cx, cy, x, y| Edge::Curve {
        control: point(cx, cy),
        to: point(x, y),
    };
    Contour {
        start: point(near, low),
        edges: vec![
            Edge::Line(point(far, low)),
            corner(high, low, high, near),
            Edge::Line(point(high, far)),
            corner(high, high, far, high),
            Edge::Line(point(near, high)),
            corner(low, high, low, far),
            Edge::Line(point(low, near)),
            corner(low, low, near, low),
        ],
    }
}

/// The labels of `keys` placed in the cell, from `glyphs`: in one row, or
/// in two rows of two keys for four. `None` when a character has no glyph.
fn label(keys: &[&str], glyphs: &HashMap<char, Glyph>) -> Option<Vec<Contour>> {
    label_in(keys, glyphs, false)
}

/// [`label`], for the `round` cap ([`capped`]) or the square one.
fn label_in(keys: &[&str], glyphs: &HashMap<char, Glyph>, round: bool) -> Option<Vec<Contour>> {
    let rows: Vec<String> = if keys.len() == 4 {
        keys.chunks(2).map(<[&str]>::concat).collect()
    } else {
        vec![keys.concat()]
    };
    // A label of mouse pictures alone fills the room: no letter beside it
    // to match.
    let mouse_only = keys.iter().flat_map(|key| key.chars()).all(mouse::is_mouse);
    label_rows(&rows, glyphs, mouse_only, round)
}

/// `rows` of text placed in the cell, each row centred, from `glyphs`; as
/// large as the room allows when `mouse_only`, else no taller than
/// [`TALLEST_ROW_TWIPS`] a row. In the `round` cap the mouse is
/// [`ROUND_MOUSE_TWIPS`] tall and the label's box stays inside
/// [`ROUND_LABEL_RADIUS_TWIPS`]. `None` when a character has no glyph.
fn label_rows(rows: &[String], glyphs: &HashMap<char, Glyph>, mouse_only: bool, round: bool) -> Option<Vec<Contour>> {
    // Each row's contours, x from the row's start, y down from the first
    // row's baseline.
    let mut placed: Vec<Vec<Contour<EmPoint>>> = Vec::new();
    let mut down = 0.0;
    for row in rows {
        let mut contours = Vec::new();
        let mut pen = 0.0;
        for character in row.chars() {
            let glyph = glyphs.get(&character)?;
            let place = |[x, y]: EmPoint| [x + pen, down - y];
            contours.extend(glyph.contours.iter().map(|contour| contour.map(place)));
            pen += glyph.advance_ems;
        }
        placed.push(contours);
        down += ROW_EMS;
    }
    let extent = |contours: &[Contour<EmPoint>], axis: usize| {
        contours
            .iter()
            .flat_map(Contour::points)
            .fold((f64::MAX, f64::MIN), |(low, high), point| {
                (low.min(point[axis]), high.max(point[axis]))
            })
    };
    let widths: Vec<(f64, f64)> = placed.iter().map(|row| extent(row, 0)).collect();
    let heights: Vec<(f64, f64)> = placed.iter().map(|row| extent(row, 1)).collect();
    let widest = widths
        .iter()
        .map(|(low, high)| high - low)
        .fold(0.0, f64::max);
    let tallest_row = heights
        .iter()
        .map(|(low, high)| high - low)
        .fold(0.0, f64::max);
    let (top, bottom) = heights
        .iter()
        .fold((f64::MAX, f64::MIN), |(low, high), &(a, b)| {
            (low.min(a), high.max(b))
        });
    if !(widest > 0.0 && tallest_row > 0.0) {
        return None;
    }
    let room = f64::from(CELL_TWIPS - 2 * LABEL_MARGIN_TWIPS);
    let tallest = match (mouse_only, round) {
        (true, true) => ROUND_MOUSE_TWIPS,
        (true, false) => room,
        (false, _) => TALLEST_ROW_TWIPS,
    };
    let mut scale = (room / widest)
        .min(room / (bottom - top))
        .min(tallest / tallest_row);
    if round {
        // The box's corners inside the ring.
        scale = scale.min(ROUND_LABEL_RADIUS_TWIPS / (widest / 2.0).hypot((bottom - top) / 2.0));
    }
    let middle = f64::from(CELL_TWIPS) / 2.0;
    let mut contours = Vec::new();
    for (row, (low, high)) in placed.iter().zip(&widths) {
        // Inside the cell by construction, so the conversion keeps the value.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a position inside one icon cell"
        )]
        let twips = |[x, y]: EmPoint| Point {
            x: (middle + (x - (low + high) / 2.0) * scale).round() as i32,
            y: (middle + (y - (top + bottom) / 2.0) * scale).round() as i32,
        };
        contours.extend(row.iter().map(|contour| contour.map(twips)));
    }
    Some(contours)
}

/// The icon number a class name ends in, after its last `_`.
fn icon_number(name: &[u8]) -> Option<u32> {
    let digits = name.get(name.iter().rposition(|&byte| byte == b'_')? + 1..)?;
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(digits).ok()?.parse().ok()
}

/// The shapes a sprite places, back to front, when it is one still frame of
/// placements; `None` when it changes over time or masks.
fn still_shapes(sprite: &Sprite) -> Option<Vec<u16>> {
    let mut placed: Vec<(Depth, u16)> = sprite
        .placements
        .iter()
        .map(|placement| match placement.change {
            Change::Place(character) if placement.frame == 0 => Some((placement.depth, character)),
            Change::Place(_)
            | Change::Mask(_)
            | Change::Replace(_)
            | Change::Modify
            | Change::Remove
            | Change::Unread => None,
        })
        .collect::<Option<_>>()?;
    placed.sort_unstable();
    if placed.windows(2).any(|pair| pair[0].0 == pair[1].0) {
        return None;
    }
    Some(placed.into_iter().map(|(_, shape)| shape).collect())
}

/// The controls an icon number pictures.
fn controls(number: u32) -> Option<&'static [PadControl]> {
    ICONS
        .iter()
        .find(|(known, _)| *known == number)
        .map(|(_, controls)| *controls)
}

/// How many times each character is placed, anywhere in a movie. `None`
/// when a placement does not say what it places.
fn uses(sprites: &[Sprite], timeline: &[Placement]) -> Option<HashMap<u16, u32>> {
    let mut uses = HashMap::new();
    let placements = sprites
        .iter()
        .flat_map(|sprite| &sprite.placements)
        .chain(timeline);
    for placement in placements {
        match placement.change {
            Change::Place(character) | Change::Mask(character) | Change::Replace(character) => {
                *uses.entry(character).or_insert(0) += 1;
            }
            Change::Modify | Change::Remove => {}
            Change::Unread => return None,
        }
    }
    Some(uses)
}

/// Why a movie was not redrawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// It is not the icon movie.
    NotIconMovie,
    /// It is the icon movie, but it places something this module cannot read.
    Unreadable,
    /// It is the icon movie, but no icon of it could be drawn: a glyph is
    /// missing, or a shape is drawn elsewhere too.
    NothingDrawn,
}

/// The icon movie, read: the movie, and each icon that may be drawn anew,
/// as its number and its shapes back to front. An icon is left out when a
/// shape of it is drawn elsewhere too, or is not one shape this module
/// writes.
struct Icons<'a> {
    movie: Movie<'a>,
    icons: Vec<(u32, Vec<u16>)>,
}

/// Reads `movie` as the icon movie.
fn read_icons(movie: &[u8]) -> Result<Icons<'_>, Refusal> {
    let movie = Movie::parse(movie).ok_or(Refusal::NotIconMovie)?;
    // The class table first: it alone tells most movies apart. The first
    // class of each known number names that icon's sprite.
    let mut numbers = HashSet::new();
    let mut wanted: HashMap<u16, u32> = HashMap::new();
    for (sprite, name) in movie.classes().ok_or(Refusal::NotIconMovie)? {
        let Some(number) = icon_number(name).filter(|&n| controls(n).is_some()) else {
            continue;
        };
        if numbers.insert(number) {
            wanted.entry(sprite).or_insert(number);
        }
    }
    let has_icon = |button: PadControl| {
        ICONS
            .iter()
            .any(|&(number, controls)| controls == [button] && numbers.contains(&number))
    };
    if numbers.len() < FEWEST_ICONS || !FACE_BUTTONS.into_iter().all(has_icon) {
        return Err(Refusal::NotIconMovie);
    }
    if movie.defines_buttons() {
        return Err(Refusal::Unreadable);
    }
    let sprites = movie.sprites().ok_or(Refusal::Unreadable)?;
    let timeline = movie.timeline().ok_or(Refusal::Unreadable)?;
    let uses = uses(&sprites, &timeline).ok_or(Refusal::Unreadable)?;
    let mut icons: Vec<(u32, Vec<u16>)> = sprites
        .iter()
        .filter_map(|sprite| Some((wanted.remove(&sprite.id)?, still_shapes(sprite)?)))
        .collect();
    if icons.iter().filter(|(_, shapes)| shapes.len() >= 2).count() < FEWEST_ICONS {
        return Err(Refusal::NotIconMovie);
    }
    let definitions = movie.shape_counts();
    icons.retain(|(_, shapes)| {
        shapes
            .iter()
            .all(|shape| uses.get(shape) == Some(&1) && definitions.get(shape) == Some(&1))
    });
    Ok(Icons { movie, icons })
}

/// `movie` with each known icon drawn as a key cap, labelled with `glyph`'s
/// outlines, and the mouse pictures' own ([`mouse::glyph`]).
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows hook draws key caps")
)]
pub(crate) fn key_caps(
    movie: &[u8],
    glyph: &dyn Fn(char) -> Option<Glyph>,
) -> Result<Vec<u8>, Refusal> {
    key_caps_with_bound(movie, BOUND_KEYS.get().map(Vec::as_slice), glyph)
}

fn key_caps_with_bound(
    movie: &[u8],
    bound: Option<&[(PadControl, Vec<u8>)]>,
    glyph: &dyn Fn(char) -> Option<Glyph>,
) -> Result<Vec<u8>, Refusal> {
    let Icons { movie, icons } = read_icons(movie)?;
    // The font is asked for each character once; vector mouse icons need no glyphs.
    let mut asked = HashSet::new();
    let mut glyphs: HashMap<char, Glyph> = HashMap::new();
    for &(number, _) in &icons {
        let Some(icon_controls) = controls(number) else {
            continue;
        };
        if icon_controls.len() == 1 {
            if mouse_button_for(bound, icon_controls).is_some() {
                continue;
            }
            let Some(keys) = labels_for(bound, icon_controls) else {
                continue;
            };
            for character in keys.into_iter().flat_map(str::chars) {
                if asked.insert(character)
                    && let Some(found) = glyph(character)
                {
                    glyphs.insert(character, found);
                }
            }
        } else if let Some(layout) = multi_layout_for(bound, icon_controls) {
            for character in layout.key_labels().flat_map(str::chars) {
                if asked.insert(character)
                    && let Some(found) = glyph(character)
                {
                    glyphs.insert(character, found);
                }
            }
        }
    }
    let mut bodies: Vec<ShapeBody> = Vec::new();
    for (number, shapes) in &icons {
        let Some(icon_controls) = controls(*number) else {
            continue;
        };
        if icon_controls.len() >= 2 {
            if let Some(layout) = multi_layout_for(bound, icon_controls) {
                if let Some(multi_bodies) = render_multi_icon(layout, shapes, &glyphs) {
                    bodies.extend(multi_bodies);
                }
            } else if let Some(dir) = mouse_move_for(bound, icon_controls)
                && let Some(move_bodies) = mouse_icons::render_mouse_move_icon(dir, shapes)
            {
                bodies.extend(move_bodies);
            }
            continue;
        }
        if let Some(button) = mouse_button_for(bound, icon_controls) {
            if let Some(mouse_bodies) = mouse_icons::render_mouse_icon(button, shapes) {
                bodies.extend(mouse_bodies);
            }
            continue;
        }
        // The back shape becomes the cap, the next one the label, and any
        // further ones nothing.
        let [back, front, rest @ ..] = shapes.as_slice() else {
            continue;
        };
        let Some(keys) = labels_for(bound, icon_controls) else {
            if let Some(dir) = mouse_move_for(bound, icon_controls)
                && let Some(move_bodies) = mouse_icons::render_mouse_move_icon(dir, shapes)
            {
                bodies.extend(move_bodies);
            }
            continue;
        };
        let Some(label) = label(&keys, &glyphs).and_then(|label| gfx::shape(*front, BLACK, &label))
        else {
            continue;
        };
        // Fill style 0, as the title's own shapes have it: with the cap's
        // colour as style 1, the first screen stayed black in one run.
        bodies.push(gfx::shape(*back, WHITE, &[cap()]).ok_or(Refusal::Unreadable)?);
        bodies.push(label);
        for &shape in rest {
            bodies.push(gfx::shape(shape, BLACK, &[]).ok_or(Refusal::Unreadable)?);
        }
    }
    if bodies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    movie.replace_shapes(&bodies).ok_or(Refusal::Unreadable)
}

/// The start of the class name of each icon of the title's icon movie; the
/// icon number follows it.
pub(crate) const ICON_CLASS: &[u8] = b"platform_xbsx.input_icons.Main_Button_";

/// The package prefix the icon classes of a look are copied under, in
/// place of `platform_xbsx`: `None` for the title's own Xbox pictures.
pub(crate) fn alternate_platform(style: Option<Style>) -> &'static [u8] {
    match style {
        None | Some(Style::Stock) => b"platform_xbox",
        Some(Style::KeyCaps) => b"platform_keys",
        Some(Style::PlayStation) => b"platform_ps5x",
    }
}

/// The looks in the order of [`LOOK_MARKERS`].
pub(crate) const LOOKS: [Option<Style>; 3] = [None, Some(Style::KeyCaps), Some(Style::PlayStation)];

/// The package prefix of the live icon classes, which show every look and
/// keep showing the one picked now.
pub(crate) const LIVE_PLATFORM: &[u8] = b"platform_live";

/// The class a live icon looks up each frame; the lookup hook answers it
/// with the marker of the look picked now ([`LOOK_MARKERS`]).
pub(crate) const LOOK_PROBE: &[u8] = b"larp_look.Current";

/// One empty class per look of [`LOOKS`], for the probe to answer with.
pub(crate) const LOOK_MARKERS: [&[u8]; 3] = [b"larp_look.L0", b"larp_look.L1", b"larp_look.L2"];

/// The base of the live icon classes.
const LIVE_BASE: &[u8] = b"larp_live.LiveIcon";

/// The class name of icon `number` under `platform`.
pub(crate) fn icon_class(platform: &[u8], number: u32) -> Vec<u8> {
    let mut class = platform.to_vec();
    class.extend(ICON_CLASS.get(b"platform_xbsx".len()..).unwrap_or_default());
    class.extend(number.to_string().bytes());
    class
}

/// The icon numbers of one look that a movie made by [`with_alternates`]
/// exports, as bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Exported {
    pub(crate) style: Option<Style>,
    pub(crate) numbers: u64,
}

/// Defines the live icon classes in `abc`: the markers, the base, and for
/// each number of `numbers` a live class whose instances hold an instance
/// of that icon in each look (`classes`: the class of each look of
/// [`LOOKS`]) and show the one whose marker the probe answers with, frame
/// by frame.
fn live_classes(
    abc: &mut Abc,
    numbers: &[(u32, [Vec<u8>; 3])],
    aliases: &[(u32, Vec<u8>)],
) -> Option<()> {
    let object = abc.ancestry(&SPRITE_ASSET_ANCESTRY[..1]);
    let sprite = abc.ancestry(&SPRITE_ASSET_ANCESTRY[..6]);
    let markers: Vec<u32> = LOOK_MARKERS
        .iter()
        .map(|marker| abc.class_name(marker))
        .collect::<Option<_>>()?;
    for &marker in &markers {
        let constructor = Body {
            parameters: 0,
            max_stack: 1,
            locals: 1,
            code: Code::new().getlocal(0).pushscope().getlocal(0).constructsuper(0).returnvoid(),
        };
        abc.class(marker, &object, constructor, &[], Vec::new())?;
    }
    let base = abc.class_name(LIVE_BASE)?;
    let slots = [abc.qname(b"", b"larpLook0"), abc.qname(b"", b"larpLook1"), abc.qname(b"", b"larpLook2")];
    let frame = abc.qname(b"", b"larpFrame");
    let add_child = abc.qname(b"", b"addChild");
    let remove_children = abc.qname(b"", b"removeChildren");
    let add_listener = abc.qname(b"", b"addEventListener");
    let enter_frame = abc.string(b"enterFrame");
    let domain = abc.qname(b"flash.system", b"ApplicationDomain");
    let current_domain = abc.qname(b"", b"currentDomain");
    let get_definition = abc.qname(b"", b"getDefinition");
    let probe = abc.string(LOOK_PROBE);
    let visible = abc.qname(b"", b"visible");

    // constructor(xbox, keys, playstation): an instance of each, added as
    // children; the frame handler run now and on every frame (a weak
    // listener, so the icon is not kept alive by it).
    let mut code = Code::new()
        .getlocal(0)
        .pushscope()
        .getlocal(0)
        .constructsuper(0)
        // Asset-linkage instances start with the original timeline's
        // pictures. Keep those pictures as a fallback for consumers that
        // do not execute AS3, but replace them before adding live children.
        .getlocal(0)
        .callpropvoid(remove_children, 0);
    for (index, &slot) in slots.iter().enumerate() {
        code = code.getlocal(0).getlocal(index as u8 + 1).construct(0).setproperty(slot);
    }
    for &slot in &slots {
        code = code.getlocal(0).getlocal(0).getproperty(slot).callpropvoid(add_child, 1);
    }
    code = code
        .getlocal(0)
        .pushstring(enter_frame)
        .getlocal(0)
        .getproperty(frame)
        .pushfalse()
        .pushbyte(0)
        .pushtrue()
        .callpropvoid(add_listener, 5)
        .getlocal(0)
        .pushnull()
        .callpropvoid(frame, 1)
        .returnvoid();
    let constructor = Body {
        parameters: 3,
        max_stack: 8,
        locals: 4,
        code,
    };
    // larpFrame(event): the look picked now is the marker the probe gives;
    // each look's instance is visible when it is that look's, the Xbox one
    // also when the probe gives neither other marker.
    let mut code = Code::new()
        .getlocal(0)
        .pushscope()
        .getlex(domain)
        .getproperty(current_domain)
        .pushstring(probe)
        .callproperty(get_definition, 1)
        .setlocal(2);
    for look in 1..3 {
        code = code
            .getlocal(0)
            .getproperty(slots[look])
            .getlocal(2)
            .getlex(markers[look])
            .strictequals()
            .setproperty(visible);
    }
    code = code
        .getlocal(0)
        .getproperty(slots[0])
        .getlocal(2)
        .getlex(markers[1])
        .strictequals()
        .not()
        .getlocal(2)
        .getlex(markers[2])
        .strictequals()
        .not()
        .bitand()
        .convert_b()
        .setproperty(visible)
        .returnvoid();
    let on_frame = Body {
        parameters: 1,
        max_stack: 6,
        locals: 3,
        code,
    };
    abc.class(base, &sprite, constructor, &slots, vec![(frame, on_frame)])?;

    let mut live_ancestry = sprite;
    live_ancestry.push(base);
    for (number, classes) in numbers {
        let live_name = icon_class(LIVE_PLATFORM, *number);
        for full in std::iter::once(live_name.as_slice()).chain(
            aliases
                .iter()
                .filter(|(n, _)| n == number)
                .map(|(_, name)| name.as_slice()),
        ) {
            let name = abc.class_name(full)?;
            let mut code = Code::new().getlocal(0).pushscope().getlocal(0);
            for class in classes {
                let class = abc.class_name(class)?;
                code = code.getlex(class);
            }
            code = code.constructsuper(3).returnvoid();
            let constructor = Body {
                parameters: 0,
                max_stack: 4,
                locals: 1,
                code,
            };
            abc.class(name, &live_ancestry, constructor, &[], Vec::new())?;
        }
    }
    Some(())
}

/// `base` (an icon movie, as the title's or redrawn) with a copy of each
/// icon of every movie of `looks` (the title's icon movie and its redrawn
/// copies) exported again under that look's [`alternate_platform`], and a
/// live class for each icon ([`LIVE_PLATFORM`]) that shows the look picked
/// now, frame by frame. An icon is copied when it is one still frame of
/// shapes of its own; which were is returned, per look.
#[cfg_attr(
    not(any(windows, test)),
    expect(dead_code, reason = "only the Windows hook serves the icon movie")
)]
pub(crate) fn with_alternates(
    base: &[u8],
    looks: &[(Option<Style>, &[u8])],
    link_originals: bool,
) -> Result<(Vec<u8>, Vec<Exported>), Refusal> {
    let movie = Movie::parse(base).ok_or(Refusal::NotIconMovie)?;
    let read: Vec<(Option<Style>, Icons)> = looks
        .iter()
        .map(|&(style, bytes)| Ok((style, read_icons(bytes)?)))
        .collect::<Result<_, Refusal>>()?;
    let mut copies = Vec::new();
    let mut exported = Vec::with_capacity(read.len());
    for (style, icons) in &read {
        let mut sprites: HashMap<u32, u16> = HashMap::new();
        for (sprite, name) in icons.movie.classes().ok_or(Refusal::Unreadable)? {
            if let Some(number) = name.strip_prefix(ICON_CLASS).and_then(|_| icon_number(name)) {
                sprites.entry(number).or_insert(sprite);
            }
        }
        let mut numbers = 0u64;
        for &(number, _) in &icons.icons {
            let Some(&sprite) = sprites.get(&number) else {
                continue;
            };
            if number >= u64::BITS {
                continue;
            }
            let class = icon_class(alternate_platform(*style), number);
            copies.push(gfx::SpriteCopy { from: &icons.movie, sprite, class });
            numbers |= 1 << number;
        }
        exported.push(Exported { style: *style, numbers });
    }
    if copies.is_empty() {
        return Err(Refusal::NothingDrawn);
    }
    let mut abc = Abc::new();
    for copy in &copies {
        abc.sprite_asset(&copy.class).ok_or(Refusal::Unreadable)?;
    }
    // A live class for each icon some look has; a look without it shows the
    // first look that has it.
    let any = exported.iter().fold(0, |all, look| all | look.numbers);
    let live: Vec<(u32, [Vec<u8>; 3])> = (0..u64::BITS)
        .filter(|number| any & (1 << number) != 0)
        .map(|number| {
            let first = exported
                .iter()
                .find(|look| look.numbers & (1 << number) != 0)
                .map_or(None, |look| look.style);
            let class = |style: Option<Style>| {
                let has = exported
                    .iter()
                    .any(|look| look.style == style && look.numbers & (1 << number) != 0);
                icon_class(alternate_platform(if has { style } else { first }), number)
            };
            (number, LOOKS.map(class))
        })
        .collect();
    let aliases: Vec<(u32, Vec<u8>)> = if link_originals {
        movie
            .classes()
            .ok_or(Refusal::Unreadable)?
            .into_iter()
            .filter_map(|(_, name)| {
                name.strip_prefix(ICON_CLASS)?;
                let number = icon_number(name).filter(|&n| n < u64::BITS && any & (1 << n) != 0)?;
                Some((number, name.to_vec()))
            })
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };
    live_classes(&mut abc, &live, &aliases).ok_or(Refusal::Unreadable)?;
    let abc = abc.do_abc().ok_or(Refusal::Unreadable)?;
    let names: Vec<&[u8]> = aliases.iter().map(|(_, name)| name.as_slice()).collect();
    let combined = movie
        .with_sprite_copies(&copies, &abc, &names)
        .ok_or(Refusal::Unreadable)?;
    Ok((combined, exported))
}

/// Hand-built movies for the tests of this module and of [`hook`].
#[cfg(test)]
pub(crate) mod fixtures {
    use super::ICONS;

    pub(crate) const END: u16 = 0;
    pub(crate) const SHOW_FRAME: u16 = 1;
    pub(crate) const PLACE_OBJECT_2: u16 = 26;
    pub(crate) const DEFINE_SHAPE_3: u16 = 32;
    pub(crate) const DEFINE_SPRITE: u16 = 39;
    pub(crate) const PLACE_OBJECT_3: u16 = 70;
    pub(crate) const SYMBOL_CLASS: u16 = 76;

    /// The first sprite id the fixtures give.
    pub(crate) const FIRST_SPRITE: u16 = 60_000;

    pub(crate) fn tag(code: u16, body: &[u8]) -> Vec<u8> {
        let mut bytes = ((code << 6) | 0x3F).to_le_bytes().to_vec();
        bytes.extend(u32::try_from(body.len()).unwrap().to_le_bytes());
        bytes.extend(body);
        bytes
    }

    /// A placement of `shape` at `depth`, with a matrix.
    pub(crate) fn place(depth: u16, shape: u16) -> Vec<u8> {
        let mut body = vec![0b110];
        body.extend(depth.to_le_bytes());
        body.extend(shape.to_le_bytes());
        tag(PLACE_OBJECT_2, &body)
    }

    /// A placement of `shape` at `depth` as a mask over deeper ones.
    pub(crate) fn mask(depth: u16, shape: u16) -> Vec<u8> {
        let mut body = vec![0x46];
        body.extend(depth.to_le_bytes());
        body.extend(shape.to_le_bytes());
        tag(PLACE_OBJECT_2, &body)
    }

    /// The body a hand-built movie gives the shape `id`.
    pub(crate) fn picture(id: u16) -> Vec<u8> {
        [id.to_le_bytes(), [0xAB, 0xCD]].concat()
    }

    /// A movie of `shapes`, then sprites of their own tags, then a class
    /// table naming characters.
    pub(crate) fn movie(
        shapes: &[u16],
        sprites: &[(u16, Vec<Vec<u8>>)],
        classes: &[(u16, String)],
    ) -> Vec<u8> {
        let mut bytes = b"GFX\x0b\0\0\0\0\0\0\x1e\x01\0".to_vec();
        for &shape in shapes {
            bytes.extend(tag(DEFINE_SHAPE_3, &picture(shape)));
        }
        for (id, own) in sprites {
            let mut body = [id.to_le_bytes(), [0, 0]].concat();
            body.extend(own.concat());
            body.extend(tag(END, &[]));
            bytes.extend(tag(DEFINE_SPRITE, &body));
        }
        let mut table = u16::try_from(classes.len()).unwrap().to_le_bytes().to_vec();
        for (id, name) in classes {
            table.extend(id.to_le_bytes());
            table.extend(name.bytes());
            table.push(0);
        }
        bytes.extend(tag(SYMBOL_CLASS, &table));
        bytes.extend(tag(END, &[]));
        let len = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        bytes[4..8].copy_from_slice(&len);
        bytes
    }

    /// Every known icon with three shapes of its own, placed back to
    /// front: 100 times its number, and the two after it.
    pub(crate) fn known_icons() -> Vec<(u32, Vec<u16>)> {
        ICONS
            .iter()
            .map(|&(number, _)| {
                let first = 100 * u16::try_from(number).unwrap();
                (number, vec![first, first + 1, first + 2])
            })
            .collect()
    }

    /// The parts of a movie, for a test to change before it is built.
    pub(crate) struct Parts {
        pub(crate) shapes: Vec<u16>,
        pub(crate) sprites: Vec<(u16, Vec<Vec<u8>>)>,
        pub(crate) classes: Vec<(u16, String)>,
    }

    impl Parts {
        pub(crate) fn movie(&self) -> Vec<u8> {
            movie(&self.shapes, &self.sprites, &self.classes)
        }
    }

    /// The parts of a movie of `icons`, each a sprite placing its shapes at
    /// depths 1, 2 and so on, with a class named for its number.
    pub(crate) fn parts(icons: &[(u32, Vec<u16>)]) -> Parts {
        let mut shapes: Vec<u16> = icons
            .iter()
            .flat_map(|(_, shapes)| shapes.clone())
            .collect();
        shapes.sort_unstable();
        shapes.dedup();
        let sprite = |index: usize| FIRST_SPRITE + u16::try_from(index).unwrap();
        let sprites = icons
            .iter()
            .enumerate()
            .map(|(index, (_, shapes))| {
                let placed = (1..).zip(shapes).map(|(depth, &shape)| place(depth, shape));
                (sprite(index), placed.collect())
            })
            .collect();
        let classes = icons
            .iter()
            .enumerate()
            .map(|(index, (number, _))| (sprite(index), format!("platform_xbsx.input_icons.Main_Button_{number}")))
            .collect();
        Parts {
            shapes,
            sprites,
            classes,
        }
    }

    pub(crate) fn icon_movie(icons: &[(u32, Vec<u16>)]) -> Vec<u8> {
        parts(icons).movie()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::collections::HashMap;
    use std::time::{Duration, Instant};

    use larp_core::pad::{PadControl, VK_BACK, VK_RETURN, fallback_key};
    use larp_formats::gfx::{Contour, Edge, Point};

    use super::fixtures::{
        DEFINE_SHAPE_3, PLACE_OBJECT_3, SHOW_FRAME, icon_movie, known_icons, mask, parts, picture,
        place, tag,
    };
    use super::{Glyph, ICONS, Refusal, controls, icon_number, input_labels, key_caps, key_label, label};

    #[test]
    fn look_prompts_match_the_stock_controls() {
        use PadControl as C;
        let move_right_stick = [C::RightStickUp, C::RightStickLeft];
        assert_eq!(input_labels(&move_right_stick), Some(vec!["I", "J"]));
        assert_eq!(input_labels(&[C::RightStick]), Some(vec!["H"]));
    }

    /// A square half an em wide on the baseline, clockwise with y up.
    fn square(_: char) -> Option<Glyph> {
        Some(Glyph {
            contours: vec![Contour {
                start: [0.0, 0.0],
                edges: [[0.0, 0.5], [0.5, 0.5], [0.5, 0.0], [0.0, 0.0]]
                    .map(Edge::Line)
                    .to_vec(),
            }],
            advance_ems: 0.6,
        })
    }

    /// A square glyph for each character of `text`.
    fn squares(text: &str) -> HashMap<char, Glyph> {
        text.chars()
            .filter_map(|character| Some((character, square(character)?)))
            .collect()
    }

    /// `movie` with `tag` as its first tag, after its 13-byte header.
    fn with_first_tag(movie: &[u8], tag: &[u8]) -> Vec<u8> {
        let mut bytes = [&movie[..13], tag, &movie[13..]].concat();
        let len = u32::try_from(bytes.len()).unwrap().to_le_bytes();
        bytes[4..8].copy_from_slice(&len);
        bytes
    }

    /// The tags of a fixture movie (all with long headers) after its
    /// 13-byte header: code and body.
    fn fixture_tags(movie: &[u8]) -> Vec<(u16, &[u8])> {
        let mut found = Vec::new();
        let mut at = 13;
        while at < movie.len() {
            let code = u16::from_le_bytes([movie[at], movie[at + 1]]) >> 6;
            let len = u32::from_le_bytes(movie[at + 2..at + 6].try_into().unwrap());
            let end = at + 6 + usize::try_from(len).unwrap();
            found.push((code, &movie[at + 6..end]));
            at = end;
        }
        found
    }

    /// The body of each shape tag of a fixture movie, by the shape's id.
    fn shape_bodies(movie: &[u8]) -> Vec<(u16, &[u8])> {
        fixture_tags(movie)
            .into_iter()
            .filter(|&(code, _)| code == DEFINE_SHAPE_3)
            .map(|(_, body)| (u16::from_le_bytes([body[0], body[1]]), body))
            .collect()
    }

    /// The fill a written shape has, after its id and 7 bytes of bounds.
    fn fill(body: &[u8]) -> &[u8] {
        &body[9..17]
    }

    const WHITE_FILL: [u8; 8] = [1, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0, 0x10];
    const BLACK_FILL: [u8; 8] = [1, 0, 0, 0, 0, 0xFF, 0, 0x10];

    /// Checks that the shapes `redrawn` names were drawn anew and every
    /// other shape kept the fixtures' picture.
    fn redrawn_only(movie: &[u8], redrawn: impl Fn(u16) -> bool) {
        for (id, body) in shape_bodies(movie) {
            assert_eq!(body != picture(id), redrawn(id), "{id}");
        }
    }

    #[test]
    fn every_known_icon_becomes_a_white_cap_under_a_black_label() {
        let mut icons = known_icons();
        // An icon whose number is not a gamepad control keeps its picture.
        icons.push((3, vec![1, 2]));
        let original = icon_movie(&icons);

        let redrawn = key_caps(&original, &square).unwrap();

        let bodies = shape_bodies(&redrawn);
        assert_eq!(bodies.len(), 3 * ICONS.len() + 2);
        for (id, body) in bodies {
            let empty = [
                &id.to_le_bytes()[..],
                &[0x08, 0x00, 1, 0, 0, 0, 0, 0xFF, 0, 0x10, 0x00],
            ]
            .concat();
            match (id < 100, id % 100) {
                (true, _) => assert_eq!(body, picture(id), "{id}"),
                (false, 0) => assert_eq!(fill(body), WHITE_FILL, "{id}"),
                (false, 1) => assert_eq!(fill(body), BLACK_FILL, "{id}"),
                (false, _) => assert_eq!(body, empty, "{id}"),
            }
        }
        assert_eq!(
            redrawn[4..8],
            u32::try_from(redrawn.len()).unwrap().to_le_bytes()
        );
        // Sprites, classes and the end tag are as they were.
        let others = |movie| {
            fixture_tags(movie)
                .into_iter()
                .filter(|&(code, _)| code != DEFINE_SHAPE_3)
                .map(|(code, body)| (code, body.to_vec()))
                .collect::<Vec<_>>()
        };
        assert_eq!(others(&redrawn), others(&original));
    }

    #[test]
    fn a_movie_with_few_known_icons_is_not_the_icon_movie() {
        // 19 known numbers, the face buttons among them.
        let mut icons = known_icons();
        icons.retain(|&(number, _)| number >= 21);
        icons.truncate(19);
        icons.push((3, vec![1, 2]));

        assert_eq!(
            key_caps(&icon_movie(&icons), &square),
            Err(Refusal::NotIconMovie)
        );
        assert_eq!(key_caps(b"GFX", &square), Err(Refusal::NotIconMovie));
    }

    #[test]
    fn a_movie_with_few_icons_of_two_shapes_is_not_the_icon_movie() {
        // Every number is known, but each icon is a single shape.
        let icons: Vec<(u32, Vec<u16>)> = known_icons()
            .into_iter()
            .map(|(number, shapes)| (number, shapes[..1].to_vec()))
            .collect();

        assert_eq!(
            key_caps(&icon_movie(&icons), &square),
            Err(Refusal::NotIconMovie)
        );
    }

    #[test]
    fn a_movie_with_a_button_leaves_its_icons_alone() {
        // A button's records name characters too.
        let button = tag(34, &[1, 0, 0, 0, 0, 0]);
        let movie = with_first_tag(&icon_movie(&known_icons()), &button);

        assert_eq!(key_caps(&movie, &square), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_movie_without_the_face_buttons_is_not_the_icon_movie() {
        let mut icons = known_icons();
        icons.retain(|&(number, _)| number != 33);

        assert_eq!(
            key_caps(&icon_movie(&icons), &square),
            Err(Refusal::NotIconMovie)
        );
    }

    #[test]
    fn a_movie_where_no_icon_can_be_drawn_is_left_alone() {
        assert_eq!(
            key_caps(&icon_movie(&known_icons()), &|_| None),
            Err(Refusal::NothingDrawn)
        );
    }

    #[test]
    fn many_classes_and_sprites_are_looked_up_once_each() {
        // Classes that each named every sprite would take minutes here.
        let mut parts = parts(&known_icons());
        for id in 1..=59_999u16 {
            parts.classes.push((id, "extra_4".to_owned()));
            parts.sprites.push((id, Vec::new()));
        }

        let movie = parts.movie();

        let started = Instant::now();
        let redrawn = key_caps(&movie, &square);

        assert!(redrawn.is_ok());
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn an_icon_that_shares_a_shape_with_any_sprite_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        // A sprite with no class draws icon 4's back shape too.
        parts.sprites.push((100, vec![place(1, 400)]));

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn an_icon_placing_something_other_than_a_shape_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        // Icon 4's label is no shape of the movie.
        parts.shapes.retain(|&shape| shape != 401);

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn an_icon_whose_shape_is_defined_twice_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        parts.shapes.push(400);

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn an_icon_with_a_mask_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        parts.sprites[0].1[2] = mask(3, 402);

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn the_back_shape_is_found_by_depth_not_by_tag_order_or_id() {
        let icons = known_icons();
        let mut parts = parts(&icons);
        // Every icon places its shapes in id order, at depths 3, 2 and 1.
        for ((_, own), (_, shapes)) in parts.sprites.iter_mut().zip(&icons) {
            *own = (1..=3)
                .rev()
                .zip(shapes)
                .map(|(depth, &shape)| place(depth, shape))
                .collect();
        }

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        for (id, body) in shape_bodies(&redrawn) {
            match id % 100 {
                2 => assert_eq!(fill(body), WHITE_FILL, "{id}"),
                1 => assert_eq!(fill(body), BLACK_FILL, "{id}"),
                _ => assert_eq!(body.len(), 13, "{id}"),
            }
        }
    }

    #[test]
    fn an_icon_that_changes_over_frames_keeps_its_picture() {
        let mut parts = parts(&known_icons());
        // Icon 4 places its last shape in a second frame.
        parts.sprites[0].1.insert(2, tag(SHOW_FRAME, &[]));

        let redrawn = key_caps(&parts.movie(), &square).unwrap();

        redrawn_only(&redrawn, |id| id / 100 != 4);
    }

    #[test]
    fn a_placement_that_cannot_be_read_leaves_the_movie_alone() {
        let mut parts = parts(&known_icons());
        parts
            .sprites
            .push((100, vec![tag(PLACE_OBJECT_3, &[0, 0, 1, 0])]));

        assert_eq!(key_caps(&parts.movie(), &square), Err(Refusal::Unreadable));
    }

    #[test]
    fn a_second_icon_with_a_number_keeps_its_picture() {
        let mut icons = known_icons();
        icons.push((30, vec![1, 2]));

        let redrawn = key_caps(&icon_movie(&icons), &square).unwrap();

        redrawn_only(&redrawn, |id| id >= 100);
    }

    #[test]
    fn an_icon_whose_key_has_no_glyph_keeps_its_picture() {
        let no_arrows = |character: char| {
            if ('\u{2190}'..='\u{2193}').contains(&character) {
                None
            } else {
                square(character)
            }
        };

        let redrawn = key_caps(&icon_movie(&known_icons()), &no_arrows).unwrap();

        // Icons 4 to 11 are the direction pad's, on the arrow keys.
        redrawn_only(&redrawn, |id| !(4..=11).contains(&(id / 100)));
    }

    #[test]
    fn the_enter_key_labels_the_a_button_and_backspace_the_b_button() {
        let only = |wanted: char| {
            move |character: char| {
                if character == wanted {
                    square(character)
                } else {
                    None
                }
            }
        };

        let enter = key_caps(&icon_movie(&known_icons()), &only('\u{21B5}')).unwrap();
        let backspace = key_caps(&icon_movie(&known_icons()), &only('\u{232B}')).unwrap();

        redrawn_only(&enter, |id| id / 100 == 30);
        redrawn_only(&backspace, |id| id / 100 == 31);
        assert_eq!(key_label(VK_RETURN), Some("\u{21B5}"));
        assert_eq!(key_label(VK_BACK), Some("\u{232B}"));
        assert_eq!(controls(30), Some(&[PadControl::A][..]));
        assert_eq!(controls(31), Some(&[PadControl::B][..]));
    }

    #[test]
    fn each_character_is_asked_for_once() {
        let asked = Cell::new(0);
        let counting = |character| {
            asked.set(asked.get() + 1);
            square(character)
        };

        key_caps(&icon_movie(&known_icons()), &counting).unwrap();

        // Arrows 4, letters 16, "Esc" and "Tab" 5 more, Enter and Backspace 2.
        assert_eq!(asked.get(), 27);
    }

    #[test]
    fn every_key_of_the_stand_in_pad_has_a_label() {
        for control in ICONS.iter().flat_map(|(_, controls)| controls.iter()) {
            assert!(key_label(fallback_key(*control)).is_some(), "{control:?}");
        }
        assert_eq!(key_label(0x1B), Some("Esc"));
        assert_eq!(key_label(b'Q'), Some("Q"));
        assert_eq!(key_label(0x70), Some("F1"));
        assert_eq!(key_label(0xFF), None);
    }

    #[test]
    fn bound_keys_name_each_control_by_its_first_key_with_a_label() {
        use super::labels_for;
        let bound = vec![
            (PadControl::A, vec![0x0E, 0x10, 0x0D]),
            (PadControl::RightTrigger, vec![0x01]),
            (PadControl::X, vec![0x20]),
            (PadControl::Y, vec![b'5']),
            (PadControl::RightStickUp, vec![b'I']),
            (PadControl::RightStickDown, vec![b'K']),
            (PadControl::RightStickLeft, vec![b'J']),
            (PadControl::RightStickRight, vec![b'L']),
        ];
        assert_eq!(
            labels_for(Some(&bound), &[PadControl::A]),
            Some(vec!["Shift"])
        );
        assert_eq!(
            labels_for(Some(&bound), &[PadControl::RightTrigger]),
            Some(vec!["LMB"])
        );
        assert_eq!(
            labels_for(Some(&bound), &[PadControl::X, PadControl::Y]),
            Some(vec!["Space", "5"])
        );

        assert_eq!(
            labels_for(
                Some(&bound),
                &[
                    PadControl::RightStickUp,
                    PadControl::RightStickDown,
                    PadControl::RightStickLeft,
                    PadControl::RightStickRight,
                ],
            ),
            Some(vec!["I", "K", "J", "L"]),
        );
        // The stick itself has no keyboard key; keep its gamepad picture.
        assert_eq!(labels_for(Some(&bound), &[PadControl::RightStick]), None);
        // Without bindings, the stand-in pad's keys.
        assert_eq!(labels_for(None, &[PadControl::A]), Some(vec!["\u{21B5}"]));
        assert_eq!(labels_for(None, &[PadControl::RightStickUp]), Some(vec!["I"]));
        // Every mouse label has a picture.
        for key in [0x01, 0x02, 0x04, 0x05, 0x06, super::WHEEL_UP_KEY, super::WHEEL_DOWN_KEY] {
            let shown = super::key_label_with(key, true).unwrap();
            assert!(shown.chars().all(|c| super::mouse::glyph(c).is_some()), "{key}");
        }
    }

    fn line(x: i32, y: i32) -> Edge {
        Edge::Line(Point { x, y })
    }

    #[test]
    fn one_character_is_centred_at_the_tallest_size() {
        // Half an em drawn 640 twips tall, around the middle of a 1280-twip
        // cell.
        assert_eq!(
            label(&["A"], &squares("A")),
            Some(vec![Contour {
                start: Point { x: 320, y: 960 },
                edges: vec![
                    line(320, 320),
                    line(960, 320),
                    line(960, 960),
                    line(320, 960)
                ],
            }])
        );
    }

    #[test]
    fn four_keys_are_set_in_two_rows_inside_the_margin() {
        let contours = label(&["A", "B", "C", "D"], &squares("ABCD")).unwrap();

        // 1.55 ems of height fill the 780 twips between the margins.
        let starts: Vec<Point> = contours.iter().map(|contour| contour.start).collect();
        assert_eq!(
            starts,
            [
                Point { x: 363, y: 502 },
                Point { x: 665, y: 502 },
                Point { x: 363, y: 1030 },
                Point { x: 665, y: 1030 },
            ]
        );
        assert_eq!(
            contours[0].edges,
            [
                line(363, 250),
                line(615, 250),
                line(615, 502),
                line(363, 502)
            ]
        );
    }

    #[test]
    fn two_keys_of_four_characters_stay_in_one_row() {
        let contours = label(&["Esc", "\u{21B5}"], &squares("Esc\u{21B5}")).unwrap();

        assert_eq!(contours.len(), 4);
        assert!(
            contours
                .iter()
                .all(|contour| contour.start.y == contours[0].start.y)
        );
    }

    #[test]
    fn a_label_with_a_character_without_a_glyph_is_not_drawn() {
        assert_eq!(label(&["A", "B"], &squares("A")), None);
        assert_eq!(label(&[], &squares("A")), None);
    }

    #[test]
    fn a_combined_icon_is_a_cross_of_four_keys_a_row_of_two_or_the_mouse_once() {
        use super::{MOVE_LABEL, combo_rows};
        assert_eq!(combo_rows(&["W", "A", "S", "D"]), (vec!["W".to_owned(), "A\u{2009}S\u{2009}D".to_owned()], false));
        assert_eq!(combo_rows(&["\u{2190}", "\u{2192}"]), (vec!["\u{2190}\u{2009}\u{2192}".to_owned()], false));
        assert_eq!(combo_rows(&[MOVE_LABEL, MOVE_LABEL]), (vec![MOVE_LABEL.to_owned()], true));
    }

    /// The round cap: a white disc, and in the black label the ring (outer
    /// circle, inner hole) around a mouse picture kept inside it.
    #[test]
    fn mouse_pictures_and_the_stick_keys_get_the_round_cap() {
        use super::{CELL_TWIPS, ROUND_LABEL_RADIUS_TWIPS, ROUND_RING_TWIPS, capped, circle, label_in, mouse, round_combo};
        let middle = CELL_TWIPS / 2;
        for (radius, clockwise) in [(610, true), (580, false)] {
            let c = circle(radius, clockwise);
            assert!(matches!(c.edges.last(), Some(Edge::Curve { to, .. }) if *to == c.start));
            for p in c.points() {
                let r = f64::from(p.x - middle).hypot(f64::from(p.y - middle));
                // End points on the circle, control points just outside it.
                assert!(r >= f64::from(radius) - 1.0 && r <= f64::from(radius) * 1.09, "{r}");
            }
        }
        let glyphs: HashMap<char, Glyph> = [(mouse::MOVE, mouse::glyph(mouse::MOVE).unwrap())].into();
        let text = mouse::MOVE.to_string();
        let label = label_in(&[text.as_str()], &glyphs, true).unwrap();
        for p in label.iter().flat_map(Contour::points) {
            let r = f64::from(p.x - middle).hypot(f64::from(p.y - middle));
            assert!(r <= ROUND_LABEL_RADIUS_TWIPS + 1.0, "{r}");
        }
        let icon = capped(0x20a, true, label.clone());
        assert_eq!(icon.cap.len(), 1);
        assert_eq!(icon.label.len(), label.len() + 2);
        assert_eq!(icon.label[0], circle(ROUND_RING_TWIPS[1], true));
        assert_eq!(icon.label[1], circle(ROUND_RING_TWIPS[0], false));
        // The mouse moved and WASD are round; the arrows and halves are not.
        assert!(round_combo(6, &[0x100A, 0x100B], true));
        assert!(round_combo(3, &[0x57, 0x41, 0x53, 0x44], false));
        assert!(!round_combo(0, &[0x26, 0x25, 0x28, 0x27], false));
        assert!(!round_combo(4, &[0x41, 0x44], false));
    }

    /// Writes the icon movie with our icons for a look outside the title:
    /// `LARP_ICONS_GFX_IN` (the title's `input_icons.gfx`) to
    /// `LARP_ICONS_GFX_OUT`, with the system font the hook falls back to.
    #[cfg(windows)]
    #[test]
    #[ignore = "needs the title's input_icons.gfx (LARP_ICONS_GFX_IN / _OUT)"]
    fn write_the_icon_movie_for_a_look() {
        let (Ok(input), Ok(output)) = (std::env::var("LARP_ICONS_GFX_IN"), std::env::var("LARP_ICONS_GFX_OUT")) else {
            return;
        };
        let movie = std::fs::read(input).unwrap();
        let fonts = super::font::Fonts::open();
        let glyph = |character| fonts.glyph(character);
        let (out, added) = super::add_native_icons(&movie, &glyph).unwrap();
        std::fs::write(output, out).unwrap();
        assert!(added > 0);
    }

    #[test]
    fn a_class_name_gives_the_number_after_its_last_underscore() {
        assert_eq!(icon_number(b"icon_12"), Some(12));
        assert_eq!(icon_number(b"a_b_7"), Some(7));
        assert_eq!(icon_number(b"7"), None);
        assert_eq!(icon_number(b"icon_"), None);
        assert_eq!(icon_number(b"icon_1a"), None);
        assert_eq!(icon_number(b""), None);
        assert_eq!(icon_number(b"icon_99999999999"), None);
    }

    #[test]
    fn original_asset_linkage_gets_live_classes_and_stock_fallback_geometry() {
        use super::fixtures::tag;
        use super::{Abc, ICON_CLASS, Style, icon_class, live_classes, with_alternates};
        use larp_formats::gfx::Movie;
        let mut own = super::playstation::tests::title_like();
        let mut original_abc = Abc::new();
        original_abc
            .sprite_asset(&icon_class(b"platform_xbsx", 30))
            .unwrap();
        // Put a real original class definition into the fixture.
        own.truncate(own.len() - tag(0, &[]).len());
        own.extend(tag(82, &original_abc.do_abc().unwrap()));
        own.extend(tag(0, &[]));
        let len = own.len() as u32;
        own[4..8].copy_from_slice(&len.to_le_bytes());
        let keys = Style::KeyCaps.redraw(&own, &square).unwrap();
        let ps = Style::PlayStation.redraw(&own, &square).unwrap();
        let looks = [
            (None, own.as_slice()),
            (Some(Style::KeyCaps), &keys),
            (Some(Style::PlayStation), &ps),
        ];
        let (combined, exported) = with_alternates(&own, &looks, true).unwrap();
        let movie = Movie::parse(&combined).unwrap();
        let original = Movie::parse(&own).unwrap();
        assert!(exported.iter().all(|look| look.numbers & (1 << 30) != 0));
        assert!(
            combined
                .windows(b"LarpStored_Main_Button_30".len())
                .any(|s| s == b"LarpStored_Main_Button_30"),
            "old AS3 definition moved aside"
        );
        for (id, class) in original.classes().unwrap() {
            assert!(
                movie.classes().unwrap().contains(&(id, class)),
                "existing linkage and character ids retained"
            );
        }
        for id in [3000, 3001, 3002] {
            assert_eq!(
                movie.shape_look(id),
                original.shape_look(id),
                "non-AS3 consumers retain Xbox, not keyboard shapes"
            );
        }
        assert_ne!(
            movie.shape_look(3000),
            Movie::parse(&keys).unwrap().shape_look(3000)
        );

        // The replacement definitions include both dynamic-lookup and
        // original-linkage classes, sharing the same three-style base.
        let classes = super::LOOKS.map(|style| icon_class(super::alternate_platform(style), 30));
        let mut abc = Abc::new();
        live_classes(
            &mut abc,
            &[(30, classes)],
            &[(30, [ICON_CLASS, b"30"].concat())],
        )
        .unwrap();
        let body = abc.do_abc().unwrap();
        for word in [
            b"platform_xbsx.input_icons".as_slice(),
            b"platform_live.input_icons",
            b"removeChildren",
            b"enterFrame",
            b"larp_look.Current",
            b"larpLook2",
        ] {
            assert!(
                body.windows(word.len()).any(|s| s == word),
                "missing {}",
                String::from_utf8_lossy(word)
            );
        }
    }

    #[test]
    fn the_served_icon_movie_exports_every_look_under_its_own_classes() {
        use larp_formats::gfx::{Change, Movie};

        use super::playstation::tests::title_like;
        use super::{ICON_CLASS, Style, alternate_platform, with_alternates};

        let own = title_like();
        let keys = Style::KeyCaps.redraw(&own, &square).unwrap();
        let looks: [(Option<Style>, &[u8]); 2] = [(None, &own), (Some(Style::KeyCaps), &keys)];

        let (combined, exported) = with_alternates(&keys, &looks, false).unwrap();

        let movie = Movie::parse(&combined).expect("a whole movie, its length in its header");
        let classes = movie.classes().unwrap();
        let sprites = movie.sprites().unwrap();
        let counts = movie.shape_counts();
        for look in &exported {
            assert!(look.numbers.count_ones() >= 20, "{look:?}");
            for number in (0..u64::BITS).filter(|n| look.numbers & (1 << n) != 0) {
                let mut name = alternate_platform(look.style).to_vec();
                name.extend(&ICON_CLASS[b"platform_xbsx".len()..]);
                name.extend(number.to_string().bytes());
                let (sprite, _) = classes.iter().find(|(_, class)| *class == name.as_slice()).unwrap();
                // A sprite of its own, placing shapes of its own.
                let sprite = sprites.iter().find(|s| s.id == *sprite).unwrap();
                for placement in &sprite.placements {
                    if let Change::Place(shape) = placement.change {
                        assert_eq!(counts.get(&shape), Some(&1), "{name:?}");
                    }
                }
            }
        }
        // The title's own classes are kept, showing the base look.
        let base = Movie::parse(&keys).unwrap();
        for (id, class) in base.classes().unwrap() {
            assert!(classes.contains(&(id, class)));
        }
        assert_eq!(exported.iter().map(|look| look.style).collect::<Vec<_>>(), [None, Some(Style::KeyCaps)]);
    }

    #[test]
    fn all_five_mouse_buttons_render_as_pink_vector_icons_without_affecting_keycaps() {
        use larp_formats::gfx::Movie;

        use super::mouse_icons::{ACCENT_PINK, CASING_BLACK, INACTIVE_WHITE};
        use super::{CELL_TWIPS, key_caps_with_bound};

        let mut icons = known_icons();
        // Give RT (37) 4 shapes (matching real trigger sprites) and LB (34) 2 shapes
        // to test 4-shape, 3-shape, and 2-shape mouse icon rendering together.
        for (number, shapes) in &mut icons {
            if *number == 37 {
                shapes.push(3703);
            } else if *number == 34 {
                shapes.truncate(2);
            }
        }
        let original = icon_movie(&icons);
        let bound = vec![
            (PadControl::RightTrigger, vec![0x01]),  // icon 37 (4 shapes) -> LMB
            (PadControl::LeftTrigger, vec![0x02]),   // icon 35 (3 shapes) -> RMB
            (PadControl::RightStick, vec![0x04]),    // icon 25 (3 shapes) -> MMB
            (PadControl::LeftShoulder, vec![0x05]),  // icon 34 (2 shapes) -> M4
            (PadControl::RightShoulder, vec![0x06]), // icon 36 (3 shapes) -> M5
            (PadControl::A, vec![b'E']),             // icon 30 (3 shapes) -> keyboard keycap
            (PadControl::X, vec![0x20]),             // icon 32 (3 shapes) -> Space keycap
            (PadControl::Up, vec![0x01]),            // icon 4 (single) + icon 10 (2-control)
            (PadControl::Down, vec![b'S']),
        ];

        let redrawn = key_caps_with_bound(&original, Some(&bound), &square).unwrap();
        let parsed = Movie::parse(&redrawn).unwrap();

        let assert_in_cell = |id: u16, expected_rgba: [u8; 4]| {
            let look = parsed.shape_look(id).unwrap_or_else(|| panic!("shape {id}"));
            assert_eq!(look.rgba, Some(expected_rgba), "shape {id} color");
            assert!(look.low.x >= 0 && look.low.y >= 0, "shape {id} low {look:?}");
            assert!(
                look.high.x <= CELL_TWIPS && look.high.y <= CELL_TWIPS,
                "shape {id} high {look:?}"
            );
            assert!(
                look.high.x > look.low.x && look.high.y > look.low.y,
                "shape {id} non-empty {look:?}"
            );
            look
        };

        // 4-shape LMB (icon 37): black casing, white inactive, pink active, empty 4th shape.
        assert_in_cell(3700, CASING_BLACK);
        assert_in_cell(3701, INACTIVE_WHITE);
        let lmb = assert_in_cell(3702, ACCENT_PINK);
        let empty = parsed.shape_look(3703).unwrap();
        assert_eq!(empty.low, Point { x: 0, y: 0 });
        assert_eq!(empty.high, Point { x: 0, y: 0 });

        // 3-shape RMB (icon 35), MMB (icon 25), M5 (icon 36).
        assert_in_cell(3500, CASING_BLACK);
        assert_in_cell(3501, INACTIVE_WHITE);
        let rmb = assert_in_cell(3502, ACCENT_PINK);

        assert_in_cell(2500, CASING_BLACK);
        assert_in_cell(2501, INACTIVE_WHITE);
        let mmb = assert_in_cell(2502, ACCENT_PINK);

        assert_in_cell(3600, CASING_BLACK);
        assert_in_cell(3601, INACTIVE_WHITE);
        let m5 = assert_in_cell(3602, ACCENT_PINK);

        // 2-shape M4 (icon 34): white inactive + pink active fallback.
        assert_in_cell(3400, INACTIVE_WHITE);
        let m4 = assert_in_cell(3401, ACCENT_PINK);

        // Distinct spatial regions in the decoded GFx shapes.
        assert!(lmb.high.x < rmb.low.x);
        assert!(mmb.low.x > lmb.low.x && mmb.high.x < rmb.high.x);
        assert!(m5.high.y < m4.low.y);

        // Single keyboard keycaps (icons 30, 32) stay standard white keycaps with black labels.
        for keycap_icon in [30u16, 32] {
            let base = 100 * keycap_icon;
            assert_in_cell(base, INACTIVE_WHITE);
            assert_in_cell(base + 1, CASING_BLACK);
            let third = parsed.shape_look(base + 2).unwrap();
            assert_eq!(third.low, Point { x: 0, y: 0 });
            assert_eq!(third.high, Point { x: 0, y: 0 });
        }

        // Mixed vertical pair (icon 10 = [Up (LMB), Down (S)]) composites into
        // s0=WHITE (mouse underlay + S keycap), s1=BLACK (hollow mouse frame + S glyph),
        // s2=ACCENT_PINK (LMB active button in the upper half above S).
        let mix_white = parsed.shape_look(1000).unwrap();
        let mix_black = parsed.shape_look(1001).unwrap();
        let mix_pink = parsed.shape_look(1002).unwrap();
        assert_eq!(mix_white.rgba, Some(INACTIVE_WHITE));
        assert_eq!(mix_black.rgba, Some(CASING_BLACK));
        assert_eq!(mix_pink.rgba, Some(ACCENT_PINK));
        assert!(mix_pink.high.y < 600, "top mouse active button stays in upper half: {mix_pink:?}");
        assert!(mix_white.high.y > 1100, "bottom keycap fills lower half: {mix_white:?}");
    }

    #[test]
    fn split_multi_control_prompts_separate_horizontal_vertical_and_four_way_keycaps() {
        use larp_formats::gfx::Movie;

        use super::mouse_icons::{ACCENT_PINK, CASING_BLACK, INACTIVE_WHITE, MouseButton};
        use super::{MultiLayout, SlotInput, key_caps_with_bound, multi_layout_for, render_multi_icon};

        let mut icons = known_icons();
        // Make icon 19 ([LeftStickLeft, LeftStickRight]) a 2-shape sprite to cover 2-shape icons.
        for (number, shapes) in &mut icons {
            if *number == 19 {
                shapes.truncate(2);
            }
        }
        let original = icon_movie(&icons);
        // Bind D-Pad to mixed keyboard + mouse slots (`T`, `X`, `Alt`, `M4`),
        // left stick with `A` + `LMB` on 2-shape icon 19, and right stick to `WASD`.
        let bound = vec![
            (PadControl::Up, vec![b'T']),
            (PadControl::Down, vec![0x12]), // Alt
            (PadControl::Left, vec![b'X']),
            (PadControl::Right, vec![0x05]), // M4
            (PadControl::LeftStickUp, vec![b'W']),
            (PadControl::LeftStickLeft, vec![b'A']),
            (PadControl::LeftStickDown, vec![b'S']),
            (PadControl::LeftStickRight, vec![0x01]), // LMB on 2-shape icon 19
            (PadControl::RightStickUp, vec![b'W']),
            (PadControl::RightStickLeft, vec![b'A']),
            (PadControl::RightStickDown, vec![b'S']),
            (PadControl::RightStickRight, vec![b'D']),
        ];

        // PAD (`[Up, Down, Left, Right]`) maps onto physical inverted-T directions.
        assert_eq!(
            multi_layout_for(Some(&bound), controls(8).unwrap()),
            Some(MultiLayout::FourWay {
                up: SlotInput::Key("T"),
                left: SlotInput::Key("X"),
                down: SlotInput::Key("Alt"),
                right: SlotInput::Mouse(MouseButton::Back),
            })
        );
        // Vertical pair (`[Up, Down]`) and horizontal pair (`[Left, Right]`).
        assert_eq!(
            multi_layout_for(Some(&bound), controls(10).unwrap()),
            Some(MultiLayout::Vertical2([SlotInput::Key("T"), SlotInput::Key("Alt")]))
        );
        assert_eq!(
            multi_layout_for(Some(&bound), controls(11).unwrap()),
            Some(MultiLayout::Horizontal2([
                SlotInput::Key("X"),
                SlotInput::Mouse(MouseButton::Back),
            ]))
        );
        // Stick group (`[Up, Left, Down, Right]`) also maps to physical directions.
        assert_eq!(
            multi_layout_for(Some(&bound), controls(26).unwrap()),
            Some(MultiLayout::FourWay {
                up: SlotInput::Key("W"),
                left: SlotInput::Key("A"),
                down: SlotInput::Key("S"),
                right: SlotInput::Key("D"),
            })
        );

        let redrawn = key_caps_with_bound(&original, Some(&bound), &square).unwrap();
        let parsed = Movie::parse(&redrawn).unwrap();

        // Icon 11 ([Left=X, Right=M4]): horizontal mixed 3-shape icon.
        let lr_w = parsed.shape_look(1100).unwrap();
        let lr_b = parsed.shape_look(1101).unwrap();
        let lr_p = parsed.shape_look(1102).unwrap();
        assert_eq!(lr_w.rgba, Some(INACTIVE_WHITE));
        assert_eq!(lr_b.rgba, Some(CASING_BLACK));
        assert_eq!(lr_p.rgba, Some(ACCENT_PINK));
        assert!(
            lr_w.low.x < 0 && lr_w.high.x > 1280,
            "horizontal pair spans left & right: {lr_w:?}"
        );
        assert!(lr_p.low.x > 640, "M4 pink active button sits on right half: {lr_p:?}");

        // Icon 10 ([Up=T, Down=Alt]): vertical monochrome keycaps (WHITE + BLACK + empty).
        let ud_w = parsed.shape_look(1000).unwrap();
        let ud_b = parsed.shape_look(1001).unwrap();
        let ud_e = parsed.shape_look(1002).unwrap();
        assert_eq!(ud_w.rgba, Some(INACTIVE_WHITE));
        assert_eq!(ud_b.rgba, Some(CASING_BLACK));
        assert!(
            ud_w.low.y < 100 && ud_w.high.y > 1200,
            "vertical pair spans top & bottom: {ud_w:?}"
        );
        assert_eq!((ud_e.low, ud_e.high), (Point { x: 0, y: 0 }, Point { x: 0, y: 0 }));

        // Icon 8 (4-way D-Pad: T / X Alt M4): inverted-T mixed 3-shape icon.
        let pad_w = parsed.shape_look(800).unwrap();
        let pad_b = parsed.shape_look(801).unwrap();
        let pad_p = parsed.shape_look(802).unwrap();
        assert_eq!(pad_w.rgba, Some(INACTIVE_WHITE));
        assert_eq!(pad_b.rgba, Some(CASING_BLACK));
        assert_eq!(pad_p.rgba, Some(ACCENT_PINK));
        assert!(pad_p.low.x > 900 && pad_p.low.y > 680, "M4 in lower-right slot: {pad_p:?}");

        // Icon 26 (4-way Stick: W / A S D): keyboard-only inverted-T (s2 empty).
        assert_eq!(parsed.shape_look(2600).unwrap().rgba, Some(INACTIVE_WHITE));
        assert_eq!(parsed.shape_look(2601).unwrap().rgba, Some(CASING_BLACK));
        let stick_e = parsed.shape_look(2602).unwrap();
        assert_eq!((stick_e.low, stick_e.high), (Point { x: 0, y: 0 }, Point { x: 0, y: 0 }));

        // Icon 19 (2-shape mixed horizontal A + LMB fallback): white cutout + pink active.
        assert_eq!(parsed.shape_look(1900).unwrap().rgba, Some(INACTIVE_WHITE));
        let h2_p = parsed.shape_look(1901).unwrap();
        assert_eq!(h2_p.rgba, Some(ACCENT_PINK));
        assert!(h2_p.low.x > 640);

        // Direct check: dual-mouse pair (RMB + LMB), keyboard pair (Q + E), and missing-glyph handling.
        let dual_mouse = MultiLayout::Horizontal2([
            SlotInput::Mouse(MouseButton::Right),
            SlotInput::Mouse(MouseButton::Left),
        ]);
        let glyphs = squares("QE");
        assert_eq!(render_multi_icon(dual_mouse, &[1, 2, 3], &glyphs).unwrap().len(), 3);
        let qe = MultiLayout::Horizontal2([SlotInput::Key("Q"), SlotInput::Key("E")]);
        assert_eq!(render_multi_icon(qe, &[1, 2, 3], &glyphs).unwrap().len(), 3);
        assert!(render_multi_icon(qe, &[1, 2], &squares("Q")).is_none());
        assert!(render_multi_icon(qe, &[1], &glyphs).is_none());
    }

    #[test]
    fn mixed_multi_control_icons_only_query_keyboard_glyphs() {
        use std::cell::RefCell;

        use super::key_caps_with_bound;

        let queried = RefCell::new(Vec::new());
        let tracking = |ch: char| {
            queried.borrow_mut().push(ch);
            square(ch)
        };
        let bound = vec![
            (PadControl::Left, vec![b'X']),
            (PadControl::Right, vec![0x05]), // M4 -> vector mouse, must NOT query 'M' or '4'
        ];
        key_caps_with_bound(&icon_movie(&known_icons()), Some(&bound), &tracking).unwrap();
        let queried = queried.borrow();
        assert!(queried.contains(&'X'));
        assert!(!queried.contains(&'M'), "should not query 'M' for M4: {queried:?}");
        assert!(!queried.contains(&'4'), "should not query '4' for M4: {queried:?}");
    }

    #[test]
    fn mouse_icons_do_not_query_font_glyphs() {
        use super::key_caps_with_bound;

        let asked = Cell::new(0);
        let counting = |_: char| {
            asked.set(asked.get() + 1);
            None
        };
        let bound = vec![
            (PadControl::RightTrigger, vec![0x01]),
            (PadControl::LeftTrigger, vec![0x02]),
            (PadControl::RightStick, vec![0x04]),
            (PadControl::LeftShoulder, vec![0x05]),
            (PadControl::RightShoulder, vec![0x06]),
            (PadControl::RightStickUp, Vec::new()),
            (PadControl::RightStickDown, Vec::new()),
            (PadControl::RightStickLeft, Vec::new()),
            (PadControl::RightStickRight, Vec::new()),
        ];

        let redrawn = key_caps_with_bound(&icon_movie(&known_icons()), Some(&bound), &counting)
            .expect("mouse icons render without font glyphs");
        assert_eq!(asked.get(), 0);
        // Mouse buttons (25, 34..=37) plus all 9 explicitly unbound Right Stick
        // directional icons (21..=24, 26..=29, 59) render purely as vector mouse icons.
        redrawn_only(&redrawn, |id| {
            matches!(id / 100, 21..=29 | 34..=37 | 59)
        });
    }

    #[test]
    fn unbound_right_stick_icons_render_as_directional_mouse_icons_for_all_nine_ids() {
        use larp_formats::gfx::Movie;

        use super::mouse_icons::{ACCENT_PINK, CASING_BLACK, INACTIVE_WHITE};
        use super::{CELL_TWIPS, key_caps_with_bound};

        let mut icons = known_icons();
        // Exercise 2-shape fallback on icon 23 (RightStickLeft) and icon 26 (4-way RIGHT),
        // keeping 3 shapes on the remaining Right Stick directional icons.
        for (number, shapes) in &mut icons {
            if matches!(*number, 23 | 26) {
                shapes.truncate(2);
            }
        }
        let original = icon_movie(&icons);
        // KB/M bindings with Right Stick directions explicitly unbound (`none`).
        let bound = vec![
            (PadControl::LeftStickUp, vec![b'W']),
            (PadControl::LeftStickDown, vec![b'S']),
            (PadControl::LeftStickLeft, vec![b'A']),
            (PadControl::LeftStickRight, vec![b'D']),
            (PadControl::RightStick, vec![b'C', 0x04]),
            (PadControl::RightStickUp, Vec::new()),
            (PadControl::RightStickDown, Vec::new()),
            (PadControl::RightStickLeft, Vec::new()),
            (PadControl::RightStickRight, Vec::new()),
        ];

        let redrawn = key_caps_with_bound(&original, Some(&bound), &square).unwrap();
        let parsed = Movie::parse(&redrawn).unwrap();

        // All 9 directional Right Stick icons (21..=24, 26..=29, 59) are rewritten.
        for icon_id in [21u16, 22, 24, 27, 28, 29, 59] {
            let base = 100 * icon_id;
            let casing = parsed.shape_look(base).unwrap();
            let body = parsed.shape_look(base + 1).unwrap();
            let arrows = parsed.shape_look(base + 2).unwrap();
            assert_eq!(casing.rgba, Some(CASING_BLACK), "icon {icon_id} casing");
            assert_eq!(body.rgba, Some(INACTIVE_WHITE), "icon {icon_id} body");
            assert_eq!(arrows.rgba, Some(ACCENT_PINK), "icon {icon_id} arrows");
            assert!(casing.low.x >= 0 && casing.high.x <= CELL_TWIPS);
            assert!(casing.low.y >= 0 && casing.high.y <= CELL_TWIPS);
        }
        for icon_id in [23u16, 26] {
            let base = 100 * icon_id;
            let body = parsed.shape_look(base).unwrap();
            let arrows = parsed.shape_look(base + 1).unwrap();
            assert_eq!(body.rgba, Some(INACTIVE_WHITE), "2-shape icon {icon_id} body");
            assert_eq!(arrows.rgba, Some(ACCENT_PINK), "2-shape icon {icon_id} arrows");
        }
        // Directional arrow placement matches each icon's direction.
        assert!(parsed.shape_look(2102).unwrap().high.y < 640, "icon 21 Up arrow in top half");
        assert!(parsed.shape_look(2202).unwrap().low.y > 640, "icon 22 Down arrow in bottom half");
        assert!(parsed.shape_look(2301).unwrap().high.x < 640, "icon 23 Left arrow in left half");
        assert!(parsed.shape_look(2402).unwrap().low.x > 640, "icon 24 Right arrow in right half");
        let vert = parsed.shape_look(2702).unwrap();
        assert!(vert.low.y < 300 && vert.high.y > 980, "icon 27 Vertical arrows top+bottom");
        let horiz = parsed.shape_look(2802).unwrap();
        assert!(horiz.low.x < 300 && horiz.high.x > 980, "icon 28 Horizontal arrows left+right");
        let all = parsed.shape_look(2902).unwrap();
        assert!(
            all.low.x < 300 && all.high.x > 980 && all.low.y < 300 && all.high.y > 980,
            "icon 29 All-direction arrows surround mouse: {all:?}"
        );

        // Explicit Right Stick bindings (including default I/K/J/L) keep keycaps.
        let custom = vec![
            (PadControl::RightStickUp, vec![b'I']),
            (PadControl::RightStickDown, vec![b'K']),
            (PadControl::RightStickLeft, vec![b'J']),
            (PadControl::RightStickRight, vec![b'L']),
        ];
        let redrawn_custom = key_caps_with_bound(&original, Some(&custom), &square).unwrap();
        let parsed_custom = Movie::parse(&redrawn_custom).unwrap();
        for icon_id in [21u16, 22, 24, 27, 28, 29, 59] {
            let base = 100 * icon_id;
            assert_eq!(parsed_custom.shape_look(base).unwrap().rgba, Some(INACTIVE_WHITE));
            assert_eq!(parsed_custom.shape_look(base + 1).unwrap().rgba, Some(CASING_BLACK));
            let third = parsed_custom.shape_look(base + 2).unwrap();
            assert_eq!((third.low, third.high), (Point { x: 0, y: 0 }, Point { x: 0, y: 0 }));
        }
    }

    #[test]
    fn multi_control_with_unbound_member_keeps_original_picture() {
        use super::key_caps_with_bound;

        // Bind LeftStickUp/Left/Down, leave LeftStickRight unbound: icons 17/19/20/58 keep
        // their original pictures while bound icons (12, 13, 14, 18) still redraw.
        let bound = vec![
            (PadControl::LeftStickUp, vec![b'W']),
            (PadControl::LeftStickLeft, vec![b'A']),
            (PadControl::LeftStickDown, vec![b'S']),
        ];
        let redrawn = key_caps_with_bound(&icon_movie(&known_icons()), Some(&bound), &square)
            .unwrap();
        redrawn_only(&redrawn, |id| matches!(id / 100, 12 | 13 | 14 | 18));
    }
}
