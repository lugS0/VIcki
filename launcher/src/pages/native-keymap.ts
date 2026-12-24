import { invoke } from '@tauri-apps/api/core'
import { autoCenterOptions, icons } from '../controls'
import { flashSaved, setNotice, updateSyncPill } from '../feedback'
import { el, replaceContent } from '../render'
import { state } from '../state'
import { esc, renderChoices } from '../ui'
import { views } from '../views'
import {
  applyKeymapPreset,
  cleanExtraUnboundOverrides,
  computeConflicts,
  createState,
  DOM_CODE_TO_PARAM,
  firstName,
  getStats,
  humanKey,
  parseUserXml,
  renderUserXml,
  type CatalogAction,
  type CatalogData,
  type KeyConflict,
  type KeymapState,
  type PresetName,
  type SimpleCluster,
} from './native-keymap-engine'
import './native-keymap.css'

export interface NativeKeymapPayload {
  path: string
  digest: string | null
  xml: string
  exists: boolean
  nativeKbm: boolean
  flightMouse: boolean
  backups: string[]
}

type CaptureTarget =
  | { kind: 'core'; coreIndex: number }
  | { kind: 'cluster'; cluster: SimpleCluster }
  | { kind: 'action'; actionId: string; slot: 0 | 1 }

interface NkCoreControl {
  name: string
  about: string
  targets: Array<[string, 0 | 1]>
}

interface NkCoreSection {
  heading: string
  items: NkCoreControl[]
}

