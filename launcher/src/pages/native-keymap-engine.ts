export interface CatalogAction {
  id: string
  action: string
  hash: number
  label: string
  group: string
  pad: string
  pad_human: string
  origin: string
  route?: string | null
  prompt_route?: string | null
  resolved_name?: string | null
  defaults: [number | null, number | null]
  key_from: [string, string]
  own_hashes: number[]
  sources: number[]
  buttons: number[]
}

export interface SimpleTarget {
  id: string
  slot: number
  label: string
}

export interface SimpleCluster {
  id: string
  section: string
  title: string
  pad_human: string
  routes: string[]
  targets: SimpleTarget[]
}

export interface FixedMouseAxis {
  action: string
  source: string
  note: string
}

export interface FixedCursorMapping {
  action: string
  source: string
  condition: string
}

export interface CatalogData {
  pauseHashes: number[]
  aliasCodes: number[]
  bindableKeys: Array<{ code: number; name: string }>
  paramByName: Record<string, number>
  firstName: Record<string, string>
  measuredSets: number[][]
  measuredPairs: Array<[number, number]>
  fixedMouseAxes: FixedMouseAxis[]
  fixedCursorMappings: FixedCursorMapping[]
  simpleControls: SimpleCluster[]
  actions: CatalogAction[]
}

export type KeymapState = Record<string, [number | null, number | null]>

export interface KeyConflict {
  keyCode: number
  keyName: string
  first: string
  firstGroup: string
  second: string
  secondGroup: string
}

export interface KeymapStats {
  total: number
  bound: number
  overrides: number
  modifiedDefaults: number
  extraUnbound: number
  conflicts: number
}

export type PresetName = 'vodka' | 'vodka_tkl' | 'gta5' | 'gta5_tkl' | 'default'

const KEY_ESCAPE = 0x1b
const KEY_ESC_GAME = 0xe8
const MOUSE_FIRST = 0x1000
const MOUSE_BUTTONS_END = 0x1008
const INVALID_SOURCE = 0xf000

const NOT_PLAYER_WORDS = [
  'SCRIPT', 'REPLAY', 'DEBUG', '_MP_', 'MULTIPLAYER', 'CREATOR', 'TOUCH',
  'SPECTATE', 'CHEAT', 'DEPRECATED', 'MINIGAME_', 'HORSE', 'CAMP_',
  'BENCHMARK', 'LEADERBOARD', 'SOCIAL_CLUB', 'PUSH_TO_TALK', 'TEXT_CHAT',
  'ENDSCREEN', 'CELLPHONE_CAMERA',
]
const VEH_KINDS = new Set([
  'CAR', 'BOAT', 'FLY', 'PUSHBIKE', 'SUB', 'DRAFT',
  'HANDCART', 'BIKE', 'PASSENGER', 'HELI', 'PLANE',
])
const MENU_SCROLL_UP = new Set([
  'INPUT_GAME_MENU_RIGHT_AXIS_Y:UP',
  'INPUT_GAME_MENU_SCROLL_FORWARD',
  'INPUT_FRONTEND_RIGHT_AXIS_Y:UP',
  'INPUT_HUD_QUICK_SELECT_STICK_UP',
])
const MENU_SCROLL_DOWN = new Set([
  'INPUT_GAME_MENU_RIGHT_AXIS_Y:DOWN',
  'INPUT_GAME_MENU_SCROLL_BACKWARD',
  'INPUT_FRONTEND_RIGHT_AXIS_Y:DOWN',
  'INPUT_HUD_QUICK_SELECT_STICK_DOWN',
])

const SHORT_KEY_LABELS: Record<string, string> = {
  LCONTROL: 'Left Ctrl',
  RCONTROL: 'Right Ctrl',
  LSHIFT: 'Left Shift',
  RSHIFT: 'Right Shift',
  LMENU: 'Left Alt',
  RMENU: 'Right Alt',
  RETURN: 'Enter',
  NUMPADENTER: 'Num Enter',
  ESCAPE: 'Esc',
  BACK: 'Backspace',
  CAPITAL: 'Caps Lock',
  SPACE: 'Space',
  LBRACKET: '[',
  RBRACKET: ']',
  SEMICOLON: ';',
  APOSTROPHE: "'",
  COMMA: ',',
  PERIOD: '.',
  SLASH: '/',
  BACKSLASH: '\\',
  GRAVE: '`',
  MINUS: '-',
  EQUALS: '=',
  PLUS: '+',
  PAGEUP: 'PgUp',
  PAGEDOWN: 'PgDn',
  SNAPSHOT: 'PrtSc',
  INSERT: 'Ins',
  DELETE: 'Del',
  MULTIPLY: 'Num *',
  ADD: 'Num +',
  SUBTRACT: 'Num -',
  DECIMAL: 'Num .',
  DIVIDE: 'Num /',
}

const MOUSE_LABELS: Record<string, string> = {
  MOUSE_LEFT: 'Mouse Left',
  MOUSE_RIGHT: 'Mouse Right',
  MOUSE_MIDDLE: 'Mouse Middle',
  MOUSE_WHEEL_UP: 'Wheel Up',
  MOUSE_WHEEL_DOWN: 'Wheel Down',
  MOUSE_EXTRABTN1: 'Mouse 4',
  MOUSE_EXTRABTN2: 'Mouse 5',
  MOUSE_EXTRABTN3: 'Mouse 6',
  MOUSE_EXTRABTN4: 'Mouse 7',
  MOUSE_EXTRABTN5: 'Mouse 8',
}

