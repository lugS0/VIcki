import { icons } from './controls'
import { t } from './i18n'
import { baseName, formatBytes, tx } from './render'
import { esc } from './ui'

// Only use the backend's parsed catalog and resolved plan for display. The
// original manifest is kept unchanged for revalidation on every request.
type Source = { sha256: string; url: string; bytes: number }
type Input = Source & { id: string; version: string; optional: boolean }
type Feature = {
  id: string; name: string; optional: boolean; inputs: Input[]
  prepare: { type: string; path?: string; platform?: string }[]
}
type Component = { id: string; name: string; requires: string[]; features: Feature[] }
type Catalog = {
  id: string; version: string; gameBuild: string; components: Component[]
  package: { file: string; sha256: string }
}
export type ModReview = { manifest: string; catalog: Catalog }
export type ModPlan = { manifest: Catalog; downloads: Source[]; estimatedOutputBytes: number }
export type ModSources = { cached: string[]; manual: string[] }
export type ModProgress = {
  batch: number; sha256: string; stage: 'package' | 'cache' | 'download' | 'import' | 'verified'
  bytes: number; total: number; index: number; count: number
}
export type ModSummary = { verified: number; downloaded: number; imported: number; reused: number }

export class ModPackage {
  manifestPath = ''
  packagePath = ''
  review?: ModReview
  previousManifest?: string
  selections = new Set<string>()
  plan?: ModPlan
  sources?: ModSources
  local = new Map<string, string>()
  checking = false
  batch?: number
  canceling = false
  progress?: ModProgress
  result?: ModSummary
  error?: string

  select(key: string, checked: boolean) {
    if (checked) {
      const parts = key.split('/')
      for (let i = 1; i <= parts.length; i++) this.selections.add(parts.slice(0, i).join('/'))
    } else {
      for (const choice of this.selections) {
        if (choice === key || choice.startsWith(key + '/')) this.selections.delete(choice)
      }
    }
  }

  // Derive the transfer and its byte count from the same displayed plan.
  // A missing cached file must never silently become a new download.
  transfer() {
    const localFiles: Record<string, string> = {}
    const approvedDownloads: string[] = []
    let bytes = 0
    let missing = false
    for (const source of this.plan?.downloads ?? []) {
      const key = source.sha256
      const path = this.local.get(key)
      if (path) localFiles[key] = path
      else if (this.sources?.cached.includes(key)) continue
      else if (this.sources?.manual.includes(key)) missing = true
      else {
        approvedDownloads.push(key)
        bytes += source.bytes
      }
    }
    return { localFiles, approvedDownloads, bytes, missing }
  }
}

function button(action: string, label: string, disabled: boolean, style = '', icon = '', context = '') {
  const name = context ? ` aria-label="${esc(label)} · ${esc(context)}"` : ''
  return `<button type="button" class="btn ${style}" id="mod-pkg-${esc(action)}" data-package-action="${esc(action)}"${name}${disabled ? ' disabled' : ''}>${icon}${esc(label)}</button>`
}

function text(value: string) {
  return `<bdi>${esc(value.replace(/[\u202a-\u202e\u2066-\u2069]/g, ''))}</bdi>`
}

function files(session: ModPackage, busy: boolean) {
  function pick(key: string, label: string, path: string) {
    return `<div class="mod-folder"><div><strong><label for="mod-pkg-${key}">${label}</label></strong>
      ${path ? `<bdi class="mod-path" dir="ltr">${esc(path)}</bdi>` : ''}</div>
      ${button(key, path ? t('Change') : t('Choose file'), busy, '', icons.folder, label)}</div>`
  }
  return pick('zip', 'ZIP', session.packagePath) + pick('manifest', 'vodka-mod.json', session.manifestPath)
}

function components(session: ModPackage, busy: boolean) {
  const active = session.plan?.manifest.components ?? []
  function choice(key: string, label: string, note: string, required = false) {
    return `<label class="mod-choice">
      <input type="checkbox" id="mod-choice-${esc(key)}" data-package-choice="${esc(key)}"
        ${session.selections.has(key) || required ? 'checked' : ''} ${busy || required ? 'disabled' : ''}>
      <span>${text(label)}${note ? `<small>${esc(note)}</small>` : ''}</span></label>`
  }
  return session.review!.catalog.components.map(c => {
    const parent = active.find(p => p.requires.includes(c.id))
    const selected = !!parent || session.selections.has(c.id)
    const features = c.features.map(f => {
      const key = c.id + '/' + f.id
      const enabled = session.selections.has(key) || (selected && !f.optional)
      const inputs = f.inputs.filter(i => i.optional).map(i =>
        choice(key + '/' + i.id, baseName(i.url), formatBytes(i.bytes))).join('')
      const tool = f.prepare.find(step => step.type === 'package-tool')
      const size = f.inputs.reduce((sum, i) => sum + (i.optional ? 0 : i.bytes), 0)
      return `<div class="mod-options">${choice(key, f.name, [size && formatBytes(size), tool?.platform].filter(Boolean).join(' · '), selected && !f.optional)}
        ${enabled && inputs ? `<div class="mod-options">${inputs}</div>` : ''}</div>`
    }).join('')
    return `<section class="mod-component">${choice(c.id, c.name, parent ? t('Required by {0}', parent.name) : '', !!parent)}${features}</section>`
  }).join('')
}