const NK_CORE_SECTIONS: NkCoreSection[] = [
  {
    heading: 'On Foot — Movement & Stance',
    items: [
      { name: 'Move forward', about: 'Move forward on foot and while swimming.', targets: [['INPUT_MOVE_UD:UP', 0], ['INPUT_MOVE_UP_ONLY', 0], ['INPUT_SCRIPT_LEFT_AXIS_Y:UP', 0], ['0xEFD855C7:UP', 0], ['0x2732ADE4:UP', 0], ['0x4F754720:UP', 0], ['0xD0D80FBD:UP', 0]] },
      { name: 'Move backward', about: 'Move backward on foot and while swimming.', targets: [['INPUT_MOVE_DOWN_ONLY', 0], ['INPUT_MOVE_UD:DOWN', 0], ['INPUT_SCRIPT_LEFT_AXIS_Y:DOWN', 0], ['0xEFD855C7:DOWN', 0], ['0x2732ADE4:DOWN', 0], ['0x4F754720:DOWN', 0], ['0xD0D80FBD:DOWN', 0]] },
      { name: 'Strafe left', about: 'Strafe left on foot.', targets: [['INPUT_MOVE_LEFT_ONLY', 0], ['INPUT_MOVE_LR:LEFT', 0], ['INPUT_SCRIPT_LEFT_AXIS_X:LEFT', 0], ['0x53391C87:LEFT', 0], ['0x8EAE0B66:LEFT', 0], ['0x91B52A34:LEFT', 0], ['0xB2F45B72:LEFT', 0]] },
      { name: 'Strafe right', about: 'Strafe right on foot.', targets: [['INPUT_MOVE_LR:RIGHT', 0], ['INPUT_MOVE_RIGHT_ONLY', 0], ['INPUT_SCRIPT_LEFT_AXIS_X:RIGHT', 0], ['0x53391C87:RIGHT', 0], ['0x8EAE0B66:RIGHT', 0], ['0x91B52A34:RIGHT', 0], ['0xB2F45B72:RIGHT', 0]] },
      { name: 'Sprint', about: 'Sprint on foot and swim faster.', targets: [['INPUT_SPRINT', 0]] },
      { name: 'Jump / Climb', about: 'Jump, vault, and climb on foot.', targets: [['INPUT_JUMP', 0], ['0x6B4B1347', 0], ['0x61490738', 0], ['0x72E56985', 1]] },
      { name: 'Crouch / Duck', about: 'Crouch, sneak, and combat dive on foot.', targets: [['INPUT_DUCK', 0], ['0x20A15217', 0], ['INPUT_DIVE', 0]] },
      { name: 'Look behind', about: 'Look behind you on foot and in vehicles.', targets: [['INPUT_LOOK_BEHIND', 0], ['0xE5840C9C', 0]] },
      { name: 'Special ability', about: 'Trigger character special ability.', targets: [['INPUT_SPECIAL_ABILITY', 0], ['INPUT_SPECIAL_ABILITY_PC', 0]] },
    ],
  },
  {
    heading: 'On Foot — Combat & Weapons',
    items: [
      { name: 'Attack / Fire', about: 'Fire weapon, draw weapon, and melee grapple on foot.', targets: [['INPUT_ATTACK', 0], ['INPUT_DRAW_WEAPON', 0], ['INPUT_MELEE_FIRE', 0], ['INPUT_MELEE_FIRE_HOLD_ON', 0], ['INPUT_MELEE_GRAPPLE', 0], ['INPUT_MELEE_GRAPPLE_AUTO_GRAB', 0], ['INPUT_MELEE_GRAPPLE_HOLD_ON', 0], ['INPUT_MELEE_GRAPPLE_RELEASE', 0]] },
      { name: 'Aim', about: 'Aim weapon and melee lock-on strafe.', targets: [['INPUT_AIM', 0], ['INPUT_MELEE_STRAFE', 0]] },
      { name: 'Reload / Melee', about: 'Reload weapon, melee attack, and shove.', targets: [['INPUT_RELOAD', 0], ['INPUT_MELEE_ATTACK', 0], ['INPUT_MELEE_ATTACK_HEAVY', 0], ['INPUT_MELEE_ATTACK_HOLD_ON', 0], ['INPUT_MELEE_ATTACK_LIGHT', 0], ['INPUT_SHOVE', 0], ['INPUT_THROW_CANCEL', 0], ['0x28CA46BF', 0], ['INPUT_MELEE_GRAPPLE_ATTACK', 0], ['INPUT_MELEE_GRAPPLE_ATTACK_HEAVY', 0], ['INPUT_MELEE_GRAPPLE_ATTACK_HOLD_ON', 0], ['INPUT_MELEE_GRAPPLE_ATTACK_LIGHT', 0]] },
      { name: 'Take cover', about: 'Take cover and quick-throw aim on foot.', targets: [['INPUT_COVER', 0], ['INPUT_QUICK_THROW_AIM', 0], ['0x36423803', 0]] },
      { name: 'Weapon wheel / Holster', about: 'Open weapon/item wheel and toggle weapon holster.', targets: [['INPUT_OPEN_WHEEL_MENU', 0], ['INPUT_TOGGLE_HOLSTER', 0], ['INPUT_VEH_TOGGLE_HOLSTER', 0], ['INPUT_PARACHUTE_TOGGLE_HOLSTER', 0], ['INPUT_PICKUP', 0], ['0xC294BF44', 0], ['INPUT_EMOTE_GROUP_LINK', 0]] },
      { name: 'Next weapon', about: 'Cycle to the next weapon or zoom out sniper.', targets: [['INPUT_NEXT_WEAPON', 0], ['INPUT_SELECT_NEXT_WEAPON', 0], ['INPUT_SNIPER_ZOOM_OUT', 0]] },
      { name: 'Previous weapon', about: 'Cycle to the previous weapon, iron sight, or zoom in sniper.', targets: [['INPUT_PREV_WEAPON', 0], ['INPUT_SELECT_PREV_WEAPON', 0], ['INPUT_IRON_SIGHT', 0], ['INPUT_SNIPER_ZOOM_IN', 0]] },
      { name: 'Quick throw grenade', about: 'Throw equipped grenade or throwable while aiming/on foot.', targets: [['INPUT_QUICK_THROW', 0]] },
      { name: 'Detonate explosive', about: 'Detonate placed sticky bombs.', targets: [['INPUT_DETONATE', 0]] },
      { name: 'Switch firing mode', about: 'Switch weapon firing mode when supported.', targets: [['INPUT_SWITCH_FIRING_MODE', 0]] },
      { name: 'Switch aim shoulder', about: 'Switch camera shoulder while aiming.', targets: [['INPUT_SWITCH_SHOULDER', 0], ['0xF2B5002A', 0]] },
    ],
  },
  {
    heading: 'Interact, Phone & UI',
    items: [
      { name: 'Enter / Exit vehicle', about: 'Enter or exit vehicles.', targets: [['INPUT_ENTER', 0], ['INPUT_VEH_EXIT', 0]] },
      { name: 'Interact / Loot / Buy', about: 'Primary context interact, loot, rob, and buy.', targets: [['INPUT_CONTEXT_Y', 0], ['INPUT_DYNAMIC_SCENARIO', 0], ['INPUT_INTERACT_LOCKON_ROB', 0], ['INPUT_INTERACT_LOCKON_Y', 0], ['INPUT_LOOT', 0], ['INPUT_LOOT2', 0], ['INPUT_SHOP_BUY', 0], ['0x23A58864', 0], ['0x47496305', 0], ['0xC231BB0F', 0], ['0xF2BB78BB', 0]] },
      { name: 'Talk / Secondary context', about: 'Secondary context prompt and NPC talk.', targets: [['INPUT_CONTEXT', 0], ['INPUT_TALK', 0]] },
      { name: 'Open phone', about: 'Open in-game phone.', targets: [['INPUT_PHONE', 0], ['0xBD38566B', 0]] },
      { name: 'Open map', about: 'Open map / select menu.', targets: [['INPUT_MAP', 0], ['INPUT_FRONTEND_SELECT', 0], ['INPUT_GAME_MENU_SELECT', 0], ['INPUT_MAP_MENU_SELECT', 0]] },
      { name: 'Cycle camera view', about: 'Cycle camera distance and cinematic camera.', targets: [['INPUT_NEXT_CAMERA', 0], ['INPUT_CINEMATIC_CAM', 0], ['INPUT_FOCUS_CAM', 0]] },
      { name: 'Reveal HUD / Radar', about: 'Reveal HUD and cycle minimap/radar mode.', targets: [['INPUT_REVEAL_HUD', 0], ['INPUT_SELECT_RADAR_MODE', 0], ['INPUT_MAINTAIN_RADAR_MODE', 0], ['INPUT_HUD_SPECIAL', 0], ['INPUT_SIMPLE_RADAR', 0]] },
    ],
  },
  {
    heading: 'Vehicles — Driving',
    items: [
      { name: 'Vehicle accelerate', about: 'Accelerate in land vehicles.', targets: [['INPUT_VEH_ACCELERATE', 0], ['INPUT_VEH_CAR_ACCELERATE', 0], ['0x16C4FD80', 0], ['0x231477F0:UP', 0]] },
      { name: 'Vehicle brake / reverse', about: 'Brake or reverse in land vehicles.', targets: [['INPUT_VEH_BRAKE', 0], ['INPUT_VEH_CAR_BRAKE', 0], ['0x231477F0:DOWN', 0], ['0x377FA74F', 0]] },
      { name: 'Vehicle steer left', about: 'Steer left in land vehicles.', targets: [['INPUT_VEH_CAR_TURN_LEFT_ONLY', 0], ['INPUT_VEH_CAR_TURN_LR:LEFT', 0], ['INPUT_VEH_MOVE_LEFT_ONLY', 0], ['INPUT_VEH_MOVE_LR:LEFT', 0]] },
      { name: 'Vehicle steer right', about: 'Steer right in land vehicles.', targets: [['INPUT_VEH_CAR_TURN_LR:RIGHT', 0], ['INPUT_VEH_CAR_TURN_RIGHT_ONLY', 0], ['INPUT_VEH_MOVE_LR:RIGHT', 0], ['INPUT_VEH_MOVE_RIGHT_ONLY', 0]] },
      { name: 'Vehicle handbrake', about: 'Vehicle handbrake and jump.', targets: [['INPUT_VEH_HANDBRAKE', 0], ['INPUT_VEH_JUMP', 0], ['0x413686D7', 0]] },
      { name: 'Vehicle horn', about: 'Sound horn in vehicles.', targets: [['INPUT_VEH_HORN', 0]] },
      { name: 'Vehicle headlights', about: 'Toggle headlights and convertible roof in vehicles.', targets: [['INPUT_VEH_HEADLIGHT', 0], ['INPUT_VEH_HEADLIGHT_NEXT', 0], ['INPUT_VEH_ROOF', 0]] },
      { name: 'Vehicle radio wheel', about: 'Open radio wheel / vehicle menu while driving.', targets: [['0x3C99CA5C', 0], ['INPUT_VEH_OPEN_VEHICLE_MENU', 0]] },
    ],
  },
  {
    heading: 'Aircraft & Boats',
    items: [
      { name: 'Aircraft / Boat throttle up', about: 'Increase throttle in aircraft and boats.', targets: [['INPUT_VEH_BOAT_ACCELERATE', 0], ['INPUT_VEH_FLY_THROTTLE_UP', 0], ['INPUT_VEH_OAR_DRIVEN_BOAT_ACCELERATE', 0], ['INPUT_VEH_PLANE_THROTTLE_UP', 0]] },
      { name: 'Aircraft / Boat throttle dn', about: 'Decrease throttle or brake in aircraft and boats.', targets: [['INPUT_VEH_BOAT_BRAKE', 0], ['INPUT_VEH_FLY_THROTTLE_DOWN', 0], ['INPUT_VEH_PLANE_THROTTLE_DOWN', 0]] },
      { name: 'Aircraft pitch forward', about: 'Pitch aircraft / submarine nose down.', targets: [['INPUT_VEH_FLY_PITCH_UD:UP', 0], ['INPUT_VEH_FLY_PITCH_UP_ONLY', 0], ['INPUT_VEH_PLANE_PITCH_UD:UP', 0], ['INPUT_VEH_PLANE_PITCH_UP_ONLY', 0], ['INPUT_VEH_SUB_PITCH_UP_ONLY', 0]] },
      { name: 'Aircraft pitch back', about: 'Pitch aircraft / submarine nose up.', targets: [['INPUT_VEH_FLY_PITCH_DOWN_ONLY', 0], ['INPUT_VEH_FLY_PITCH_UD:DOWN', 0], ['INPUT_VEH_PLANE_PITCH_DOWN_ONLY', 0], ['INPUT_VEH_PLANE_PITCH_UD:DOWN', 0], ['INPUT_VEH_SUB_PITCH_DOWN_ONLY', 0]] },
      { name: 'Aircraft roll left', about: 'Roll aircraft left.', targets: [['INPUT_VEH_FLY_ROLL_LEFT_ONLY', 0], ['INPUT_VEH_FLY_ROLL_LR:LEFT', 0], ['INPUT_VEH_PLANE_ROLL_LEFT_ONLY', 0], ['INPUT_VEH_PLANE_ROLL_LR:LEFT', 0]] },
      { name: 'Aircraft roll right', about: 'Roll aircraft right.', targets: [['INPUT_VEH_FLY_ROLL_LR:RIGHT', 0], ['INPUT_VEH_FLY_ROLL_RIGHT_ONLY', 0], ['INPUT_VEH_PLANE_ROLL_LR:RIGHT', 0], ['INPUT_VEH_PLANE_ROLL_RIGHT_ONLY', 0]] },
      { name: 'Aircraft yaw left', about: 'Yaw / rudder left in helicopters and planes.', targets: [['INPUT_VEH_FLY_YAW_LEFT', 0]] },
      { name: 'Aircraft yaw right', about: 'Yaw / rudder right in helicopters and planes.', targets: [['INPUT_VEH_FLY_YAW_RIGHT', 0]] },
      { name: 'Aircraft VTOL / flight mode', about: 'Toggle VTOL / vertical flight mode.', targets: [['INPUT_VEH_FLY_VERTICAL_FLIGHT_MODE', 0]] },
    ],
  },
]

const NK_CORE_LIST: NkCoreControl[] = NK_CORE_SECTIONS.flatMap(sec => sec.items)

