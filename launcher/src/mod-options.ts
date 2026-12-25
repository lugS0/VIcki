import { t } from './i18n'
import { esc, renderSwitch } from './ui'

export type NoticeLevel = 'info' | 'warn'
export type OptionKind = 'toggle' | 'select' | 'number' | 'multiselect' | 'text'

export interface OptionChoice {
  value: string
  label: string
  description?: string
}

export interface OptionDependency {
  key: string
  equals: unknown
}

export interface ModOptionDef {
  key: string
  type: OptionKind
  label: string
  description?: string
  group?: string
  warning?: string
  dependsOn?: OptionDependency
  default: unknown
  choices?: OptionChoice[]
  min?: number
  max?: number
  step?: number
  integer?: boolean
  unit?: string
  maxLength?: number
  placeholder?: string
}

export interface ModOptionsSchema {
  schema: number
  title: string
  description?: string
  notice?: string
  noticeLevel?: NoticeLevel
  options: ModOptionDef[]
}

export interface ModOptionsEntry {
  modName: string
  modPath: string
  namespace: string
  source: 'embedded' | 'sidecar'
  schema: ModOptionsSchema
  saved: Record<string, unknown>
  settingsError?: string
}

export interface ModOptionsState {
  nativeModsOff: boolean
  dataDirReady: boolean
  mods: ModOptionsEntry[]
  warnings: string[]
}

export function effectiveValue(entry: ModOptionsEntry, opt: ModOptionDef): unknown {
  return Object.hasOwn(entry.saved, opt.key) ? entry.saved[opt.key] : opt.default
}

function valuesEqual(a: unknown, b: unknown): boolean {
  if (Array.isArray(a) && Array.isArray(b)) {
    return a.length === b.length && a.every((v, i) => v === b[i])
  }
  return a === b
}

export function isOptionModified(entry: ModOptionsEntry, opt: ModOptionDef): boolean {
  return !valuesEqual(effectiveValue(entry, opt), opt.default)
}

export function countModified(entry: ModOptionsEntry): number {
  return entry.schema.options.filter(opt => isOptionModified(entry, opt)).length
}

export function isOptionDisabled(entry: ModOptionsEntry, opt: ModOptionDef, busy: boolean): boolean {
  if (busy || entry.settingsError) return true
  if (!opt.dependsOn) return false
  const dep = entry.schema.options.find(o => o.key === opt.dependsOn!.key)
  if (!dep) return false
  return !valuesEqual(effectiveValue(entry, dep), opt.dependsOn.equals)
}

function encodeTarget(path: string, key: string): string {
  return encodeURIComponent(JSON.stringify({ path, key }))
}