function dependency(session: ModPackage, input: Source, busy: boolean) {
  const key = input.sha256
  const local = session.local.get(key)
  const cached = session.sources?.cached.includes(key)
  const manual = session.sources?.manual.includes(key)
  const status = local ? text(baseName(local)) : cached ? tx('Cached') : manual ? tx('Local file required') : ''
  return `<div class="mod-dependency">
    <div class="mod-source"><strong>${text(baseName(input.url))}</strong><span>${esc(formatBytes(input.bytes))}</span></div>
    <bdi class="mod-path" dir="ltr">${esc(input.url)}</bdi>
    <details><summary>SHA-256</summary><code dir="ltr">${esc(key)}</code></details>
    <div class="mod-source">
      <span class="${!cached && !local && manual ? 'mod-caution' : ''}">${status}</span>
      ${local ? button('clear-' + key, t('Clear'), busy, 'sm ghost', '', baseName(input.url)) : ''}
      ${button('file-' + key, local ? t('Change') : t('Choose file'), busy, 'sm', icons.folder, baseName(input.url))}
    </div></div>`
}

export function progressContent(session: ModPackage) {
  if (session.canceling) return tx('Canceling…')
  const p = session.progress
  if (!p || !p.index) return tx('Verifying archive files')
  const source = session.plan?.downloads.find(d => d.sha256 === p.sha256)
  const name = source && baseName(session.local.get(p.sha256) ?? source.url)
  const status = p.stage === 'download' ? t('Downloading…') : p.stage === 'verified' ? t('Verified') : t('Verifying SHA-256 checksum…')
  return `<span>${esc(status)} · ${p.index}/${p.count}</span>
    <bdi>${esc(name)}</bdi>
    <progress aria-label="${esc(status)}" value="${p.bytes}" max="${p.total || 1}"></progress>
    <span>${esc(formatBytes(p.bytes))} / ${esc(formatBytes(p.total))}</span>`
}

function summary(session: ModPackage, busy: boolean) {
  const { review, checking, plan, result, error } = session
  const { bytes, missing } = session.transfer()
  const tools = plan?.manifest.components.flatMap(c => c.features.flatMap(f => f.prepare.filter(s => s.type === 'package-tool')))
  let action = ''
  if (session.batch) {
    action = `<div id="mod-pkg-progress" role="status">${progressContent(session)}</div>`
      + button('cancel', t('Cancel'), session.canceling)
  } else if (checking) action = `<p role="status">${tx('Checking…')}</p>`
  else if (result) {
    action = `<p role="status" class="mod-verified">${icons.check}${tx('{0}/{1} Verified', result.verified, plan!.downloads.length)}</p>
      <p>${tx('Files cached. No mods were activated.')}</p>`
  } else if (plan?.downloads.length && session.sources) {
    action = button('fetch', bytes ? t('Download and verify') : t('Verify files'), busy || missing, 'primary', bytes ? icons.download : icons.shieldCheck)
    if (missing) action += `<p class="mod-caution">${tx('Local file required')}</p>`
  } else if (error) action = button('retry', t('Retry'), busy, '', icons.refresh)
  else if (plan) action = `<p>${tx('No dependencies required.')}</p>`
  else if (review) action = `<p>${tx('Select components to review dependencies.')}</p>`

  return `<aside class="side-card mod-review">
    <h2>${tx('Review')}</h2>
    ${review ? `<p class="mod-verified">${icons.shieldCheck}${tx('SHA-256 Verified')}</p>` : ''}
    <p>${tx('Publisher unverified. Only use files you trust.')}</p>
    ${plan && session.sources ? `<dl>
      <div><dt>${tx('New downloads')}</dt><dd>${esc(formatBytes(bytes))}</dd></div>
      <div><dt>${tx('Estimated output')}</dt><dd>${esc(formatBytes(plan.estimatedOutputBytes))}</dd></div>
      </dl>` : ''}
    ${tools?.map(tool => `<p class="mod-caution">${tx('Tool requires approval')}<br>${text(tool.path!)}</p>`).join('') ?? ''}
    ${busy && !session.batch ? `<p role="status">${tx('Stop the current operation before changing mods.')}</p>` : ''}
    ${error ? `<p role="alert" class="mod-caution">${text(error)}</p>` : ''}
    ${action}
  </aside>`
}

export function renderPackage(session: ModPackage, busy: boolean) {
  const { review, plan, sources } = session
  const catalog = review?.catalog
  const title = catalog ? `${text(catalog.id)} · ${text(catalog.version)}` : tx('Install mod')
  const filesView = review ? `<details class="mod-package-files"><summary>${text(review.catalog.package.file)} · ${text(review.catalog.gameBuild)}</summary>
    <code dir="ltr">SHA-256 ${esc(review.catalog.package.sha256)}</code>${files(session, busy)}</details>`
    : `<p class="mod-note">${tx('Choose the mod ZIP and its vodka-mod.json manifest.')}</p>${files(session, busy)}`
  return `<div class="mods-page mod-package" id="mod-package">
    <div class="page-head">
      <div><h1 id="mod-pkg-title" tabindex="-1">${title}</h1>
      <p>${tx('Review and cache dependencies. No mod will be installed or run.')}</p></div>
      ${button('back', t('Back'), !!session.batch)}
    </div>
    <div class="page-cols"><div class="page-main">
      ${filesView}
      ${review ? `<h2>${tx('Components')}</h2>${components(session, busy)}` : ''}
      ${plan?.downloads.length && sources ? `<h2>${tx('Dependencies')}</h2>
        ${plan.downloads.map(d => dependency(session, d, busy)).join('')}` : ''}
    </div>${summary(session, busy)}</div></div>`
}