const KB_MAIN_ROWS: Array<Array<{ code?: number; cap?: string; w?: number; gap?: number; f10?: boolean }>> = [
  [
    { code: 0x1b, cap: 'Esc' }, { gap: 12 },
    { code: 0x70, cap: 'F1' }, { code: 0x71, cap: 'F2' }, { code: 0x72, cap: 'F3' }, { code: 0x73, cap: 'F4' }, { gap: 8 },
    { code: 0x74, cap: 'F5' }, { code: 0x75, cap: 'F6' }, { code: 0x76, cap: 'F7' }, { code: 0x77, cap: 'F8' }, { gap: 8 },
    { code: 0x78, cap: 'F9' }, { code: 0x79, cap: 'F10', f10: true }, { code: 0x7a, cap: 'F11' }, { code: 0x7b, cap: 'F12' },
  ],
  [
    { code: 0xc0, cap: '`' }, { code: 0x31, cap: '1' }, { code: 0x32, cap: '2' }, { code: 0x33, cap: '3' },
    { code: 0x34, cap: '4' }, { code: 0x35, cap: '5' }, { code: 0x36, cap: '6' }, { code: 0x37, cap: '7' },
    { code: 0x38, cap: '8' }, { code: 0x39, cap: '9' }, { code: 0x30, cap: '0' }, { code: 0xbd, cap: '-' },
    { code: 0xbb, cap: '=' }, { code: 0x08, cap: 'Back', w: 58 },
  ],
  [
    { code: 0x09, cap: 'Tab', w: 48 }, { code: 0x51, cap: 'Q' }, { code: 0x57, cap: 'W' }, { code: 0x45, cap: 'E' },
    { code: 0x52, cap: 'R' }, { code: 0x54, cap: 'T' }, { code: 0x59, cap: 'Y' }, { code: 0x55, cap: 'U' },
    { code: 0x49, cap: 'I' }, { code: 0x4f, cap: 'O' }, { code: 0x50, cap: 'P' }, { code: 0xdb, cap: '[' },
    { code: 0xdd, cap: ']' }, { code: 0xdc, cap: '\\', w: 46 },
  ],
  [
    { code: 0x14, cap: 'Caps', w: 56 }, { code: 0x41, cap: 'A' }, { code: 0x53, cap: 'S' }, { code: 0x44, cap: 'D' },
    { code: 0x46, cap: 'F' }, { code: 0x47, cap: 'G' }, { code: 0x48, cap: 'H' }, { code: 0x4a, cap: 'J' },
    { code: 0x4b, cap: 'K' }, { code: 0x4c, cap: 'L' }, { code: 0xba, cap: ';' }, { code: 0xde, cap: "'" },
    { code: 0x0d, cap: 'Enter', w: 72 },
  ],
  [
    { code: 0xa0, cap: 'LShift', w: 70 }, { code: 0x5a, cap: 'Z' }, { code: 0x58, cap: 'X' }, { code: 0x43, cap: 'C' },
    { code: 0x56, cap: 'V' }, { code: 0x42, cap: 'B' }, { code: 0x4e, cap: 'N' }, { code: 0x4d, cap: 'M' },
    { code: 0xbc, cap: ',' }, { code: 0xbe, cap: '.' }, { code: 0xbf, cap: '/' }, { code: 0xa1, cap: 'RShift', w: 86 },
  ],
  [
    { code: 0xa2, cap: 'LCtrl', w: 46 }, { code: 0x5b, cap: 'Win', w: 40 }, { code: 0xa4, cap: 'LAlt', w: 40 },
    { code: 0x20, cap: 'Space', w: 190 },
    { code: 0xa5, cap: 'RAlt', w: 40 }, { code: 0x5d, cap: 'Menu', w: 40 }, { code: 0xa3, cap: 'RCtrl', w: 46 },
  ],
]

const KB_NAV_ROWS: Array<Array<{ code?: number; cap?: string; spacer?: boolean }>> = [
  [{ code: 0x2c, cap: 'PrtSc' }, { code: 0x91, cap: 'ScrLk' }, { code: 0x13, cap: 'Pause' }],
  [{ code: 0x2d, cap: 'Ins' }, { code: 0x24, cap: 'Home' }, { code: 0x21, cap: 'PgUp' }],
  [{ code: 0x2e, cap: 'Del' }, { code: 0x23, cap: 'End' }, { code: 0x22, cap: 'PgDn' }],
  [{ spacer: true }, { spacer: true }, { spacer: true }],
  [{ spacer: true }, { code: 0x26, cap: 'Up' }, { spacer: true }],
  [{ code: 0x25, cap: 'Left' }, { code: 0x28, cap: 'Down' }, { code: 0x27, cap: 'Right' }],
]

const KB_NUMPAD_ROWS: Array<Array<{ code?: number; cap?: string; w?: number; spacer?: boolean }>> = [
  [{ spacer: true }, { spacer: true }, { spacer: true }, { spacer: true }],
  [{ code: 0x90, cap: 'NumLk' }, { code: 0x6f, cap: 'Num /' }, { code: 0x6a, cap: 'Num *' }, { code: 0x6d, cap: 'Num -' }],
  [{ code: 0x67, cap: 'Num 7' }, { code: 0x68, cap: 'Num 8' }, { code: 0x69, cap: 'Num 9' }, { code: 0x6b, cap: 'Num +' }],
  [{ code: 0x64, cap: 'Num 4' }, { code: 0x65, cap: 'Num 5' }, { code: 0x66, cap: 'Num 6' }, { spacer: true }],
  [{ code: 0x61, cap: 'Num 1' }, { code: 0x62, cap: 'Num 2' }, { code: 0x63, cap: 'Num 3' }, { code: 0xfd, cap: 'NumEnt' }],
  [{ code: 0x60, cap: 'Num 0', w: 72 }, { code: 0x6e, cap: 'Num .' }, { spacer: true }],
]

const MOUSE_BUTTONS: Array<{ code: number; cap: string }> = [
  { code: 0x1000, cap: 'L-Click' },
  { code: 0x1001, cap: 'R-Click' },
  { code: 0x1002, cap: 'Middle' },
  { code: 0x1008, cap: 'Wheel Up' },
  { code: 0x1009, cap: 'Wheel Dn' },
  { code: 0x1003, cap: 'Mouse 4' },
  { code: 0x1004, cap: 'Mouse 5' },
]

let catalogPromise: Promise<CatalogData> | null = null
let catalogData: CatalogData | null = null
let vodkaDefaults: KeymapState | null = null
let keymapState: KeymapState | null = null
let actionMap: Map<string, CatalogAction> = new Map()
let conflicts: KeyConflict[] = []
let payloadMeta: NativeKeymapPayload | null = null
let loadError: string | null = null
let loading = false
let advFilter: 'all' | 'bound' | 'modified' | 'extra' | 'conflicts' | 'routed' | 'hex' = 'all'
let advGroup = ''
let advShowAll = false
let nkSearch = ''
let selectedInspectKey: number | null = null
let showConflictsDrawer = false
let hideNumpad = false
let captureTarget: CaptureTarget | null = null
const openDisclosures = new Set<string>()
const expandedClusters = new Set<string>()
const collapsedSections = new Set<string>(['System, Replay & Extras'])
let saveQueue: Promise<void> = Promise.resolve()

async function ensureCatalog(): Promise<CatalogData> {
  if (catalogData) return catalogData
  if (!catalogPromise) {
    catalogPromise = fetch('./keymap-catalog.json')
      .then(res => {
        if (!res.ok) throw new Error(`HTTP ${res.status} loading keymap-catalog.json`)
        return res.json() as Promise<CatalogData>
      })
      .then(data => {
        catalogData = data
        vodkaDefaults = applyKeymapPreset(data, 'vodka')
        actionMap = new Map(data.actions.map(a => [a.id, a]))
        return data
      })
      .catch(err => {
        catalogPromise = null
        throw err
      })
  }
  return catalogPromise
}

export function isNativeKeymapActive(): boolean {
  if (payloadMeta) return payloadMeta.nativeKbm
  return loading || loadError !== null
}

export function isNativeKeymapCapturing(): boolean {
  return captureTarget !== null
}

function recompute(): void {
  if (!catalogData || !keymapState) return
  conflicts = computeConflicts(catalogData, keymapState)
}

export async function refreshNativeKeymap(notify = false): Promise<void> {
  if (typeof window === 'undefined' || typeof fetch !== 'function') return
  const { larpExe, dataDir } = state.config.paths
  if (!dataDir) return
  loading = true
  loadError = null
  try {
    const [catalog, payload] = await Promise.all([
      ensureCatalog(),
      invoke<NativeKeymapPayload>('load_native_keymap', { larpExe, dataDir }),
    ])
    payloadMeta = payload
    const parsed = parseUserXml(catalog, payload.xml)
    keymapState = parsed.state
    recompute()
    if (notify) setNotice('Reloaded keymappings.xml from disk.')
  } catch (err) {
    loadError = err instanceof Error ? err.message : String(err)
    if (notify) setNotice(loadError, true)
  } finally {
    loading = false
    if (state.tab === 'Settings' && (state.settingsTab === 'keybinds' || state.settingsTab === 'controls')) {
      views.drawSettingsTabContent()
    }
  }
}