function renderControl(
  entry: ModOptionsEntry,
  opt: ModOptionDef,
  disabled: boolean,
  filters: Record<string, string>,
): string {
  const val = effectiveValue(entry, opt)
  const target = encodeTarget(entry.modPath, opt.key)
  const dis = disabled ? ' disabled' : ''

  switch (opt.type) {
    case 'toggle':
      return `<div class="mod-opt-control">${renderSwitch('mod-opt' as never, target, opt.label, Boolean(val), disabled).replace('data-mod-opt=', 'data-mod-opt-toggle=')}</div>`

    case 'select': {
      const choices = opt.choices ?? []
      const current = String(val ?? opt.default ?? '')
      if (choices.length <= 4) {
        const selected = choices.find(c => c.value === current)
        const buttons = choices.map((c, idx) =>
          `<button type="button" class="seg-btn" role="radio" id="mod-opt-${esc(entry.namespace)}-${esc(opt.key)}-${idx}"
            data-mod-opt-select="${esc(target)}" data-value="${esc(c.value)}"
            aria-checked="${c.value === current}"${dis}>${esc(c.label)}</button>`
        ).join('')
        const desc = selected?.description ? `<small class="mod-opt-choice-desc">${esc(selected.description)}</small>` : ''
        return `<div class="mod-opt-control"><div class="segmented" role="radiogroup" aria-label="${esc(opt.label)}">${buttons}</div>${desc}</div>`
      }
      const items = choices.map(c =>
        `<option value="${esc(c.value)}"${c.value === current ? ' selected' : ''}>${esc(c.label)}</option>`
      ).join('')
      return `<div class="mod-opt-control"><select class="input" data-mod-opt-dropdown="${esc(target)}" aria-label="${esc(opt.label)}"${dis}>${items}</select></div>`
    }

    case 'number': {
      const min = opt.min ?? 0
      const max = opt.max ?? 100
      const step = opt.step ?? (opt.integer ? 1 : 0.1)
      const num = typeof val === 'number' && Number.isFinite(val) ? val : Number(opt.default ?? min)
      const unit = opt.unit ? `<span class="mod-opt-unit">${esc(opt.unit)}</span>` : ''
      return `<div class="mod-opt-control mod-opt-number">
        <input type="range" min="${min}" max="${max}" step="${step}" value="${num}"
          data-mod-opt-range="${esc(target)}" aria-label="${esc(opt.label)}"${dis}>
        <input type="number" class="input" min="${min}" max="${max}" step="${step}" value="${num}"
          data-mod-opt-number="${esc(target)}" aria-label="${esc(opt.label)}"${dis}>
        ${unit}
      </div>`
    }

    case 'multiselect': {
      const choices = opt.choices ?? []
      const selected = new Set(Array.isArray(val) ? val.map(String) : [])
      const filterKey = `${entry.namespace}:${opt.key}`
      const query = (filters[filterKey] ?? '').trim().toLowerCase()
      const showFilter = choices.length > 8
      const items = choices.map(c => {
        const hidden = query && !c.label.toLowerCase().includes(query) && !c.value.toLowerCase().includes(query) ? ' hidden' : ''
        return `<label class="mod-opt-multi-item"${hidden} data-label="${esc(c.label.toLowerCase())}" data-value="${esc(c.value.toLowerCase())}">
          <input type="checkbox" data-mod-opt-multi="${esc(target)}" value="${esc(c.value)}"${selected.has(c.value) ? ' checked' : ''}${dis}>
          <span>${esc(c.label)}</span>
        </label>`
      }).join('')
      const search = showFilter
        ? `<input type="search" class="input mod-opt-filter" data-mod-opt-filter="${esc(filterKey)}"
            value="${esc(filters[filterKey] ?? '')}" placeholder="${esc(t('Filter…'))}" aria-label="${esc(t('Filter…'))}"${dis}>`
        : ''
      return `<div class="mod-opt-multi">
        <div class="mod-opt-multi-bar">
          <span class="mod-opt-multi-count">${esc(t('{0} selected', selected.size))}</span>
          ${search}
          <button type="button" class="btn sm ghost" data-action="mod-opt-multi-all" data-target="${esc(target)}"${dis}>${esc(t('Select all'))}</button>
          <button type="button" class="btn sm ghost" data-action="mod-opt-multi-clear" data-target="${esc(target)}"${dis}>${esc(t('Clear all'))}</button>
        </div>
        <div class="mod-opt-multi-grid">${items}</div>
      </div>`
    }

    case 'text': {
      const current = String(val ?? opt.default ?? '')
      const maxLen = opt.maxLength ?? 128
      const ph = opt.placeholder ? ` placeholder="${esc(opt.placeholder)}"` : ''
      return `<div class="mod-opt-control"><input type="text" class="input" maxlength="${maxLen}" value="${esc(current)}"${ph}
        data-mod-opt-text="${esc(target)}" aria-label="${esc(opt.label)}"${dis}></div>`
    }
  }
}