export const DOM_CODE_TO_PARAM: Record<string, number> = {
  Backspace: 0x08, Tab: 0x09, Enter: 0x0d, Pause: 0x13, CapsLock: 0x14, Escape: 0x1b,
  Space: 0x20, PageUp: 0x21, PageDown: 0x22, End: 0x23, Home: 0x24,
  ArrowLeft: 0x25, ArrowUp: 0x26, ArrowRight: 0x27, ArrowDown: 0x28,
  PrintScreen: 0x2c, Insert: 0x2d, Delete: 0x2e,
  Digit0: 0x30, Digit1: 0x31, Digit2: 0x32, Digit3: 0x33, Digit4: 0x34,
  Digit5: 0x35, Digit6: 0x36, Digit7: 0x37, Digit8: 0x38, Digit9: 0x39,
  KeyA: 0x41, KeyB: 0x42, KeyC: 0x43, KeyD: 0x44, KeyE: 0x45, KeyF: 0x46, KeyG: 0x47,
  KeyH: 0x48, KeyI: 0x49, KeyJ: 0x4a, KeyK: 0x4b, KeyL: 0x4c, KeyM: 0x4d, KeyN: 0x4e,
  KeyO: 0x4f, KeyP: 0x50, KeyQ: 0x51, KeyR: 0x52, KeyS: 0x53, KeyT: 0x54, KeyU: 0x55,
  KeyV: 0x56, KeyW: 0x57, KeyX: 0x58, KeyY: 0x59, KeyZ: 0x5a,
  MetaLeft: 0x5b, MetaRight: 0x5c, ContextMenu: 0x5d,
  Numpad0: 0x60, Numpad1: 0x61, Numpad2: 0x62, Numpad3: 0x63, Numpad4: 0x64,
  Numpad5: 0x65, Numpad6: 0x66, Numpad7: 0x67, Numpad8: 0x68, Numpad9: 0x69,
  NumpadMultiply: 0x6a, NumpadAdd: 0x6b, NumpadSubtract: 0x6d, NumpadDecimal: 0x6e, NumpadDivide: 0x6f,
  NumpadEnter: 0xfd, NumpadEqual: 0x92,
  F1: 0x70, F2: 0x71, F3: 0x72, F4: 0x73, F5: 0x74, F6: 0x75,
  F7: 0x76, F8: 0x77, F9: 0x78, F10: 0x79, F11: 0x7a, F12: 0x7b,
  F13: 0x7c, F14: 0x7d, F15: 0x7e, F16: 0x7f, F17: 0x80, F18: 0x81,
  F19: 0x82, F20: 0x83, F21: 0x84, F22: 0x85, F23: 0x86, F24: 0x87,
  NumLock: 0x90, ScrollLock: 0x91,
  ShiftLeft: 0xa0, ShiftRight: 0xa1, ControlLeft: 0xa2, ControlRight: 0xa3, AltLeft: 0xa4, AltRight: 0xa5,
  Semicolon: 0xba, Equal: 0xbb, Comma: 0xbc, Minus: 0xbd, Period: 0xbe, Slash: 0xbf,
  Backquote: 0xc0, BracketLeft: 0xdb, Backslash: 0xdc, BracketRight: 0xdd, Quote: 0xde,
  IntlBackslash: 0xe2,
  BrowserBack: 0x1003, BrowserForward: 0x1004,
}

export function firstName(data: CatalogData, code: number | null | undefined): string | null {
  if (code === null || code === undefined) return null
  return data.firstName[String(code)] || null
}

export function parseKey(data: CatalogData, name: string | null | undefined): number | null {
  if (!name || typeof name !== 'string') return null
  const upper = name.trim().toUpperCase()
  if (!upper || upper === 'NONE') return null
  if (upper in data.paramByName) return data.paramByName[upper]
  if (('KEY_' + upper) in data.paramByName) return data.paramByName['KEY_' + upper]
  return null
}

export function humanKey(data: CatalogData, codeOrName: number | string | null | undefined): string {
  if (codeOrName === null || codeOrName === undefined) return 'Unbound'
  const name = typeof codeOrName === 'number' ? firstName(data, codeOrName) : codeOrName
  if (!name) return String(codeOrName)
  if (MOUSE_LABELS[name]) return MOUSE_LABELS[name]
  if (name.startsWith('KEY_')) {
    const s = name.slice(4)
    if (SHORT_KEY_LABELS[s]) return SHORT_KEY_LABELS[s]
    if (s.startsWith('NUMPAD')) return 'Num ' + s.slice(6)
    return s
  }
  return name
}

export function createState(data: CatalogData): KeymapState {
  const out: KeymapState = {}
  for (const a of data.actions) {
    out[a.id] = [a.defaults[0], a.defaults[1]]
  }
  return out
}

export function cloneState(state: KeymapState): KeymapState {
  const copy: KeymapState = {}
  for (const k of Object.keys(state)) {
    copy[k] = [state[k][0], state[k][1]]
  }
  return copy
}