function redrawIfOpen(): void {
  if (state.tab === 'Settings' && (state.settingsTab === 'keybinds' || state.settingsTab === 'controls')) {
    views.drawSettingsTabContent()
  }
}

function persistKeymapXml(toastText: string): void {
  if (!catalogData || !keymapState || !payloadMeta) return
  const { larpExe, dataDir } = state.config.paths
  const xml = renderUserXml(catalogData, keymapState)
  const expectedDigest = payloadMeta.digest
  state.savingCount++
  updateSyncPill()
  saveQueue = saveQueue
    .then(async () => {
      const next = await invoke<NativeKeymapPayload>('save_native_keymap', {
        larpExe,
        dataDir,
        expectedDigest,
        xml,
      })
      payloadMeta = next
      flashSaved(toastText)
      redrawIfOpen()
    })
    .catch(err => {
      const msg = err instanceof Error ? err.message : String(err)
      if (msg.includes('keymap-changed')) {
        setNotice('keymappings.xml changed on disk. Reloading latest file.', true)
        void refreshNativeKeymap(false)
      } else {
        setNotice(msg, true)
      }
    })
    .finally(() => {
      state.savingCount = Math.max(0, state.savingCount - 1)
      updateSyncPill()
    })
}

function saveModeOptions(nativeKbm: boolean, flightMouse: boolean, toastText: string): void {
  const { larpExe, dataDir } = state.config.paths
  state.savingCount++
  updateSyncPill()
  saveQueue = saveQueue
    .then(async () => {
      const next = await invoke<NativeKeymapPayload>('save_native_kbm_options', {
        larpExe,
        dataDir,
        nativeKbm,
        flightMouse,
      })
      payloadMeta = next
      if (catalogData && keymapState === null) {
        keymapState = parseUserXml(catalogData, next.xml).state
        recompute()
      }
      flashSaved(toastText)
      redrawIfOpen()
    })
    .catch(err => setNotice(err instanceof Error ? err.message : String(err), true))
    .finally(() => {
      state.savingCount = Math.max(0, state.savingCount - 1)
      updateSyncPill()
    })
}

export function handleNativeKeymapToggle(target: HTMLElement): boolean {
  const id = target.dataset?.nkDisclosure
  if (!id) return false
  if ((target as HTMLDetailsElement).open) openDisclosures.add(id)
  else openDisclosures.delete(id)
  return true
}

export function applyNativeCaptureCode(code: number | null): void {
  if (!captureTarget || !catalogData || !keymapState) return
  const target = captureTarget
  captureTarget = null
  if (target.kind === 'core') {
    const ctrl = NK_CORE_LIST[target.coreIndex]
    if (ctrl) {
      for (const [id, slot] of ctrl.targets) {
        if (!keymapState[id]) keymapState[id] = [null, null]
        keymapState[id][slot] = code
      }
    }
  } else if (target.kind === 'cluster') {
    for (const t of target.cluster.targets) {
      if (!keymapState[t.id]) keymapState[t.id] = [null, null]
      keymapState[t.id][t.slot] = code
    }
  } else {
    if (!keymapState[target.actionId]) keymapState[target.actionId] = [null, null]
    keymapState[target.actionId][target.slot] = code
  }
  recompute()
  redrawIfOpen()
  persistKeymapXml(code === null ? 'Slot cleared' : `Bound to ${humanKey(catalogData, code)}`)
}

export function handleNativeKeydown(event: KeyboardEvent): boolean {
  if (!captureTarget) return false
  event.preventDefault()
  event.stopPropagation()
  if (event.key === 'Escape') {
    captureTarget = null
    redrawIfOpen()
    return true
  }
  const code = DOM_CODE_TO_PARAM[event.code]
  if (code !== undefined) applyNativeCaptureCode(code)
  return true
}

export function handleNativeMousedown(event: MouseEvent): boolean {
  if (!captureTarget) return false
  const target = event.target as HTMLElement | null
  if (target?.closest('[data-nk-capture-keep], .nk-key')) return false
  event.preventDefault()
  event.stopPropagation()
  const map: Record<number, number> = { 0: 0x1000, 1: 0x1002, 2: 0x1001, 3: 0x1003, 4: 0x1004 }
  const code = map[event.button]
  if (code !== undefined) applyNativeCaptureCode(code)
  return true
}

export function handleNativeWheel(event: WheelEvent): boolean {
  if (!captureTarget || event.deltaY === 0) return false
  event.preventDefault()
  event.stopPropagation()
  applyNativeCaptureCode(event.deltaY < 0 ? 0x1008 : 0x1009)
  return true
}

export function renderNativeModeHeader(showLegacyNote = false): string {
  const nativeOn = payloadMeta?.nativeKbm ?? true
  const flightOn = payloadMeta?.flightMouse ?? false
  const autoCenter = state.bindingsState?.vehicleAutoCenter ?? 'auto'
  return `
    <div class="adv-section">
      <h3 class="adv-section-title">Keyboard &amp; Mouse Mode</h3>
      <div class="flat-rows">
        <div class="setting-row">
          <div class="setting-info">
            <div class="setting-label-row"><span class="setting-label">Native PC Keyboard &amp; Mouse</span></div>
            <p class="setting-desc">Routes keys and mouse directly through GTA's engine actions (keymappings.xml) with action-aware icons. Turn off to use Xbox controller emulation (bindings.ini).</p>
          </div>
          <div class="setting-control-cell">
            <label class="switch">
              <input type="checkbox" data-nk-toggle="nativeKbm"${nativeOn ? ' checked' : ''}>
              <span class="switch-track"><span class="switch-thumb"></span></span>
            </label>
          </div>
        </div>
        ${
          nativeOn
            ? `<div class="setting-row">
                <div class="setting-info">
                  <div class="setting-label-row"><span class="setting-label">Aircraft Flight Mouse</span></div>
                  <p class="setting-desc">Steer planes and helicopters with the mouse while in a pilot seat (applies on next start).</p>
                </div>
                <div class="setting-control-cell">
                  <label class="switch">
                    <input type="checkbox" data-nk-toggle="flightMouse"${flightOn ? ' checked' : ''}>
                    <span class="switch-track"><span class="switch-thumb"></span></span>
                  </label>
                </div>
              </div>`
            : ''
        }
        ${
          state.bindingsState
            ? `<div class="setting-row">
                <div class="setting-info">
                  <div class="setting-label-row"><span class="setting-label">Vehicle Camera Auto-Center</span></div>
                  <p class="setting-desc">Auto keeps the camera free for 1.5s after mouse movement. F8 cycles modes live in-game.</p>
                </div>
                <div class="setting-control-cell">
                  ${renderChoices('kb-autocenter', 'vehicleAutoCenter', 'Vehicle camera auto-center', autoCenter, autoCenterOptions)}
                </div>
              </div>`
            : ''
        }
        ${
          showLegacyNote
            ? `<div class="setting-row"><div class="setting-info"><p class="setting-desc">Legacy controller-emulation mode active: editing <strong>bindings.ini</strong> below.</p></div></div>`
            : ''
        }
      </div>
    </div>`
}

function keyUsageMap(data: CatalogData, st: KeymapState) {
  const map = new Map<number, { actions: CatalogAction[]; custom: boolean; routed: boolean; conflict: boolean }>()
  const conflictKeys = new Set(conflicts.map(c => c.keyCode))
  for (const a of data.actions) {
    const s = st[a.id] || a.defaults
    const isCustom = s[0] !== a.defaults[0] || s[1] !== a.defaults[1]
    const isRouted = Boolean(a.route || a.prompt_route || s.includes(0x1b))
    for (const k of s) {
      if (k === null || k === undefined) continue
      let entry = map.get(k)
      if (!entry) {
        entry = { actions: [], custom: false, routed: false, conflict: conflictKeys.has(k) }
        map.set(k, entry)
      }
      entry.actions.push(a)
      if (isCustom) entry.custom = true
      if (isRouted) entry.routed = true
    }
  }
  return map
}