export function renderModOptions(
  optionsState: ModOptionsState | undefined,
  nativeModsOff: boolean,
  busy: boolean,
  filters: Record<string, string> = {},
): string {
  if (!optionsState) return ''
  const warnings = optionsState.warnings.length
    ? `<details class="mod-warning"><summary>${esc(t('Check your mod options.'))}</summary>
        ${optionsState.warnings.map(w => `<bdi class="mod-path">${esc(w)}</bdi>`).join('')}</details>`
    : ''
  if (nativeModsOff || optionsState.nativeModsOff) {
    return `${warnings}<p class="callout">${esc(t('Native mods are currently turned off.'))}</p>`
  }
  if (!optionsState.dataDirReady) {
    return `${warnings}<p class="callout">${esc(t('Choose the data folder in Settings → Launcher → Folders to edit mod options.'))}</p>`
  }
  if (!optionsState.mods.length) {
    return `${warnings}<p class="mod-note">${esc(t('No active mods provide configurable options.'))}</p>`
  }
  const sections = optionsState.mods.map(entry => {
    const modified = countModified(entry)
    const sourceLabel = entry.source === 'sidecar' ? t('Sidecar') : t('Embedded')
    const badge = modified > 0 ? `<span class="mod-opt-badge">${esc(t('{0} customized', modified))}</span>` : ''
    const notice = entry.schema.notice
      ? `<p class="mod-opt-notice ${entry.schema.noticeLevel === 'warn' ? 'is-warn' : 'is-info'}">${esc(entry.schema.notice)}</p>`
      : ''
    const desc = entry.schema.description ? `<p class="mod-opt-desc">${esc(entry.schema.description)}</p>` : ''
    const error = entry.settingsError
      ? `<p class="mod-opt-notice is-warn" role="alert">${esc(entry.settingsError)}</p>`
      : ''
    const groups = new Map<string, ModOptionDef[]>()
    for (const opt of entry.schema.options) {
      const g = opt.group ?? ''
      let bucket = groups.get(g)
      if (!bucket) {
        bucket = []
        groups.set(g, bucket)
      }
      bucket.push(opt)
    }
    const body = [...groups.entries()].map(([groupName, opts]) => {
      const heading = groupName ? `<h3 class="mod-opt-group-title">${esc(groupName)}</h3>` : ''
      const rows = opts.map(opt => {
        const disabled = isOptionDisabled(entry, opt, busy)
        const optDesc = opt.description ? `<small>${esc(opt.description)}</small>` : ''
        const warn = opt.warning ? `<small class="mod-opt-warn">${esc(opt.warning)}</small>` : ''
        const isMulti = opt.type === 'multiselect'
        return `<div class="mod-opt-row${isMulti ? ' is-stacked' : ''}${disabled ? ' is-disabled' : ''}">
          <div class="mod-opt-meta"><strong>${esc(opt.label)}</strong>${optDesc}${warn}</div>
          ${renderControl(entry, opt, disabled, filters)}
        </div>`
      }).join('')
      return `${heading}<div class="mod-opt-group">${rows}</div>`
    }).join('')
    return `<section class="mod-opt-section" id="mod-opt-section-${esc(entry.namespace)}" data-mod-path="${esc(entry.modPath)}">
      <div class="mod-opt-head">
        <div>
          <h2>${esc(entry.schema.title)}</h2>
          <bdi class="mod-path" dir="ltr">${esc(entry.modName)}</bdi>
        </div>
        <div class="mod-opt-head-actions">
          <span class="mod-opt-source">${esc(sourceLabel)}</span>
          ${badge}
          <button type="button" class="btn sm ghost" data-action="mod-opt-reset" data-path="${esc(entry.modPath)}"
            ${busy || modified === 0 || entry.settingsError ? 'disabled' : ''}>${esc(t('Reset to defaults'))}</button>
        </div>
      </div>
      ${desc}${notice}${error}${body}
    </section>`
  }).join('')
  return `${warnings}<div class="mod-options-list">${sections}</div>`
}