export const GTA5_PC_OVERRIDES: Record<string, [string | null, string | null]> = {
  INPUT_MELEE_STRAFE: ['MOUSE_RIGHT', null],
  INPUT_MELEE_FIRE: ['MOUSE_LEFT', null],
  INPUT_MELEE_FIRE_HOLD_ON: ['MOUSE_LEFT', null],
  INPUT_COVER_AIM: ['MOUSE_MIDDLE', null],
  INPUT_QUICK_THROW_AIM: ['KEY_Q', 'MOUSE_EXTRABTN1'],
  INPUT_QUICK_THROW: ['KEY_T', 'MOUSE_EXTRABTN2'],
  '0x0AE69619': ['KEY_F', null],
  '0x1007C9C5': ['KEY_E', null],
  '0x0A59034E': ['KEY_E', null],
  '0x1708C8B9': ['KEY_BACK', null],
  '0xF6FFA20A': ['KEY_LEFT', null],
  '0x5A0D179F': ['KEY_RIGHT', null],
  '0xAAA3B5DE': ['KEY_UP', null],
  '0xE45628F2': ['KEY_DOWN', null],
  INPUT_MELEE_GRAPPLE_TURN: ['KEY_F', null],

  INPUT_CONTEXT: ['KEY_G', null],
  INPUT_TALK: ['KEY_G', null],
  INPUT_ON_FOOT_RADIO_ON_OFF: ['KEY_COMMA', null],
  '0x35FE20E3': ['KEY_B', null],
  INPUT_AMBIENT_INFO_INSPECT: ['KEY_C', null],
  INPUT_AMBIENT_INFO_INSPECT_ZOOM: ['MOUSE_LEFT', null],
  INPUT_ITEM_INSPECT_ZOOM: ['MOUSE_WHEEL_UP', 'MOUSE_LEFT'],
  '0xD1ACDF77:LEFT': ['KEY_LEFT', null],
  '0xD1ACDF77:RIGHT': ['KEY_RIGHT', null],
  '0x914437C7:UP': ['KEY_UP', null],
  '0x914437C7:DOWN': ['KEY_DOWN', null],
  '0x6B4B1347': ['KEY_SPACE', null],
  '0xCFD5FC77': ['KEY_BACK', 'KEY_ESCAPE'],
  INPUT_CINEMATIC_CAM_HOLD: ['KEY_C', null],
  INPUT_FOCUS_CAM_HOLD: ['KEY_N', null],
  INPUT_PING: ['KEY_N', null],
  INPUT_PING_SP: ['KEY_N', null],
  '0x5E2D66CD': ['MOUSE_RIGHT', null],
  INPUT_VIEWFINDER_TAKE_PHOTO: ['MOUSE_LEFT', null],
  '0xBD38566B': ['KEY_UP', null],
  INPUT_PHONE_NOTIFICATION_ACCEPT: ['KEY_RETURN', null],
  INPUT_OPEN_PHOTO_MODE: ['KEY_F6', null],
  '0x3117B2C4': ['KEY_R', null],

  INPUT_VEH_HEADLIGHT: ['KEY_H', null],
  INPUT_VEH_HEADLIGHT_NEXT: ['KEY_H', null],
  INPUT_VEH_ROOF: ['KEY_H', null],
  '0x5D1BFA76': ['KEY_H', 'KEY_RIGHT'],
  INPUT_VEH_TOGGLE_HOLSTER: ['KEY_TAB', null],
  INPUT_VEH_SELECT_NEXT_WEAPON: ['MOUSE_WHEEL_UP', 'KEY_RBRACKET'],
  INPUT_VEH_SELECT_PREV_WEAPON: ['MOUSE_WHEEL_DOWN', 'KEY_LBRACKET'],
  INPUT_VEH_FLY_SELECT_NEXT_WEAPON: ['MOUSE_WHEEL_UP', 'KEY_RBRACKET'],
  INPUT_VEH_FLY_SELECT_PREV_WEAPON: ['MOUSE_WHEEL_DOWN', 'KEY_LBRACKET'],
  INPUT_VEH_SLOWMO_UP_ONLY: ['KEY_PAGEUP', null],
  INPUT_VEH_SLOWMO_DOWN_ONLY: ['KEY_PAGEDOWN', null],
  'INPUT_VEH_STUNT_UD:UP': ['KEY_NUMPAD8', null],
  'INPUT_VEH_STUNT_UD:DOWN': ['KEY_NUMPAD5', null],
  INPUT_VEH_FLY_VERTICAL_FLIGHT_MODE: ['KEY_G', null],
  INPUT_VEH_GRAPPLING_HOOK: ['KEY_G', 'KEY_RIGHT'],
  INPUT_VEH_HELI_AIM: ['MOUSE_RIGHT', null],
  INPUT_VEH_PLANE_AIM: ['KEY_TAB', null],
  INPUT_VEH_HELI_STRAFE: ['KEY_SPACE', null],
  INPUT_VEH_CAR_BOOST: ['KEY_E', null],
  INPUT_VEH_QUICK_ABILITY_TAP: ['KEY_E', null],
  INPUT_VEH_QUICK_ABILITY_HOLD: ['KEY_E', null],
  INPUT_VEH_QUICK_ABILITY_HOLD_TRIGGER: ['KEY_E', null],
  '0xE288ACC5': ['KEY_E', null],
  INPUT_VEH_PUSHBIKE_BELL: ['KEY_E', null],
  INPUT_VEH_PUSHBIKE_SPRINT: ['KEY_LSHIFT', 'KEY_CAPITAL'],
  INPUT_VEH_OAR_DRIVEN_BOAT_ACCELERATE: ['KEY_W', null],
  INPUT_VEH_OAR_DRIVEN_BOAT_SPRINT: ['KEY_LSHIFT', null],
  INPUT_VEH_BOAT_STRAFE: ['KEY_SPACE', null],
  INPUT_VEH_BOAT_STRAFE_LEFT: ['KEY_Q', null],
  INPUT_VEH_BOAT_STRAFE_RIGHT: ['KEY_E', null],
  '0x16C4FD80': ['KEY_W', null],
  '0x377FA74F': ['KEY_S', null],
  INPUT_VEHICLE_MELEE: ['KEY_R', null],
  '0xEA6052C6': ['KEY_R', null],
  '0xEADF6A33': ['KEY_R', null],
  '0x413686D7': ['KEY_SPACE', null],
  '0x231477F0:UP': ['KEY_W', null],
  '0x231477F0:DOWN': ['KEY_S', null],
  INPUT_VEH_AUTODRIVE_TOGGLE: ['KEY_J', null],
  '0x9F64627B': ['KEY_BACK', null],
  INPUT_PARACHUTE_ATTACK: ['KEY_SPACE', 'MOUSE_RIGHT'],

  INPUT_SCRIPT_LT: ['MOUSE_RIGHT', null],
  INPUT_SCRIPT_LB: ['KEY_Q', null],
  INPUT_SCRIPT_RB: ['KEY_E', null],
  INPUT_SCRIPT_LS: ['KEY_LSHIFT', null],
  INPUT_SCRIPT_RS: ['KEY_C', null],
  '0x0E9513FC': ['KEY_P', null],
  '0x4AE7569E': ['MOUSE_LEFT', null],
  'INPUT_MINIGAME_POOL_ADJUST_AIM_LR:LEFT': ['KEY_LEFT', null],
  'INPUT_MINIGAME_POOL_ADJUST_AIM_LR:RIGHT': ['KEY_RIGHT', null],
  '0xBC588E2D': ['KEY_E', null],
  '0x17DA4117': ['KEY_SPACE', null],
  INPUT_MINIGAME_ARCADE_HUNTER_WEAPON_NEXT: ['MOUSE_WHEEL_DOWN', 'KEY_E'],
  '0x096672B2': ['MOUSE_WHEEL_UP', null],
  '0x8EAE0B66:LEFT': ['KEY_A', null],
  '0x8EAE0B66:RIGHT': ['KEY_D', null],
  '0xD0D80FBD:UP': ['KEY_W', null],
  '0xD0D80FBD:DOWN': ['KEY_S', null],
  '0x61490738': ['KEY_SPACE', null],
  INPUT_MINIGAME_ARCADE_TWINSHOOTER_POWER: ['MOUSE_RIGHT', 'KEY_SPACE'],
  INPUT_MINIGAME_ARCADE_TWINSHOOTER_RELOAD: ['KEY_R', null],
  INPUT_MINIGAME_ARCADE_TWINSHOOTER_WEAPON_NEXT: ['KEY_Q', 'MOUSE_WHEEL_DOWN'],
  INPUT_MINIGAME_ARCADE_SURVIVOR_SPRINT: ['KEY_LSHIFT', null],
  INPUT_MINIGAME_ARCADE_SURVIVOR_MEDKIT: ['KEY_Q', null],
  '0x9D7E7661': ['KEY_E', 'KEY_SPACE'],
  INPUT_MINIGAME_ARCADE_PAUSE: ['KEY_P', null],
  INPUT_MINIGAME_LEFT_ACTION: ['MOUSE_RIGHT', null],
  INPUT_MINIGAME_RIGHT_ACTION: ['MOUSE_LEFT', null],
  '0x16746B2C': ['MOUSE_LEFT', null],
  INPUT_MINIGAME_RETRY: ['KEY_R', null],
  '0x7E30D44E': ['KEY_LSHIFT', null],
  '0x88A0EB6E': ['KEY_SPACE', null],
  '0xCE432E49': ['MOUSE_RIGHT', null],
  INPUT_MINIGAME_FISHING_RIGHT_AXIS_DOWN_ONLY: ['KEY_S', null],
  '0xE66974E6': ['KEY_R', null],
  INPUT_DANCE: ['MOUSE_LEFT', 'KEY_SPACE'],
  INPUT_DANCE_STRAFE: ['MOUSE_RIGHT', null],
  INPUT_DANCE_LOCK_STATE: ['KEY_LSHIFT', null],
  INPUT_DANCE_MOVE_A: ['KEY_1', null],
  INPUT_DANCE_MOVE_B: ['KEY_2', null],
  INPUT_DANCE_MOVE_C: ['KEY_3', null],
  INPUT_DANCE_MOVE_D: ['KEY_4', null],
  '0x702C0B91': ['KEY_5', null],
  '0xD4506299': ['KEY_R', null],
  '0x5422A26E': ['KEY_E', null],
  '0xE0D4B4EC': ['KEY_Q', null],
  '0x760BE640': ['MOUSE_LEFT', null],
  '0xFEC1F0C6': ['MOUSE_RIGHT', null],
  '0x148F6FD6': ['KEY_LSHIFT', null],
  '0xB81A7688': ['KEY_Q', null],
  INPUT_HUD_QUICK_SELECT_STICK_LEFT: ['KEY_LBRACKET', null],
  INPUT_HUD_QUICK_SELECT_STICK_RIGHT: ['KEY_RBRACKET', null],
  INPUT_HUD_QUICK_SELECT_AUDIO_DOWN: ['KEY_DOWN', null],
  INPUT_HUD_QUICK_SELECT_TRAY_LEFT: ['KEY_LEFT', null],
  INPUT_HUD_QUICK_SELECT_TRAY_RIGHT: ['KEY_RIGHT', null],
  INPUT_RADIAL_MENU_SHORTCUT_RDOWN: ['KEY_SPACE', null],
  INPUT_RADIAL_MENU_SHORTCUT_RLEFT: ['KEY_R', null],
  INPUT_RADIAL_MENU_SHORTCUT_RRIGHT: ['KEY_F', null],
  INPUT_SKIP_SEQUENCE: ['KEY_SPACE', 'KEY_RETURN'],
  INPUT_GAME_MENU_DECREASE_AMOUNT: ['KEY_LEFT', null],

  INPUT_SHOP_SELL: ['KEY_DELETE', 'KEY_RIGHT'],
  '0x5737D14A': ['KEY_RETURN', 'KEY_SPACE'],
  INPUT_SCRIPT_RDOWN: ['KEY_SPACE', 'MOUSE_LEFT'],
  INPUT_SCRIPT_RLEFT: ['KEY_R', null],
  INPUT_SCRIPT_RUP: ['KEY_E', null],
  INPUT_SCRIPT_RRIGHT: ['MOUSE_RIGHT', 'KEY_BACK'],

  INPUT_VEH_TRANSITION: ['KEY_R', null],
  INPUT_STUNT_JUMP_AUTO_START: ['KEY_R', null],
  INPUT_STUNT_JUMP_RETRY: ['KEY_R', null],
  INPUT_DANCE_FLOURISH: ['KEY_R', null],
  '0x264C5A8E': ['KEY_R', null],
  '0x71D60860': ['KEY_R', null],
  '0x9FB6CB2D': ['KEY_R', null],
  '0xD5D78128': ['KEY_R', null],
  '0x378D778F': ['KEY_R', null],

  INPUT_MAINTAIN_RADAR_MODE: ['KEY_Z', null],
  INPUT_CINEMATIC_CAM_EXIT: ['MOUSE_MIDDLE', 'KEY_DOWN'],
  INPUT_SWITCH_CAMERA: ['KEY_B', null],
  INPUT_PREV_CAMERA: ['KEY_MINUS', null],
  INPUT_NEXT_CAMERA_ALT: ['KEY_EQUALS', null],
  INPUT_WEAPON_SPECIAL: ['KEY_Z', null],
  INPUT_WEAPON_SPECIAL_TWO: ['KEY_G', null],
  INPUT_WEAPON_SPECIAL_THREE: ['KEY_X', null],
  INPUT_QUICK_SWAP_WEAPON: ['KEY_BACKSLASH', 'KEY_RIGHT'],
  INPUT_QUICK_USE_ITEM_ALT: ['KEY_B', null],
  INPUT_PHONE_CAMERA_TAP: ['KEY_G', null],
  INPUT_CELLPHONE_ZOOM: ['KEY_Z', null],
  INPUT_INTERACT_MIDDLE_FINGER: ['KEY_RBRACKET', null],
  INPUT_INTERACT_LOCKON_STUDY_BINOCULARS_ALT: ['KEY_LEFT', null],
  INPUT_INTERACT_LOCKON_NEG_ALTERNATE: ['KEY_LCONTROL', null],
  INPUT_CONTEXT_ACTION_ALT: ['KEY_RETURN', null],

  INPUT_VEH_HANDBRAKE_ALT: ['KEY_RCONTROL', null],
  INPUT_VEH_PUSHBIKE_PEDAL_ALT: ['KEY_UP', null],
  INPUT_VEH_PUSHBIKE_SPRINT_ALT: ['KEY_RSHIFT', null],
  '0x6951805B': ['KEY_G', null],
  '0x73AE2036': ['KEY_Z', null],
  '0x7EB1193A': ['KEY_Q', null],

  INPUT_FRONTEND_SELECT: ['KEY_M', null],
  '0x6310BB79': ['KEY_LEFT', null],
  INPUT_FEED_MESSAGE_START: ['KEY_TAB', null],
  INPUT_GAME_MENU_SELECT: ['KEY_M', null],
  INPUT_HUD_QUICK_SELECT_AUDIO_VOLUME_DECREASE: ['KEY_Q', null],
  INPUT_HUD_QUICK_SELECT_AUDIO_VOLUME_INCREASE: ['KEY_G', null],
  INPUT_MULTIPLAYER_RACE_QUIT: ['KEY_F', null],
  INPUT_RADIAL_MENU_SHORTCUT_RUP: ['KEY_G', null],
  '0x654E0F5E': ['KEY_S', null],

  '0x11263883': ['KEY_RETURN', null],
  '0x841EF93B': ['KEY_LSHIFT', null],
  '0x60D39471': ['KEY_SPACE', null],
  '0xD2C95F49': ['KEY_SPACE', null],
  '0x1FEA780A': ['KEY_F', null],
  '0xF4D1B1F8': ['KEY_F', null],
  '0x3F6367B0': ['KEY_V', null],
  '0xEA083A83': ['KEY_E', null],
  '0x514CDF47': ['KEY_BACK', null],
  '0x6340FADA': ['KEY_BACK', null],
  '0xB872A5B8': ['KEY_LCONTROL', null],
  '0xBD4D8186': ['KEY_BACK', null],
  '0x37D1E1CC': ['MOUSE_RIGHT', null],
  '0xF45318FB': ['MOUSE_MIDDLE', null],
  '0xB2336A91': ['KEY_M', null],
  '0x52BE9169': ['KEY_F', null],
  '0x7851FB31': ['KEY_Q', null],
  '0x84B63514': ['KEY_TAB', null],
  '0xF3B879F1': ['KEY_G', null],
  '0x1BC42A84': ['KEY_BACK', null],
  '0x208E9128': ['KEY_C', null],
  '0xB3781BBE': ['KEY_E', null],
  '0x37E37FB3': ['KEY_RIGHT', null],
  '0x3DA2EC10': ['KEY_DOWN', null],
  '0x8BB791AC': ['KEY_Q', null],
  '0xB3FAEC5A': ['KEY_Q', null],
}