function renderKeyGrid(
  rows: Array<Array<{ code?: number; cap?: string; w?: number; gap?: number; f10?: boolean; spacer?: boolean }>>,
  usage: ReturnType<typeof keyUsageMap>,
): string {
  return `<div class="nk-kb-grid">${rows
    .map(
      r =>
        `<div class="nk-kb-row">${r
          .map(item => {
            if (item.gap) return `<div class="nk-kb-gap" style="width:${item.gap}px"></div>`
            if (item.spacer || item.code === undefined) return '<div class="nk-kb-spacer"></div>'
            const u = usage.get(item.code)
            const cls = [
              'nk-key',
              u ? 'is-bound' : '',
              u?.custom ? 'is-custom' : '',
              u?.conflict ? 'is-conflict' : '',
              selectedInspectKey === item.code ? 'is-selected' : '',
            ]
              .filter(Boolean)
              .join(' ')
            const style = item.w ? ` style="min-width:${item.w}px"` : ''
            return `<button type="button" class="${cls}"${style} data-nk-key="${item.code}"><span>${esc(item.cap ?? '')}</span>${
              u ? `<span class="nk-key-count">${u.actions.length}</span>` : '<span class="nk-key-count">&nbsp;</span>'
            }${u?.routed ? '<i class="nk-route-dot"></i>' : ''}</button>`
          })
          .join('')}</div>`,
    )
    .join('')}</div>`
}

function renderCaptureModal(data: CatalogData): string {
  if (!captureTarget) return ''
  const heading =
    captureTarget.kind === 'core'
      ? `Rebind: ${NK_CORE_LIST[captureTarget.coreIndex]?.name ?? 'Control'}`
      : captureTarget.kind === 'cluster'
        ? `Rebind: ${captureTarget.cluster.title} (${captureTarget.cluster.targets.length} actions)`
        : `Rebind: ${actionMap.get(captureTarget.actionId)?.label ?? captureTarget.actionId} (Slot ${captureTarget.slot + 1})`
  return `
    <div class="nk-modal-backdrop" role="dialog" aria-modal="true">
      <div class="nk-modal-card">
        <div class="nk-kb-head">
          <strong>${esc(heading)}</strong>
          <button type="button" class="btn sm ghost" data-nk-capture-cancel="1" data-nk-capture-keep="1">Cancel</button>
        </div>
        <div class="nk-capture-box">Press any keyboard key, mouse button, or scroll wheel — or click a key on the keyboard behind this dialog.</div>
        <div class="nk-quick-mouse">
          <span class="kb-toolbar-hint">Mouse:</span>
          ${MOUSE_BUTTONS.map(
            m => `<button type="button" class="btn sm ghost" data-nk-quick="${m.code}" data-nk-capture-keep="1">${esc(m.cap)}</button>`,
          ).join('')}
        </div>
        <div class="nk-banner-actions">
          <button type="button" class="btn sm ghost" data-nk-quick="27" data-nk-capture-keep="1">Bind Esc</button>
          <button type="button" class="btn sm danger" data-nk-clear-slot="1" data-nk-capture-keep="1">Clear Slot</button>
          <button type="button" class="btn sm ghost" data-nk-capture-cancel="1" data-nk-capture-keep="1">Cancel (Esc)</button>
        </div>
      </div>
    </div>`
}

function renderNkDisclosure(id: string, title: string, subtitle: string, body: string, forceOpen = false): string {
  const isOpen = forceOpen || openDisclosures.has(id)
  return `
    <details class="card adv-disclosure" data-nk-disclosure="${esc(id)}"${isOpen ? ' open' : ''}>
      <summary>
        <span class="card-head-left">
          <span class="card-title">${esc(title)}</span>
          <span class="card-subtitle">${esc(subtitle)}</span>
        </span>
        <span class="chevron">${icons.chevron}</span>
      </summary>
      <div class="nk-disclosure-body" style="padding:12px 14px;display:flex;flex-direction:column;gap:12px">${body}</div>
    </details>`
}

function renderNkCoreSections(data: CatalogData, st: KeymapState, q: string): string {
  let coreOffset = 0
  return NK_CORE_SECTIONS.map(sec => {
    const startIdx = coreOffset
    coreOffset += sec.items.length
    const rows = sec.items
      .map((item, relIdx) => ({ item, idx: startIdx + relIdx }))
      .filter(({ item }) => {
        if (!q) return true
        const vals = item.targets.map(([id, slot]) => (st[id] || [null, null])[slot])
        const keyText = vals.map(v => `${humanKey(data, v)} ${firstName(data, v) ?? ''}`).join(' ')
        const hay = `${item.name} ${item.about} ${sec.heading} ${keyText} ${item.targets.map(([id]) => id).join(' ')}`.toLowerCase()
        return hay.includes(q)
      })
    if (!rows.length) return ''
    return `
      <div class="adv-section">
        <h3 class="adv-section-title">${esc(sec.heading)}</h3>
        <div class="flat-rows">
          ${rows
            .map(({ item, idx }) => {
              const vals = item.targets.map(([id, slot]) => (st[id] || [null, null])[slot])
              const uniq = Array.from(new Set(vals))
              const allSame = uniq.length === 1
              const cur = allSame ? uniq[0] : undefined
              const disp = allSame ? humanKey(data, cur) : 'Mixed'
              const isCustom = item.targets.some(([id, slot]) => {
                const def = vodkaDefaults?.[id]?.[slot] ?? actionMap.get(id)?.defaults[slot] ?? null
                return (st[id] || [null, null])[slot] !== def
              })
              return `
                <div class="setting-row">
                  <div class="setting-info">
                    <div class="setting-label-row">
                      <span class="setting-label">${esc(item.name)}</span>
                      <span class="kb-pad-tag">${item.targets.length}</span>
                    </div>
                    <p class="setting-desc">${esc(item.about)}</p>
                  </div>
                  <div class="setting-control-cell">
                    <div class="nk-banner-actions">
                      <button type="button" class="btn sm${isCustom ? '' : ' ghost'}" data-nk-cap-core="${idx}">${esc(disp)}</button>
                      ${cur !== null ? `<button type="button" class="btn sm ghost" data-nk-clear-core="${idx}" title="Clear binding">Clear</button>` : ''}
                      ${isCustom ? `<button type="button" class="btn sm ghost" data-nk-reset-core="${idx}">Reset</button>` : ''}
                    </div>
                  </div>
                </div>`
            })
            .join('')}
        </div>
      </div>`
  }).join('')
}