export const VODKA_PC_OVERRIDES: Record<string, [string | null, string | null]> = {
  INPUT_COVER: ['KEY_Q', 'MOUSE_EXTRABTN2'],
  INPUT_SPECIAL_ABILITY: ['KEY_CAPITAL', 'MOUSE_EXTRABTN1'],
  INPUT_SPECIAL_ABILITY_PC: ['KEY_CAPITAL', 'MOUSE_EXTRABTN1'],
  INPUT_DIVE: ['KEY_LCONTROL', null],
  INPUT_QUICK_THROW: ['KEY_G', null],
  INPUT_QUICK_THROW_AIM: ['KEY_Q', null],
  INPUT_DETONATE: ['KEY_T', null],
  INPUT_CONTEXT: ['KEY_RIGHT', null],
  INPUT_TALK: ['KEY_RIGHT', null],
  INPUT_VEH_HORN: ['KEY_E', 'KEY_N'],
  INPUT_FOCUS_CAM_HOLD: ['KEY_SEMICOLON', null],
  INPUT_PING: ['KEY_SEMICOLON', null],
  INPUT_PING_SP: ['KEY_SEMICOLON', null],
  INPUT_VEH_FLY_YAW_LEFT: ['KEY_Q', 'KEY_A'],
  INPUT_VEH_FLY_YAW_RIGHT: ['KEY_E', 'KEY_D'],
}