function renderNkGroupedSections(data: CatalogData, st: KeymapState, q: string, conflictIds: Set<string>): { html: string; matched: number } {
  const bySection = new Map<string, SimpleCluster[]>()
  for (const cl of data.simpleControls) {
    let arr = bySection.get(cl.section)
    if (!arr) {
      arr = []
      bySection.set(cl.section, arr)
    }
    arr.push(cl)
  }
  let matched = 0
  const html = [...bySection.entries()]
    .map(([sec, clusters]) => {
      const filtered = clusters.filter(cl => {
        if (!q) return true
        const cur = cl.targets
          .map(t => `${humanKey(data, (st[t.id] || [null, null])[t.slot])} ${firstName(data, (st[t.id] || [null, null])[t.slot]) ?? ''}`)
          .join(' ')
        const hay = `${cl.title} ${sec} ${cl.pad_human} ${cur} ${cl.targets.map(t => `${t.id} ${actionMap.get(t.id)?.resolved_name ?? ''}`).join(' ')}`.toLowerCase()
        return hay.includes(q)
      })
      if (!filtered.length) return ''
      matched += filtered.length
      const collapsed = !q && collapsedSections.has(sec)
      const cards = collapsed
        ? ''
        : `<div class="nk-cluster-grid">${filtered
            .map(cl => {
              const vals = cl.targets.map(t => (st[t.id] || [null, null])[t.slot])
              const uniq = Array.from(new Set(vals))
              const allSame = uniq.length === 1
              const disp = allSame ? humanKey(data, uniq[0]) : 'Mixed'
              const isCustom = cl.targets.some(t => {
                const a = actionMap.get(t.id)!
                return (st[t.id] || a.defaults)[t.slot] !== a.defaults[t.slot]
              })
              const isConf = cl.targets.some(t => conflictIds.has(t.id))
              const isExp = expandedClusters.has(cl.id)
              const membersHtml = isExp
                ? `<div class="nk-members">${cl.targets
                    .map(t => {
                      const a = actionMap.get(t.id)!
                      const cur = (st[t.id] || a.defaults)[t.slot]
                      return `<div class="nk-member-row">
                        <span><code>${esc(t.id)}</code> (${esc(a.group)}, S${t.slot + 1})</span>
                        <button type="button" class="btn sm ghost" data-nk-cap-action="${esc(t.id)}" data-nk-cap-slot="${t.slot}">${esc(humanKey(data, cur))}</button>
                      </div>`
                    })
                    .join('')}</div>`
                : ''
              return `<div class="nk-cluster-card${isCustom ? ' is-custom' : ''}${isConf ? ' is-conflict' : ''}">
                <div class="nk-cluster-top">
                  <div>
                    <strong>${esc(cl.title)}</strong>
                    <div class="nk-badges">
                      <span class="nk-badge">${esc(cl.pad_human)}</span>
                      <span class="nk-badge">${cl.targets.length} action${cl.targets.length > 1 ? 's' : ''}</span>
                      ${cl.routes.slice(0, 1).map(r => `<span class="nk-badge route">${esc(r)}</span>`).join('')}
                    </div>
                  </div>
                  <button type="button" class="btn sm" data-nk-cap-cluster="${esc(cl.id)}">${esc(disp)}</button>
                </div>
                <div class="nk-banner-actions">
                  <button type="button" class="btn sm ghost" data-nk-toggle-cluster="${esc(cl.id)}">${isExp ? 'Hide' : 'Details'}</button>
                  ${isCustom ? `<button type="button" class="btn sm ghost" data-nk-reset-cluster="${esc(cl.id)}">Reset</button>` : ''}
                </div>
                ${membersHtml}
              </div>`
            })
            .join('')}</div>`
      return `<div class="nk-section">
        <div class="nk-kb-head">
          <h3 class="adv-section-title">${esc(sec)} (${filtered.length})</h3>
          <button type="button" class="btn sm ghost" data-nk-toggle-sec="${esc(sec)}">${collapsed ? 'Show' : 'Hide'}</button>
        </div>
        ${cards}
      </div>`
    })
    .join('')
  return { html, matched }
}

function renderNkFullActions(data: CatalogData, st: KeymapState, q: string, conflictIds: Set<string>): { html: string; matched: number } {
  const groups = Array.from(new Set(data.actions.map(a => a.group))).sort()
  const filtered = data.actions.filter(a => {
    const s = st[a.id] || a.defaults
    if (advGroup && a.group !== advGroup) return false
    if (advFilter === 'bound' && s[0] === null && s[1] === null) return false
    if (advFilter === 'modified' && ((s[0] === a.defaults[0] && s[1] === a.defaults[1]) || (a.defaults[0] === null && a.defaults[1] === null))) return false
    if (advFilter === 'extra' && !(a.defaults[0] === null && a.defaults[1] === null && (s[0] !== null || s[1] !== null))) return false
    if (advFilter === 'conflicts' && !conflictIds.has(a.id)) return false
    if (advFilter === 'routed' && !a.route && !a.prompt_route) return false
    if (advFilter === 'hex' && !a.id.startsWith('0x')) return false
    if (q) {
      const hay = `${a.id} ${a.label} ${a.group} ${a.pad_human} ${a.resolved_name ?? ''} ${humanKey(data, s[0])} ${humanKey(data, s[1])}`.toLowerCase()
      if (!hay.includes(q)) return false
    }
    return true
  })
  const limit = advShowAll || q || advFilter !== 'all' || advGroup ? filtered.length : 250
  const shown = filtered.slice(0, limit)
  const html = `
    <div class="nk-banner-actions">
      ${(['all', 'bound', 'modified', 'extra', 'conflicts', 'routed', 'hex'] as const)
        .map(
          f => `<button type="button" class="btn sm${advFilter === f ? '' : ' ghost'}" data-nk-adv-filter="${f}">${esc(f.toUpperCase())}</button>`,
        )
        .join('')}
      <select class="input" style="max-width:190px" data-nk-adv-group="1">
        <option value="">All Groups</option>
        ${groups.map(g => `<option value="${esc(g)}"${advGroup === g ? ' selected' : ''}>${esc(g)}</option>`).join('')}
      </select>
    </div>
    <div class="nk-table-wrap">
      <table class="nk-table">
        <thead><tr><th>Action</th><th>Group</th><th>Pad</th><th>Slot 1</th><th>Slot 2</th><th>Reset</th></tr></thead>
        <tbody>
          ${shown
            .map(a => {
              const s = st[a.id] || a.defaults
              const mod = s[0] !== a.defaults[0] || s[1] !== a.defaults[1]
              return `<tr>
                <td><strong>${esc(a.label)}</strong><br><code>${esc(a.id)}</code></td>
                <td>${esc(a.group)}</td>
                <td>${esc(a.pad_human)}</td>
                <td><button type="button" class="btn sm ghost" data-nk-cap-action="${esc(a.id)}" data-nk-cap-slot="0">${esc(humanKey(data, s[0]))}</button></td>
                <td><button type="button" class="btn sm ghost" data-nk-cap-action="${esc(a.id)}" data-nk-cap-slot="1">${esc(humanKey(data, s[1]))}</button></td>
                <td>${mod ? `<button type="button" class="btn sm ghost" data-nk-reset-action="${esc(a.id)}">Reset</button>` : '—'}</td>
              </tr>`
            })
            .join('')}
        </tbody>
      </table>
    </div>
    ${
      filtered.length > shown.length
        ? `<div class="nk-kb-head"><span class="kb-toolbar-hint">Showing ${shown.length} of ${filtered.length} actions.</span><button type="button" class="btn sm ghost" data-nk-action="adv-show-all">Show all ${filtered.length}</button></div>`
        : ''
    }`
  return { html, matched: filtered.length }
}

export function renderNativeKeymapTab(): string {
  const modeHeader = renderNativeModeHeader(false)
  if (loading && !catalogData) {
    return `${modeHeader}<div class="empty-state">Loading Native PC Keymap Configurator…</div>`
  }
  if (loadError || !catalogData || !keymapState || !payloadMeta) {
    return `${modeHeader}<div class="empty-state">${esc(loadError ?? 'Could not load keymappings.xml.')}
      <div style="margin-top:10px"><button type="button" class="btn sm" data-nk-action="reload">Retry</button></div>
    </div>`
  }

  const data = catalogData
  const st = keymapState
  const stats = getStats(data, st, conflicts)
  const usage = keyUsageMap(data, st)
  const q = nkSearch.trim().toLowerCase()
  const conflictIds = new Set<string>()
  for (const c of conflicts) {
    conflictIds.add(c.first)
    conflictIds.add(c.second)
  }

  const inspectorHtml =
    selectedInspectKey !== null
      ? (() => {
          const u = usage.get(selectedInspectKey)
          const kname = firstName(data, selectedInspectKey) || `0x${selectedInspectKey.toString(16)}`
          return `
            <div class="nk-inspector">
              <div class="nk-kb-head">
                <strong>${esc(humanKey(data, selectedInspectKey))} (${esc(kname)}) — ${u ? u.actions.length : 0} action(s)</strong>
                <button type="button" class="btn sm ghost" data-nk-action="close-inspector">Close</button>
              </div>
              <div class="nk-inspector-list">
                ${
                  u && u.actions.length
                    ? u.actions
                        .map(
                          a => `<div class="nk-inspector-item"><strong>${esc(a.label)}</strong><br><span class="kb-toolbar-hint">${esc(a.id)} · ${esc(a.group)} · ${esc(a.pad_human)}</span></div>`,
                        )
                        .join('')
                    : '<div class="kb-toolbar-hint">No actions bound to this key.</div>'
                }
              </div>
            </div>`
        })()
      : ''

  const conflictsHtml = showConflictsDrawer
    ? `<div class="nk-kb-card">
        <div class="nk-kb-head">
          <strong>Detected Conflicts (${conflicts.length})</strong>
          <button type="button" class="btn sm ghost" data-nk-action="close-conflicts">Close</button>
        </div>
        ${
          conflicts.length === 0
            ? '<div class="kb-toolbar-hint">No real conflicts detected under native keymap routing rules.</div>'
            : `<div class="nk-inspector-list">${conflicts
                .slice(0, 60)
                .map(
                  c => `<div class="nk-inspector-item"><strong>${esc(humanKey(data, c.keyCode))}</strong> (${esc(c.keyName)})<br>${esc(c.first)} × ${esc(c.second)}</div>`,
                )
                .join('')}</div>`
        }
      </div>`
    : ''

  const coreHtml = renderNkCoreSections(data, st, q)
  const grouped = renderNkGroupedSections(data, st, q, conflictIds)
  const fullActions = renderNkFullActions(data, st, q, conflictIds)
  const visualKbHtml = `
    <div class="nk-kb-head">
      <span class="kb-toolbar-hint">Click any key or mouse button to inspect its bound actions.</span>
      <button type="button" class="btn sm ghost" data-nk-action="toggle-numpad">${hideNumpad ? 'Show Numpad' : 'Hide Numpad (TKL)'}</button>
    </div>
    <div class="nk-kb-scroll">
      <div class="nk-kb-layout">
        ${renderKeyGrid(KB_MAIN_ROWS, usage)}
        ${renderKeyGrid(KB_NAV_ROWS, usage)}
        ${hideNumpad ? '' : renderKeyGrid(KB_NUMPAD_ROWS, usage)}
        <div class="nk-kb-mouse">${MOUSE_BUTTONS.map(m => {
          const u = usage.get(m.code)
          const cls = [
            'nk-key',
            u ? 'is-bound' : '',
            u?.custom ? 'is-custom' : '',
            u?.conflict ? 'is-conflict' : '',
            selectedInspectKey === m.code ? 'is-selected' : '',
          ]
            .filter(Boolean)
            .join(' ')
          return `<button type="button" class="${cls}" data-nk-key="${m.code}"><span>${esc(m.cap)}</span><span class="nk-key-count">${u ? u.actions.length : '&nbsp;'}</span></button>`
        }).join('')}</div>
      </div>
    </div>
    <div class="nk-legend">
      <span><i class="nk-swatch"></i>Bound</span>
      <span><i class="nk-swatch custom"></i>Customized</span>
      <span><i class="nk-swatch routed"></i>Smart-Routed</span>
      <span><i class="nk-swatch conflict"></i>Conflict</span>
    </div>
    ${inspectorHtml}`

  const fixedMouseHtml = `
    <div class="nk-kb-card">
      <strong>Mouse Look Sensitivity &amp; Invert Y</strong>
      <p class="setting-desc">When Native PC KBM is active, look/aim sensitivity and Invert Y are read directly from GTA's in-game menu: <strong>Pause → Settings → Controls → Keyboard &amp; Mouse</strong>.</p>
    </div>
    <div class="nk-table-wrap">
      <table class="nk-table">
        <thead><tr><th>Engine Action</th><th>Fixed Source</th><th>Notes</th></tr></thead>
        <tbody>${data.fixedMouseAxes
          .map(r => `<tr><td><code>${esc(r.action)}</code></td><td><code>${esc(r.source)}</code></td><td>${esc(r.note)}</td></tr>`)
          .join('')}</tbody>
      </table>
    </div>
    <div class="nk-table-wrap">
      <table class="nk-table">
        <thead><tr><th>Menu Action</th><th>Mouse Source</th><th>Condition</th></tr></thead>
        <tbody>${data.fixedCursorMappings
          .map(r => `<tr><td><code>${esc(r.action)}</code></td><td><code>${esc(r.source)}</code></td><td>${esc(r.condition)}</td></tr>`)
          .join('')}</tbody>
      </table>
    </div>`

  return `
    ${modeHeader}
    <div class="nk-shell">
      <div class="kb-toolbar">
        <div class="kb-toolbar-meta">
          <span class="kb-toolbar-path" title="${esc(payloadMeta.path)}">${esc(payloadMeta.path)}${payloadMeta.exists ? '' : ' (VIcki PC default preset — saved on edit)'}</span>
          <div class="nk-banner-actions">
            <span class="nk-pill"><strong>${stats.bound}</strong>/${stats.total} Bound</span>
            <span class="nk-pill"><strong>${stats.overrides}</strong> Overrides</span>
            <button type="button" class="nk-pill ${stats.conflicts > 0 ? 'bad' : 'ok'}" data-nk-action="toggle-conflicts"><strong>${stats.conflicts}</strong> Conflicts</button>
          </div>
        </div>
        <div class="nk-banner-actions">
          <button type="button" class="btn sm" data-nk-preset="vodka">VIcki PC</button>
          <button type="button" class="btn sm ghost" data-nk-preset="vodka_tkl">VIcki PC (TKL)</button>
          <button type="button" class="btn sm ghost" data-nk-preset="gta5">GTA V PC</button>
          <button type="button" class="btn sm ghost" data-nk-preset="gta5_tkl">GTA V PC (TKL)</button>
          <button type="button" class="btn sm ghost" data-nk-preset="default">Engine Default</button>
          ${stats.extraUnbound > 0 ? `<button type="button" class="btn sm ghost" data-nk-action="clean-extra">Clean Extra (${stats.extraUnbound})</button>` : ''}
          <label class="btn sm ghost" style="cursor:pointer">Import XML<input type="file" accept=".xml" data-nk-import="1" hidden></label>
          <button type="button" class="btn sm ghost" data-nk-action="export">Export XML</button>
          ${
            payloadMeta.backups.length
              ? `<select class="input" style="max-width:170px" data-nk-backup="1">
                  <option value="">Backups (${payloadMeta.backups.length})…</option>
                  ${payloadMeta.backups.map(b => `<option value="${esc(b)}">${esc(b)}</option>`).join('')}
                </select>`
              : ''
          }
          <button type="button" class="btn sm ghost" data-nk-action="reload">Reload</button>
        </div>
      </div>

      ${conflictsHtml}

      <div class="nk-subtabs">
        <span class="kb-toolbar-hint">Core Controls (${NK_CORE_LIST.length}) match F10 → Controls. Expand the sections below for all ${data.simpleControls.length} context groups or all ${stats.total} engine actions.</span>
        <input type="search" class="input nk-search-box" id="nk-search-input" value="${esc(nkSearch)}" placeholder="Search actions, keys, or 0xHASH…">
      </div>

      ${coreHtml}

      ${renderNkDisclosure(
        'grouped-all',
        `Extended Grouped Controls (${data.simpleControls.length} Groups)`,
        'All 9 grouped context sections: On Foot, Combat, Interactions, Vehicles, Aircraft/Boats, Parachute, Menus & Minigames',
        grouped.html || '<div class="empty-state">No grouped controls match your search.</div>',
        q.length > 0 && grouped.matched > 0,
      )}

      ${renderNkDisclosure(
        'full-actions',
        `Full Engine Keymap (All ${stats.total} Actions — Slot 1 & Slot 2)`,
        'Complete 1:1 mapping of every native INPUT_* and 0xHASH action in keymappings.xml with primary & secondary slots',
        fullActions.html,
        q.length > 0 || advFilter !== 'all' || advGroup !== '',
      )}

      ${renderNkDisclosure(
        'visual-kb',
        'Visual Keyboard & Mouse Inspector',
        'Interactive layout showing bound counts, customized keys, smart-routed keys, and conflicts',
        visualKbHtml,
        selectedInspectKey !== null,
      )}

      ${renderNkDisclosure(
        'fixed-mouse',
        'Mouse Look & Fixed Engine Mappings',
        'Pause → Settings → Controls handles look sensitivity & Invert Y; fixed mouse/cursor axis mappings reference',
        fixedMouseHtml,
      )}
    </div>
    ${renderCaptureModal(data)}`
}