function applyTklTransform(state: KeymapState): KeymapState {
  const numpadSwap: Record<number, number> = {
    0x68: 0x49,
    0x65: 0x4b,
    0x64: 0x4a,
    0x66: 0x4c,
    0x67: 0x55,
    0x69: 0x4f,
  }
  const stripSecondaryNumpad = new Set([0xfd, 0x62, 0x64, 0x65, 0x66, 0x68])
  for (const id of Object.keys(state)) {
    const s = state[id]
    if (!s) continue
    if (s[0] !== null && s[1] !== null && stripSecondaryNumpad.has(s[1])) {
      s[1] = null
    }
    if (s[0] !== null && numpadSwap[s[0]] !== undefined) {
      s[0] = numpadSwap[s[0]]
    }
    if (s[1] !== null && numpadSwap[s[1]] !== undefined) {
      s[1] = numpadSwap[s[1]]
    }
  }
  return state
}

export function applyKeymapPreset(data: CatalogData, presetName: PresetName): KeymapState {
  const state = createState(data)
  if (presetName === 'default') return state
  for (const [id, slots] of Object.entries(GTA5_PC_OVERRIDES)) {
    if (!state[id]) continue
    state[id] = [parseKey(data, slots[0]), parseKey(data, slots[1])]
  }
  if (presetName === 'vodka' || presetName === 'vodka_tkl') {
    for (const [id, slots] of Object.entries(VODKA_PC_OVERRIDES)) {
      if (!state[id]) continue
      state[id] = [parseKey(data, slots[0]), parseKey(data, slots[1])]
    }
  }
  if (presetName === 'gta5_tkl' || presetName === 'vodka_tkl') {
    applyTklTransform(state)
  }
  return state
}

export function cleanExtraUnboundOverrides(
  data: CatalogData,
  state: KeymapState,
): { state: KeymapState; cleaned: number } {
  const next = cloneState(state)
  let cleaned = 0
  for (const a of data.actions) {
    if (a.defaults[0] === null && a.defaults[1] === null) {
      const cur = next[a.id]
      if (cur && (cur[0] !== null || cur[1] !== null)) {
        next[a.id] = [null, null]
        cleaned++
      }
    }
  }
  return { state: next, cleaned }
}

export function parseUserXml(
  data: CatalogData,
  xmlText: string,
): { state: KeymapState; unknownIds: string[]; warnings: string[] } {
  const state = createState(data)
  const known = new Set(data.actions.map(a => a.id))
  const unknownIds: string[] = []
  const warnings: string[] = []
  if (!xmlText || !xmlText.trim()) {
    return { state, unknownIds, warnings }
  }
  const actionsMatch = xmlText.match(/<Actions>([\s\S]*?)<\/Actions>/)
  if (!actionsMatch) {
    if (/<Actions\s*\/>/.test(xmlText)) {
      return { state, unknownIds, warnings }
    }
    warnings.push('No <Actions> block found in XML; using defaults.')
    return { state, unknownIds, warnings }
  }
  const body = actionsMatch[1]
  type Tok =
    | { type: 'text'; value: string }
    | { type: 'close'; name: string }
    | { type: 'empty' | 'open'; name: string; key: string | null }
  const toks: Tok[] = []
  let rest = body
  while (true) {
    const lt = rest.indexOf('<')
    if (lt < 0) break
    const txt = rest.slice(0, lt).trim()
    if (txt) toks.push({ type: 'text', value: txt })
    const gt = rest.indexOf('>', lt)
    if (gt < 0) {
      warnings.push('Unterminated XML tag.')
      break
    }
    const tag = rest.slice(lt + 1, gt).trim()
    rest = rest.slice(gt + 1)
    if (tag.startsWith('?') || tag.startsWith('!')) continue
    if (tag.startsWith('/')) {
      toks.push({ type: 'close', name: tag.slice(1).trim() })
      continue
    }
    const empty = tag.endsWith('/')
    const tbody = empty ? tag.slice(0, -1).trim() : tag
    const name = tbody.split(/\s+/)[0] || ''
    const km = tbody.match(/key="([^"]*)"/)
    toks.push({ type: empty ? 'empty' : 'open', name, key: km ? km[1] : null })
  }

  let i = 0
  while (i < toks.length) {
    const tok = toks[i]
    if (tok.type !== 'open' || tok.name !== 'Item' || !tok.key) {
      i++
      continue
    }
    const id = tok.key
    i++
    const slots: [number | null, number | null] = [null, null]
    for (let s = 0; s < 2 && i < toks.length; s++) {
      const st = toks[i]
      if (st.type === 'empty' && st.name === 'Item') {
        i++
      } else if (st.type === 'open' && st.name === 'Item' && !st.key) {
        i++
        while (i < toks.length) {
          const nt = toks[i]
          if (nt.type !== 'open' || nt.name !== 'Item') break
          const v = toks[i + 1]
          const c = toks[i + 2]
          if (i + 2 < toks.length && v.type === 'text' && c.type === 'close') {
            if (slots[s] === null) {
              slots[s] = parseKey(data, v.value)
            }
            i += 3
          } else {
            break
          }
        }
        if (i < toks.length && toks[i].type === 'close') i++
      }
    }
    if (i < toks.length && toks[i].type === 'close') i++
    if (known.has(id)) {
      state[id] = slots
    } else {
      unknownIds.push(id)
    }
  }
  return { state, unknownIds, warnings }
}