export function handleNativeKeymapClick(button: HTMLButtonElement): boolean {
  if (button.dataset.nkCaptureCancel) {
    captureTarget = null
    redrawIfOpen()
    return true
  }
  if (button.dataset.nkClearSlot) {
    applyNativeCaptureCode(null)
    return true
  }
  if (button.dataset.nkQuick) {
    applyNativeCaptureCode(Number.parseInt(button.dataset.nkQuick, 10))
    return true
  }
  if (button.dataset.nkKey) {
    const code = Number.parseInt(button.dataset.nkKey, 10)
    if (captureTarget) {
      applyNativeCaptureCode(code)
    } else {
      selectedInspectKey = selectedInspectKey === code ? null : code
      redrawIfOpen()
    }
    return true
  }
  if (button.dataset.nkPreset && catalogData) {
    const preset = button.dataset.nkPreset as PresetName
    keymapState = applyKeymapPreset(catalogData, preset)
    recompute()
    redrawIfOpen()
    persistKeymapXml(`Applied preset: ${preset}`)
    return true
  }
  if (button.dataset.nkCapCore !== undefined) {
    const coreIndex = Number.parseInt(button.dataset.nkCapCore, 10)
    if (Number.isFinite(coreIndex) && NK_CORE_LIST[coreIndex]) {
      captureTarget = { kind: 'core', coreIndex }
      redrawIfOpen()
    }
    return true
  }
  if (button.dataset.nkClearCore !== undefined && catalogData && keymapState) {
    const coreIndex = Number.parseInt(button.dataset.nkClearCore, 10)
    const ctrl = NK_CORE_LIST[coreIndex]
    if (ctrl) {
      for (const [id, slot] of ctrl.targets) {
        if (!keymapState[id]) keymapState[id] = [null, null]
        keymapState[id][slot] = null
      }
      recompute()
      redrawIfOpen()
      persistKeymapXml(`Cleared ${ctrl.name}`)
    }
    return true
  }
  if (button.dataset.nkResetCore !== undefined && catalogData && keymapState) {
    const coreIndex = Number.parseInt(button.dataset.nkResetCore, 10)
    const ctrl = NK_CORE_LIST[coreIndex]
    if (ctrl) {
      for (const [id, slot] of ctrl.targets) {
        const def = vodkaDefaults?.[id]?.[slot] ?? actionMap.get(id)?.defaults[slot] ?? null
        if (!keymapState[id]) keymapState[id] = [null, null]
        keymapState[id][slot] = def
      }
      recompute()
      redrawIfOpen()
      persistKeymapXml(`Reset ${ctrl.name}`)
    }
    return true
  }
  if (button.dataset.nkAdvFilter) {
    advFilter = button.dataset.nkAdvFilter as typeof advFilter
    advShowAll = false
    redrawIfOpen()
    return true
  }
  if (button.dataset.nkCapCluster && catalogData) {
    const cluster = catalogData.simpleControls.find(c => c.id === button.dataset.nkCapCluster)
    if (cluster) {
      captureTarget = { kind: 'cluster', cluster }
      redrawIfOpen()
    }
    return true
  }
  if (button.dataset.nkCapAction && button.dataset.nkCapSlot !== undefined) {
    const slot = Number.parseInt(button.dataset.nkCapSlot, 10) === 1 ? 1 : 0
    captureTarget = { kind: 'action', actionId: button.dataset.nkCapAction, slot }
    redrawIfOpen()
    return true
  }
  if (button.dataset.nkToggleCluster) {
    const id = button.dataset.nkToggleCluster
    if (expandedClusters.has(id)) expandedClusters.delete(id)
    else expandedClusters.add(id)
    redrawIfOpen()
    return true
  }
  if (button.dataset.nkResetCluster && catalogData && keymapState) {
    const cluster = catalogData.simpleControls.find(c => c.id === button.dataset.nkResetCluster)
    if (cluster) {
      for (const t of cluster.targets) {
        const a = actionMap.get(t.id)
        if (a) keymapState[t.id][t.slot] = a.defaults[t.slot]
      }
      recompute()
      redrawIfOpen()
      persistKeymapXml(`Reset ${cluster.title}`)
    }
    return true
  }
  if (button.dataset.nkResetAction && keymapState) {
    const a = actionMap.get(button.dataset.nkResetAction)
    if (a) {
      keymapState[a.id] = [a.defaults[0], a.defaults[1]]
      recompute()
      redrawIfOpen()
      persistKeymapXml(`Reset ${a.id}`)
    }
    return true
  }
  if (button.dataset.nkToggleSec) {
    const sec = button.dataset.nkToggleSec
    if (collapsedSections.has(sec)) collapsedSections.delete(sec)
    else collapsedSections.add(sec)
    redrawIfOpen()
    return true
  }
  if (button.dataset.nkAction) {
    switch (button.dataset.nkAction) {
      case 'reload':
        void refreshNativeKeymap(true)
        break
      case 'toggle-conflicts':
        showConflictsDrawer = !showConflictsDrawer
        redrawIfOpen()
        break
      case 'close-conflicts':
        showConflictsDrawer = false
        redrawIfOpen()
        break
      case 'close-inspector':
        selectedInspectKey = null
        redrawIfOpen()
        break
      case 'toggle-numpad':
        hideNumpad = !hideNumpad
        redrawIfOpen()
        break
      case 'adv-show-all':
        advShowAll = true
        redrawIfOpen()
        break
      case 'clean-extra':
        if (catalogData && keymapState) {
          const res = cleanExtraUnboundOverrides(catalogData, keymapState)
          keymapState = res.state
          recompute()
          redrawIfOpen()
          persistKeymapXml(`Cleaned ${res.cleaned} extra override(s)`)
        }
        break
      case 'export':
        if (catalogData && keymapState) {
          const xml = renderUserXml(catalogData, keymapState)
          const blob = new Blob([xml], { type: 'application/xml' })
          const url = URL.createObjectURL(blob)
          const a = document.createElement('a')
          a.href = url
          a.download = 'keymappings.xml'
          a.click()
          URL.revokeObjectURL(url)
        }
        break
    }
    return true
  }
  return false
}

export function handleNativeKeymapChange(target: HTMLInputElement | HTMLSelectElement): boolean {
  if (target.dataset.nkToggle) {
    const key = target.dataset.nkToggle as 'nativeKbm' | 'flightMouse'
    const checked = (target as HTMLInputElement).checked
    const curNative = payloadMeta?.nativeKbm ?? true
    const curFlight = payloadMeta?.flightMouse ?? false
    const nextNative = key === 'nativeKbm' ? checked : curNative
    const nextFlight = key === 'flightMouse' ? checked : curFlight
    if (payloadMeta) {
      payloadMeta = { ...payloadMeta, nativeKbm: nextNative, flightMouse: nextFlight }
    }
    redrawIfOpen()
    saveModeOptions(nextNative, nextFlight, key === 'nativeKbm' ? 'Native PC KBM updated (next start)' : 'Flight mouse updated (next start)')
    return true
  }
  if (target.dataset.nkAdvGroup) {
    advGroup = target.value
    advShowAll = false
    redrawIfOpen()
    return true
  }
  if (target.dataset.nkBackup && target.value) {
    const backupName = target.value
    const { larpExe, dataDir } = state.config.paths
    if (catalogData) {
      void invoke<NativeKeymapPayload>('restore_native_keymap_backup', { larpExe, dataDir, backupName })
        .then(next => {
          payloadMeta = next
          keymapState = parseUserXml(catalogData!, next.xml).state
          recompute()
          redrawIfOpen()
          flashSaved(`Restored ${backupName}`)
        })
        .catch(err => setNotice(err instanceof Error ? err.message : String(err), true))
    }
    return true
  }
  if (target.dataset.nkImport && target instanceof HTMLInputElement && target.files?.[0] && catalogData) {
    const file = target.files[0]
    void file.text().then(text => {
      if (!catalogData) return
      const parsed = parseUserXml(catalogData, text)
      keymapState = parsed.state
      recompute()
      redrawIfOpen()
      persistKeymapXml(`Imported ${file.name}`)
    })
    return true
  }
  return false
}

export function handleNativeKeymapInput(target: HTMLInputElement): boolean {
  if (target.id !== 'nk-search-input') return false
  const pos = target.selectionStart ?? target.value.length
  nkSearch = target.value
  redrawIfOpen()
  const fresh = el<HTMLInputElement>('nk-search-input')
  if (fresh) {
    fresh.focus({ preventScroll: true })
    fresh.setSelectionRange(pos, pos)
  }
  return true
}

export function clearNativeKeymapOnEmptyState(): void {
  if (keymapState && catalogData) {
    keymapState = createState(catalogData)
    recompute()
  }
}

void replaceContent