export function renderUserXml(data: CatalogData, state: KeymapState): string {
  const lines = ['<?xml version="1.0" encoding="UTF-8"?>', '', '<CustomMappings>']
  const diffs: Array<{ id: string; slots: [number | null, number | null] }> = []
  for (const a of data.actions) {
    const cur = state[a.id] || a.defaults
    if (cur[0] !== a.defaults[0] || cur[1] !== a.defaults[1]) {
      diffs.push({ id: a.id, slots: cur })
    }
  }
  if (diffs.length === 0) {
    lines.push('  <Actions />')
  } else {
    lines.push('  <Actions>')
    for (const d of diffs) {
      lines.push(`    <Item key="${d.id}">`)
      for (const k of d.slots) {
        if (k !== null && k !== undefined) {
          lines.push('      <Item>')
          lines.push(`        <Item>${firstName(data, k)}</Item>`)
          lines.push('      </Item>')
        } else {
          lines.push('      <Item />')
        }
      }
      lines.push('    </Item>')
    }
    lines.push('  </Actions>')
  }
  lines.push('</CustomMappings>')
  return lines.join('\r\n') + '\r\n'
}

function parseRouteSpec(data: CatalogData, text: string | null | undefined) {
  if (!text) return null
  const t = text.trim()
  if (!t) return null
  if (t.includes('estado:')) {
    const head0 = t.includes(';') ? t.split(';', 2)[0] : t
    let head = head0
    let key: number | null = null
    if (head.includes(':')) {
      const idx = head.indexOf(':')
      const before = head.slice(0, idx)
      if (!before.endsWith('estado')) {
        key = parseKey(data, before)
        head = head.slice(idx + 1)
      }
    }
    return { kind: 'state' as const, text: t, key }
  }
  return { kind: 'context' as const, text: t, key: null }
}

function parsePromptRouteSpec(data: CatalogData, text: string | null | undefined): number | null {
  if (!text || !text.includes(':')) return null
  const [kname] = text.split(':', 1)
  return parseKey(data, kname)
}

export function computeConflicts(data: CatalogData, state: KeymapState): KeyConflict[] {
  const pauseSet = new Set(data.pauseHashes)
  const aliasCodes = data.aliasCodes
  const aliases: Array<{ key: number; rkey: string; alias: number; kind: string }> = []

  function aliasFor(key: number, rkey: string, kind: string): number | null {
    if (
      (key >= 0x100 && !(key >= MOUSE_FIRST && key < MOUSE_BUTTONS_END)) ||
      key === KEY_ESCAPE ||
      key === KEY_ESC_GAME ||
      aliasCodes.includes(key)
    ) {
      return null
    }
    for (const a of aliases) {
      if (a.key === key && a.rkey === rkey) return a.alias
    }
    if (aliases.length >= aliasCodes.length) return null
    const alias = aliasCodes[aliases.length]
    aliases.push({ key, rkey, alias, kind })
    return alias
  }

  const parsedMeta = new Map<
    string,
    {
      rp: ReturnType<typeof parseRouteSpec>
      pk: number | null
      ownSet: Set<number>
      srcSet: Set<number>
      btnSet: Set<number>
    }
  >()

  for (const a of data.actions) {
    const rp = parseRouteSpec(data, a.route)
    const pk = parsePromptRouteSpec(data, a.prompt_route)
    parsedMeta.set(a.id, {
      rp,
      pk,
      ownSet: new Set(a.own_hashes),
      srcSet: new Set(a.sources),
      btnSet: new Set(a.buttons),
    })
    const keys = state[a.id] || a.defaults
    if (rp) {
      for (const k of keys) {
        if (k !== null && (rp.kind !== 'state' || rp.key === null || rp.key === k)) {
          aliasFor(k, rp.text, rp.kind)
        }
      }
    }
    if (pk !== null) {
      aliasFor(pk, `prompt:${a.hash.toString(16)}`, 'prompt')
    }
  }

  function slotParam(a: CatalogAction, key: number | null | undefined): number {
    if (key === null || key === undefined) return INVALID_SOURCE
    if (key === KEY_ESCAPE && (pauseSet.has(a.hash) || a.pad === 'PAD_START')) {
      return KEY_ESC_GAME
    }
    const pm = parsedMeta.get(a.id)!
    if (pm.pk !== null && pm.pk === key) {
      const al = aliasFor(key, `prompt:${a.hash.toString(16)}`, 'prompt')
      if (al !== null) return al
    }
    if (pm.rp && (pm.rp.kind !== 'state' || pm.rp.key === null || pm.rp.key === key)) {
      const al = aliasFor(key, pm.rp.text, pm.rp.kind)
      if (al !== null) return al
    }
    return key
  }

  function slotParams(a: CatalogAction, key: number | null | undefined): number[] {
    const p = slotParam(a, key)
    if (p === INVALID_SOURCE) return []
    const out = [p]
    const pm = parsedMeta.get(a.id)!
    const unrouted =
      !pm.rp || (key !== null && key !== undefined && pm.rp.kind === 'state' && pm.rp.key !== null && pm.rp.key !== key)
    if (unrouted && p < 0x100) {
      for (const al of aliases) {
        if (al.key === p && al.kind === 'context') out.push(al.alias)
      }
    }
    return out
  }

  const aliasToKey = new Map(aliases.map(a => [a.alias, a.key]))
  const measuredSets = data.measuredSets.map(s => new Set(s))
  const measuredPairs = new Set(data.measuredPairs.map(([x, y]) => `${x}:${y}`))

  function onTogether(a: CatalogAction, b: CatalogAction): boolean {
    const lo = Math.min(a.hash, b.hash)
    const hi = Math.max(a.hash, b.hash)
    if (measuredPairs.has(`${lo}:${hi}`)) return true
    const ma = parsedMeta.get(a.id)!.ownSet
    const mb = parsedMeta.get(b.id)!.ownSet
    for (const c of ma) {
      if (mb.has(c)) return true
    }
    for (const s of measuredSets) {
      let hasA = false
      let hasB = false
      for (const c of ma) {
        if (s.has(c)) { hasA = true; break }
      }
      if (!hasA) continue
      for (const c of mb) {
        if (s.has(c)) { hasB = true; break }
      }
      if (hasB) return true
    }
    return false
  }

  function vehKind(name: string): string | null {
    if (!name.startsWith('INPUT_VEH_')) return null
    const k = name.slice('INPUT_VEH_'.length).split('_', 1)[0]
    return VEH_KINDS.has(k) ? k : ''
  }

  function menuScroll(id: string): 'UP' | 'DOWN' | null {
    if (MENU_SCROLL_UP.has(id)) return 'UP'
    if (MENU_SCROLL_DOWN.has(id)) return 'DOWN'
    return null
  }

  function fromOf(a: CatalogAction, physKey: number): string {
    const ks = state[a.id] || a.defaults
    for (let i = 0; i < 2; i++) {
      if (ks[i] === physKey) {
        return ks[i] === a.defaults[i] ? a.key_from[i] : '0'
      }
    }
    return '0'
  }

  function apparent(a: CatalogAction, b: CatalogAction, physKey: number): boolean {
    const pa = a.pad.split('/')[0]
    const pb = b.pad.split('/')[0]
    const ma = parsedMeta.get(a.id)!
    const mb = parsedMeta.get(b.id)!
    if (pa && pa === pb) {
      for (const s of ma.srcSet) if (mb.srcSet.has(s)) return true
    }
    for (const btn of ma.btnSet) if (mb.btnSet.has(btn)) return true
    if (!onTogether(a, b)) return true
    const msa = menuScroll(a.id)
    if (msa && msa === menuScroll(b.id)) return true
    const va = vehKind(a.action)
    const vb = vehKind(b.action)
    if (va !== null && vb !== null && (va || vb) && va !== vb) return true
    if (
      a.action.includes('SCRIPTED_FLY') ||
      b.action.includes('SCRIPTED_FLY') ||
      NOT_PLAYER_WORDS.some(w => a.action.includes(w) || b.action.includes(w))
    ) return true
    const fa = fromOf(a, physKey)
    const fb = fromOf(b, physKey)
    if ((fa === 'r' || fa === 'b') && (fb === 'r' || fb === 'b')) return true
    if ((fa === 'g' || fa === 'b') && (fb === 'g' || fb === 'b')) return true
    const stick = (p: string) => p === 'PAD_LX' || p === 'PAD_LY'
    const trig = (p: string) => p === 'PAD_R2' || p === 'PAD_L2'
    if ((stick(pa) && trig(pb)) || (stick(pb) && trig(pa))) return true
    if (stick(pa) && stick(pb)) return true
    if (a.action.startsWith('0x') && b.action.startsWith('0x') && a.origin === 'papel' && b.origin === 'papel') return true
    return false
  }

  function hornAndInteract(a: CatalogAction, b: CatalogAction, physKey: number): boolean {
    if (physKey !== 0x45) return false
    const interact = (x: CatalogAction) => x.origin !== 'classic' && !x.action.startsWith('INPUT_VEH_') && x.group !== 'InVehicle'
    return (a.action === 'INPUT_VEH_HORN' && interact(b)) || (b.action === 'INPUT_VEH_HORN' && interact(a))
  }

  const byParam = new Map<number, CatalogAction[]>()
  for (const a of data.actions) {
    const ks = state[a.id] || a.defaults
    for (const k of ks) {
      if (k === null || k === undefined) continue
      for (const p of slotParams(a, k)) {
        let lst = byParam.get(p)
        if (!lst) {
          lst = []
          byParam.set(p, lst)
        }
        lst.push(a)
      }
    }
  }

  const conflicts: KeyConflict[] = []
  const paramsSorted = Array.from(byParam.keys()).sort((x, y) => x - y)
  for (const p of paramsSorted) {
    if (p === KEY_ESC_GAME) continue
    const phys = aliasToKey.has(p) ? aliasToKey.get(p)! : p
    const lst = byParam.get(p)!
    for (let i = 0; i < lst.length; i++) {
      for (let j = i + 1; j < lst.length; j++) {
        const a = lst[i]
        const b = lst[j]
        if (a.hash === b.hash) continue
        if (apparent(a, b, phys) || hornAndInteract(a, b, phys)) continue
        conflicts.push({
          keyCode: phys,
          keyName: firstName(data, phys) || `0x${phys.toString(16)}`,
          first: a.id,
          firstGroup: a.group,
          second: b.id,
          secondGroup: b.group,
        })
      }
    }
  }
  return conflicts
}

export function getStats(data: CatalogData, state: KeymapState, conflicts: KeyConflict[]): KeymapStats {
  let bound = 0
  let modifiedDefaults = 0
  let extraUnbound = 0
  for (const a of data.actions) {
    const s = state[a.id] || a.defaults
    if (s[0] !== null || s[1] !== null) bound++
    if (s[0] !== a.defaults[0] || s[1] !== a.defaults[1]) {
      if (a.defaults[0] === null && a.defaults[1] === null) extraUnbound++
      else modifiedDefaults++
    }
  }
  return {
    total: data.actions.length,
    bound,
    overrides: modifiedDefaults + extraUnbound,
    modifiedDefaults,
    extraUnbound,
    conflicts: conflicts.length,
  }
}
