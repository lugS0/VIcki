import { icons } from './controls'
import { t } from './i18n'
import { baseName, formatBytes, formatDuration, tx } from './render'
import { esc } from './ui'

// Only use the backend's parsed catalog and resolved plan for display. The
// returned manifest is kept unchanged for revalidation on every request.
type Source = { sha256: string; url: string; bytes: number }
type Input = Source & { id: string; version: string; optional: boolean }
type Feature = {
  id: string; name: string; optional: boolean; inputs: Input[]
  prepare: { type: string; path?: string; sha256?: string; linuxPath?: string; platform?: string }[]
}
type Component = { id: string; name: string; requires: string[]; features: Feature[] }
type Catalog = {
  id: string; version: string; gameBuild: string; components: Component[]
  package: { file: string; sha256: string }
}
type InstallTrust = 'pinned' | 'signed'
export type ModReview = { manifest: string; catalog: Catalog; trust: InstallTrust | 'unverified'; indexSha256?: string }
export type VickiModUpdate = {
  installedVersion: string
  receiptSha256: string
  state: 'current' | 'update' | 'rebuild'
  packages: Record<string, 'changed' | 'unchanged' | 'unknown'>
}
export type VickiModPackages = {
  packages: { id: string; file: string; bytes: number; sha256: string; cached: boolean }[]
  downloadBytes: number
}
export type ModPlan = {
  platform: string; manifest: Catalog; downloads: Source[]; estimatedOutputBytes: number
  reusedAssets?: string[]
}
export type ManagedStatus = {
  version: string; runtime: string; selections: string[]; receiptSha256: string; packageSha256: string
  generatedPlugins: string[]
  sharedDataPlugins: string[]
  missing: string[]; modified: string[]; disabled: string[]; owned: number; generated: number; sharedCore: boolean
}
export type RemovalResult = { removed: number; kept: number }
export type ModSources = { cached: string[]; manual: string[] }
export type ModProgress = {
  batch: number; sha256: string; stage: 'package' | 'cache' | 'download' | 'import' | 'verified'
  bytes: number; total: number; index: number; count: number
}
export type ModSummary = { verified: number; downloaded: number; imported: number; reused: number }
type CatalogPreview = { path: string; sha256: string } & (
  | { source: 'local'; placements: number }
  | { source: 'generate'; placements: null }
)
export type InstallPreview = {
  trust: InstallTrust; runtime: string; gameDir: string | null; paths: string[]
  receiptSha256: string | null
  packageSha256: string; inputs: string[]; tool: { path: string; sha256: string } | null
  catalog?: CatalogPreview | null
  stateSha256: string; reusedAssets: string[]; previousVersion: string | null
  replaced: string[]; repaired: string[]; disabled: string[]
}
export type InstallProgress = { batch: number; stage: 'checking' | 'preparing' | 'scanning' | 'validating' | 'installing' }
export type InstallResult = { installed: number; reused: number }
type Confirmation = {
  preview: InstallPreview; native: boolean; tool: boolean; generator: boolean
  stage?: InstallProgress['stage']; scanStarted?: number; outcome?: InstallResult
}

const existingCatalog = 'interiors/catalog/existing'
export const indexFile = 'vickimod-index.json'
const plugins = new Map([
  ['core', 'VIckiMOD Core'], ['vehicles', 'VIckiMOD Vehicles'], ['interiors', 'VIckiMOD Interiors'],
  ['activities', 'VIckiMOD Activities'], ['coop', 'VIckiMOD Co-op'], ['districts', 'VIckiMOD Districts'],
  ['gps', 'VIckiMOD GPS'], ['properties', 'VIckiMOD Properties'], ['robberies', 'VIckiMOD Robberies'], ['story', 'VIckiMOD Story'],
])

export class ModPackage {
  managed?: ManagedStatus
  loading = false
  statusError?: string
  // An empty plugin selection must never fall back to full uninstall.
  removal?: { removeData: boolean; plugins?: string[]; retained?: true }
  removed?: RemovalResult
  manifestPath = ''
  packagePath = ''
  catalogPath = ''
  review?: ModReview
  previousManifest?: string
  previousIndex?: string
  discovering = false
  remoteIndex?: string
  update: VickiModUpdate | null = null
  notes = ''
  query = ''
  filter: 'all' | 'installed' | 'available' | 'changed' = 'all'
  packages?: VickiModPackages
  selections = new Set<string>()
  plan?: ModPlan
  sources?: ModSources
  local = new Map<string, string>()
  checking = false
  batch?: number
  canceling = false
  progress?: ModProgress
  result?: ModSummary
  confirmation?: Confirmation
  error?: string

  get removablePlugins() {
    return [...plugins.keys()].filter(id => id !== 'core' && this.managed?.selections.includes(id))
  }

  get retainedDataPlugins() {
    const status = this.managed
    return status?.selections.length ? (status.generatedPlugins ?? []).filter(id =>
      (id === 'interiors' || id === 'vehicles') && !status.selections.includes(id)) : []
  }

  get selectedDataPlugins() {
    return this.removal?.plugins?.filter(id => this.managed?.generatedPlugins.includes(id)) ?? []
  }

  get canRemoveData() {
    return !this.removal?.retained && !!this.managed?.generatedPlugins.length && (!this.removal?.plugins || this.selectedDataPlugins.length > 0)
  }

  get trusted() {
    const review = this.review
    if (review?.catalog.id !== 'vickimod') return false
    if (review.indexSha256 !== undefined || baseName(this.packagePath) === indexFile) {
      return review.trust === 'signed' && /^[a-f0-9]{64}$/.test(review.indexSha256 ?? '')
    }
    return review.trust === 'signed' || review.trust === 'pinned'
  }

  get sameIndex() {
    return this.trusted && !!this.review?.indexSha256 && this.managed?.packageSha256 === this.review.indexSha256 &&
      this.managed.version === this.review.catalog.version
  }

  get ready() {
    const { sources, plan } = this
    return this.trusted && !this.batch && !this.checking && !!sources && !!plan &&
      (!this.remoteIndex || this.packages?.downloadBytes === 0) &&
      plan.manifest.components.length > 0 &&
      plan.manifest.components.every(c => this.review?.indexSha256
        ? plugins.has(c.id) : ['core', 'vehicles', 'interiors'].includes(c.id)) &&
      this.selections.has(existingCatalog) === !!this.catalogPath &&
      plan.downloads.every(d => sources.cached.includes(d.sha256) && !this.local.has(d.sha256))
  }

  get approved() {
    const c = this.confirmation
    return this.ready && !!c && !c.outcome && c.native && (!c.preview.tool || c.tool) &&
      (c.preview.catalog?.source !== 'generate' || c.generator)
  }

  // An identical split release can leave whole plugins in place. Selecting
  // one again still requires all its installed features and optional inputs.
  installed(key: string) {
    if (this.sameIndex && (!key.includes('/') || !this.selections.has(key.split('/')[0]))) return false
    return this.trusted && this.managed?.selections.some(s => s === key || s.startsWith(key + '/'))
  }

  setCatalog(path: string) {
    this.catalogPath = path
    this.select(existingCatalog, !!path)
  }

  select(key: string, checked: boolean) {
    if (!checked && this.installed(key)) return
    this.confirmation = undefined
    if (checked) {
      const parts = key.split('/')
      for (let i = 1; i <= parts.length; i++) this.selections.add(parts.slice(0, i).join('/'))
      if (this.sameIndex) {
        for (const choice of this.managed!.selections) {
          if (choice.startsWith(parts[0] + '/')) this.selections.add(choice)
        }
      }
    } else {
      for (const choice of this.selections) {
        if (choice === key || choice.startsWith(key + '/')) this.selections.delete(choice)
      }
      if (!this.selections.has(existingCatalog)) this.catalogPath = ''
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
  return `<bdi>${esc(value.replace(/\p{Bidi_Control}/gu, ''))}</bdi>`
}

function files(session: ModPackage, busy: boolean) {
  function pick(key: string, label: string, path: string) {
    return `<div class="mod-folder"><div><strong><label for="mod-pkg-${key}">${label}</label></strong>
      ${path ? `<bdi class="mod-path" dir="ltr">${esc(path)}</bdi>` : ''}</div>
      ${button(key, path ? t('Change') : t('Choose file'), busy, '', icons.folder, label)}</div>`
  }
  return pick('zip', `ZIP / ${indexFile}`, session.packagePath) + pick('manifest', 'vicki-mod.json', session.manifestPath)
}

function catalogPicker(session: ModPackage, busy: boolean) {
  const path = session.catalogPath
  return `<div class="mod-catalog">
    ${path ? `<code dir="ltr">${text(path)}</code>` : ''}
    <div class="mod-buttons">
      ${button('catalog', path ? t('Change') : t('Reuse interiors_catalog.json'), busy, 'sm', icons.folder,
        path ? 'interiors_catalog.json' : '')}
      ${path ? button('generate', session.managed ? t('Clear') : t('Generate instead'), busy, 'sm ghost') : ''}
    </div>
  </div>`
}

function releaseInfo(session: ModPackage) {
  if (!session.remoteIndex || !session.review) return ''
  const { update, notes, review } = session
  const status = update?.state === 'update' ? tx('Update available')
    : update?.state === 'rebuild' ? tx('New build of the same version') : tx('Current')
  // GitHub notes are neither signed instructions nor markup. Strip direction
  // overrides and keep the text isolated from the actual review controls.
  const plain = notes.replace(/\p{Bidi_Control}/gu, '').trim()
  return `${update ? `<section class="mod-managed">
    <strong>${status}</strong>
    <p>${tx('Installed v{0}', update.installedVersion)} · ${tx('Available v{0}', review.catalog.version)}</p>
  </section>` : ''}
  ${plain ? `<details class="mod-changes"><summary>${tx('Release notes')}</summary>
    <div class="mod-release-notes" dir="auto" tabindex="0">${esc(plain)}</div></details>` : ''}`
}

function filters(session: ModPackage, busy: boolean) {
  const options = [['all', t('All')]]
  if (session.trusted && session.managed?.selections.length) {
    options.push(['installed', t('Installed')], ['available', t('Available to add')])
    if (session.update && Object.values(session.update.packages).includes('changed')) {
      options.push(['changed', t('ZIP changed')])
    }
  }
  return `<div class="mod-filters">
    <input class="input" id="mod-search" type="search" aria-label="${tx('Search plugins')}"
      placeholder="${tx('Search plugins')}" value="${esc(session.query)}" ${busy ? 'disabled' : ''}>
    ${options.length > 1 ? `<select class="input" id="mod-filter" aria-label="${tx('Filter plugins')}" ${busy ? 'disabled' : ''}>
      ${options.map(([key, label]) => `<option value="${key}" ${session.filter === key ? 'selected' : ''}>${esc(label)}</option>`).join('')}
    </select>` : ''}
    ${button('reset-filter', t('Clear search'), busy, 'sm ghost')}
  </div>`
}

function visible(session: ModPackage, c: Component) {
  const installed = session.managed?.selections.includes(c.id)
  if (session.filter === 'installed' && !installed || session.filter === 'available' && installed ||
    session.filter === 'changed' && session.update?.packages[c.id] !== 'changed') return false
  const query = session.query.trim().toLowerCase()
  return !query || [c.id, c.name, ...c.features.map(f => f.name)].some(value => value.toLowerCase().includes(query))
}

// Before ZIPs have been fetched the backend has no installation plan yet.
// The reviewed catalog lists prerequisites first, including shared Core.
function selectedComponents(session: ModPackage) {
  if (session.plan) return session.plan.manifest.components
  const catalog = session.review!.catalog.components
  const selected = new Set(session.selections)
  for (const c of [...catalog].reverse()) {
    if (selected.has(c.id)) for (const id of c.requires) selected.add(id)
  }
  return catalog.filter(c => selected.has(c.id))
}

export function selectionSummary(session: ModPackage) {
  const selected = selectedComponents(session)
  if (!selected.length) return ''
  const hidden = selected.filter(c => !visible(session, c))
  const packages = session.packages?.packages
  const cached = packages?.filter(p => p.cached).length ?? 0
  return `<p><strong>${tx('Selected plugins')} · ${selected.length}</strong><br>
    ${selected.map(c => text(c.name)).join(' · ')}</p>
    ${hidden.length ? `<p class="mod-caution">${tx('Hidden by filters')} · ${hidden.map(c => text(c.name)).join(' · ')}</p>` : ''}
    ${packages ? `<p>${tx('ZIPs cached')} · ${cached}<br>${tx('ZIPs to download')} · ${packages.length - cached}</p>` : ''}`
}

export function components(session: ModPackage, busy: boolean) {
  const active = selectedComponents(session)
  function choice(key: string, label: string, note: string, required = false) {
    if (session.installed(key)) required = true
    return `<label class="mod-choice">
      <input type="checkbox" id="mod-choice-${esc(key)}" data-package-choice="${esc(key)}"
        ${session.selections.has(key) || required ? 'checked' : ''} ${busy || required ? 'disabled' : ''}>
      <span>${text(label)}${note ? `<small>${text(note)}</small>` : ''}</span></label>`
  }
  const matches = session.review!.catalog.components.filter(c => visible(session, c))
  if (!matches.length) return `<p role="status">${tx('No matching plugins.')}</p>`
  return matches.map(c => {
    const parent = active.find(p => p.requires.includes(c.id))
    const selected = !!parent || session.selections.has(c.id)
    const features = c.features.map(f => {
      const key = c.id + '/' + f.id
      const enabled = session.selections.has(key) || (selected && !f.optional)
      const reused = session.plan?.reusedAssets?.includes(key)
      if (session.trusted && key === 'interiors/catalog') {
        const note = session.catalogPath ? t('Reuse a local catalog without scanning.')
          : reused ? t('Reuse verified files') : t('Generate offline from game files.')
        return `<div class="mod-options">${choice(key, f.name, note, selected)}
          ${enabled ? catalogPicker(session, busy) : ''}</div>`
      }
      const inputs = f.inputs.filter(i => i.optional).map(i =>
        choice(key + '/' + i.id, baseName(i.url), formatBytes(i.bytes))).join('')
      const tool = f.prepare.find(step => step.type === 'package-tool')
      // Before the first selection we have the catalog but no host plan.
      const platform = tool?.linuxPath ? session.plan?.platform ?? `${tool.platform} / linux-x86_64` : tool?.platform
      const size = f.inputs.reduce((sum, i) => sum + (i.optional ? 0 : i.bytes), 0)
      const note = reused ? t('Reuse verified files') : [size && formatBytes(size), platform].filter(Boolean).join(' · ')
      return `<div class="mod-options">${choice(key, f.name, note, selected && !f.optional)}
        ${enabled && inputs ? `<div class="mod-options">${inputs}</div>` : ''}</div>`
    }).join('')
    const installed = session.sameIndex && session.managed?.selections.includes(c.id)
    const change = session.update?.packages[c.id]
    const zip = session.packages?.packages.find(item => item.id === c.id)
    const note = [
      parent ? t('Required by {0}', parent.name) : installed ? t('Installed v{0}', session.managed!.version) : '',
      change === 'changed' ? t('ZIP changed') : change === 'unchanged' ? t('ZIP unchanged')
        : change === 'unknown' ? t('ZIP comparison unavailable') : '',
      zip?.file, zip && formatBytes(zip.bytes), zip?.cached && t('Cached'),
    ].filter(Boolean).join(' · ')
    return `<section class="mod-component">${choice(c.id, c.name, note, !!parent)}${features}</section>`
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
  const name = source ? baseName(session.local.get(p.sha256) ?? source.url)
    : session.packages?.packages.find(item => item.sha256 === p.sha256)?.file
  const status = p.stage === 'download' ? t('Downloading…') : p.stage === 'verified' ? t('Verified') : t('Verifying SHA-256 checksum…')
  return `<span>${esc(status)} · ${p.index}/${p.count}</span>
    <bdi>${esc(name ?? '')}</bdi>
    <progress aria-label="${esc(status)}" value="${p.bytes}" max="${p.total || 1}"></progress>
    <span>${esc(formatBytes(p.bytes))} / ${esc(formatBytes(p.total))}</span>`
}

function summary(session: ModPackage, busy: boolean) {
  const { review, checking, plan, result, error } = session
  const { bytes, missing } = session.transfer()
  const tools = plan?.manifest.components.flatMap(c => c.features.flatMap(f =>
    f.prepare.flatMap(step => {
      if (step.type === 'package-tool' && step.path) return [step.path]
      if (step.type !== 'interior-catalog') return []
      const path = plan.platform === 'linux-x86_64' ? step.linuxPath : step.path
      return path ? [path] : []
    })))
  let action = ''
  if (session.batch) {
    action = `<div id="mod-pkg-progress" role="status">${progressContent(session)}</div>`
      + button('cancel', t('Cancel'), session.canceling)
  } else if (session.discovering || (session.remoteIndex && checking)) {
    action = `<p role="status">${session.discovering ? tx('Checking for VIckiMOD releases…') : tx('Checking…')}</p>` +
      button('cancel', t('Cancel'), false)
  } else if (checking) action = `<p role="status">${tx('Checking…')}</p>`
  else if (session.packages?.downloadBytes) {
    action = `<dl><div><dt>${tx('New downloads')}</dt><dd>${esc(formatBytes(session.packages.downloadBytes))}</dd></div></dl>` +
      button('packages', t('Download and verify'), busy, 'primary', icons.download)
  } else if (result) {
    action = `<p role="status" class="mod-verified">${icons.check}${tx('{0}/{1} Verified', result.verified, plan!.downloads.length)}</p>
      <p>${tx('Files cached. No mods were activated.')}</p>`
  } else if (plan?.downloads.length && session.sources && !session.ready) {
    action = button('fetch', bytes ? t('Download and verify') : t('Verify files'), busy || missing, 'primary', bytes ? icons.download : icons.shieldCheck)
    if (missing) action += `<p class="mod-caution">${tx('Local file required')}</p>`
  } else if (error && session.packagePath && session.manifestPath) action = button('retry', t('Retry'), busy, '', icons.refresh)
  else if (plan && !plan.downloads.length) action = `<p>${tx('No dependencies required.')}</p>`
  else if (session.ready) action = `<p class="mod-verified">${icons.check}${tx('Verified')}</p>`
  else if (review && !session.trusted) action = `<p>${tx('Select components to review dependencies.')}</p>`
  if (session.ready) {
    action += button('preview', t('Review installation'), busy, 'primary')
    if (!result && plan?.downloads.length) action += button('fetch', t('Verify files'), busy, 'sm ghost', icons.shieldCheck)
  }

  return `<aside class="side-card mod-review">
    <h2>${tx('Review')}</h2>
    ${review ? `<p class="mod-verified">${icons.shieldCheck}${review.indexSha256 ? indexFile + ' · ' : ''}${tx('SHA-256 Verified')}</p>` : ''}
    ${!review ? `<p>${tx('Only approved VIckiMOD packages can be installed.')}</p>`
      : session.trusted ? trustLabel(review.trust) : `<p>${tx('Publisher unverified. Only use files you trust.')}</p>`}
    ${review ? `<div id="mod-selection" aria-live="polite">${selectionSummary(session)}</div>` : ''}
    ${plan && session.sources ? `<dl>
      <div><dt>${tx('New downloads')}</dt><dd>${esc(formatBytes(bytes))}</dd></div>
      <div><dt>${tx('Estimated output')}</dt><dd>${esc(formatBytes(plan.estimatedOutputBytes))}</dd></div>
      </dl>` : ''}
    ${tools?.map(path => `<p class="mod-caution">${tx('Tool requires approval')}<br>${text(path)}</p>`).join('') ?? ''}
    ${busy && !session.batch ? `<p role="status">${tx('Stop the current operation before changing mods.')}</p>` : ''}
    ${error ? `<p role="alert" class="mod-caution">${text(error)}</p>` : ''}
    ${action}
  </aside>`
}

function trustLabel(trust: ModReview['trust']) {
  if (trust !== 'signed' && trust !== 'pinned') return ''
  return `<p class="mod-verified">${icons.shieldCheck}${trust === 'signed'
    ? tx('Signed by lugS0') : tx('Matches the reviewed VIckiMOD package')}</p>`
}

function fileList(label: string, paths: string[] = []) {
  if (!paths.length) return ''
  return `<details class="mod-changes"><summary>${label} · ${paths.length}</summary>
    <ul class="mod-targets" dir="ltr" tabindex="0" aria-label="${label}">
      ${paths.map(path => `<li><code>${text(path)}</code></li>`).join('')}
    </ul></details>`
}

function managedFiles(status: ManagedStatus) {
  const installed = status.selections.length > 0
  const components = [...plugins].filter(([key]) => status.selections.includes(key))
    .map(([key, name]) => key === 'vehicles' && status.selections.includes('vehicles/real-car-logos')
      ? name + ' · Real Car Logos' : name)
  return `<section class="mod-managed">
    <h2>VIckiMOD · ${installed ? tx('Installed v{0}', status.version) : tx('Generated files')}</h2>
    ${components.length ? `<p>${components.join(' · ')}</p>` : ''}
    <code dir="ltr">${text(status.runtime)}</code>
    <p>${tx('Managed files')} · ${status.owned} (${tx('Generated files')} · ${status.generated})</p>
    ${status.sharedDataPlugins?.length ? `<p class="mod-caution">${tx('Another copy may use these files. Keeping generated data for {0}.', status.sharedDataPlugins.map(id => plugins.get(id)).join(' · '))}</p>` : ''}
    ${fileList(tx('Installed but turned off'), status.disabled)}
    ${fileList(tx('Missing'), status.missing)}
    ${fileList(tx('Modified files'), status.modified)}
  </section>`
}

function dataLabel(ids: string[]) {
  return t('Remove generated files for {0}', ids.map(id => plugins.get(id)).join(' · '))
}

function management(session: ModPackage, busy: boolean) {
  const { managed, removed, statusError, loading } = session
  if (loading) return `<p role="status">${tx('Verifying mod files…')}</p>`
  return `${removed ? `<p role="status">${tx('Removed {0} · Kept {1}', removed.removed, removed.kept)}</p>` : ''}
    ${statusError ? `<p class="mod-warning" role="alert">${text(statusError)}</p>` : ''}
    ${managed ? managedFiles(managed) : ''}
    ${managed || statusError ? `<div class="mod-buttons mod-maintenance">
      ${button('refresh', t('Refresh'), busy, 'sm ghost', icons.refresh)}
      ${session.removablePlugins.length ? button('remove-plugins', t('Remove selected plugins'), busy, 'sm') : ''}
      ${session.retainedDataPlugins.length ? button('remove-retained', dataLabel(session.retainedDataPlugins), busy, 'sm') : ''}
      ${managed && (managed.selections.length || managed.generatedPlugins.length) ? button('uninstall', managed.selections.length ? t('Uninstall') : t('Remove generated files'), busy, 'sm') : ''}
    </div>` : ''}
    ${managed?.selections.length ? `<h2>${tx('Update or repair')}</h2>
      <p class="mod-note">${tx('Repair restores missing files. Modified files stay unchanged.')}</p>` : ''}`
}

function removal(session: ModPackage, busy: boolean) {
  const status = session.managed!
  const { removeData, plugins: selected, retained } = session.removal!
  const names = (ids: string[]) => ids.map(id => plugins.get(id)).join(' · ')
  const ready = retained ? session.retainedDataPlugins.length > 0
    : selected ? selected.length > 0 : status.selections.length > 0 || removeData
  return `<div class="page-main">${managedFiles(status)}
    ${selected ? `<h2>${tx('Plugins')}</h2>${session.removablePlugins.map(id =>
      `<label class="mod-choice"><input type="checkbox" id="mod-remove-${id}" data-remove-plugin="${id}"
        ${selected.includes(id) ? 'checked' : ''} ${busy ? 'disabled' : ''}>
        <span>${esc(plugins.get(id))}</span></label>`).join('')}` : ''}
    ${session.canRemoveData ? `<label class="mod-choice"><input type="checkbox" data-remove-generated
      id="mod-remove-generated" ${removeData ? 'checked' : ''} ${busy ? 'disabled' : ''}>
      <span>${selected ? esc(dataLabel(session.selectedDataPlugins)) : tx('Remove generated files')}</span></label>` : ''}
  </div><aside class="side-card mod-review">
    <h2>${tx('Review')}</h2>
    ${selected?.length ? `<p role="status"><strong>${esc(names(selected))}</strong></p>` : ''}
    ${retained ? `<p><strong>${esc(dataLabel(session.retainedDataPlugins))}</strong></p>` : ''}
    ${selected || retained ? `<p>${tx('VIckiMOD Core stays installed.')}</p>`
      : status.sharedCore ? `<p>${tx('VIckiMOD Core stays installed because another mod uses it.')}</p>` : ''}
    <p>${tx('Settings, saves, modified files and files you added stay in place.')}</p>
    ${session.batch ? `<p role="status">${tx('Removing…')}</p>` :
      button('confirm-removal', t('Confirm removal'), busy || !ready)}
  </aside>`
}

function installStatus(stage: InstallProgress['stage'], canceling: boolean) {
  if (stage === 'installing') return tx('Installing…')
  if (canceling) return tx('Canceling…')
  switch (stage) {
    case 'checking': return tx('Checking…')
    case 'preparing': return tx('Preparing…')
    case 'scanning': return tx('Scanning game files…')
    case 'validating': return tx('Verifying mod files…')
  }
}

function installation(session: ModPackage, busy: boolean) {
  const confirmation = session.confirmation!
  const { preview, outcome, stage } = confirmation
  const { tool, catalog, gameDir } = preview
  function consent(key: 'native' | 'tool' | 'generator', label: string) {
    if (outcome || stage) return ''
    return `<label class="mod-choice"><input type="checkbox" id="mod-consent-${key}" data-package-consent="${key}"
      ${confirmation[key] ? 'checked' : ''} ${busy ? 'disabled' : ''}><span>${label}</span></label>`
  }
  function source(file: { path: string; sha256: string }) {
    return `<code dir="ltr">${text(file.path)}<br>SHA-256 ${esc(file.sha256)}</code>`
  }
  let action = ''
  if (outcome) {
    action = `<p class="mod-verified" role="status">${icons.check}${tx('Installed')}</p>
      <p>${tx('New {0} · Reused {1}', outcome.installed, outcome.reused)}</p>`
  } else if (stage) {
    action = `<p role="status">${installStatus(stage, session.canceling)}</p>`
    if (stage === 'scanning' && confirmation.scanStarted !== undefined && !session.canceling) {
      const elapsed = formatDuration(performance.now() - confirmation.scanStarted)
      action += `<p>${tx('Elapsed')} · <span id="mod-scan-elapsed" dir="ltr" role="timer">${elapsed}</span></p>`
    }
    if (stage !== 'installing') action += button('cancel', t('Cancel'), session.canceling)
  } else {
    if (busy) action += `<p role="status">${tx('Stop the current operation before changing mods.')}</p>`
    const label = session.update?.state === 'rebuild' ? t('Install')
      : preview.replaced?.length ? t('Update') : preview.repaired?.length ? t('Repair') : t('Install')
    action += button('install', label, busy || !session.approved, 'primary')
  }
  return `<div class="page-main mod-install">
    <h2>${tx('Destinations')} · ${preview.paths.length}</h2>
    <code dir="ltr">${text(preview.runtime)}</code>
    ${!outcome && preview.previousVersion ? `<p>${tx('Installed v{0}', preview.previousVersion)}</p>` : ''}
    ${!outcome && session.update?.state === 'rebuild' ? `<p>${tx('New build of the same version')}</p>` : ''}
    ${fileList(tx('Files to replace'), preview.replaced)}
    ${fileList(tx('Files to restore'), preview.repaired)}
    ${fileList(tx('Installed but turned off'), preview.disabled)}
    <ul class="mod-targets" dir="ltr" tabindex="0" aria-label="${tx('Destinations')}">
      ${preview.paths.map(path => `<li><code>${text(path)}</code></li>`).join('')}
    </ul>
    ${consent('native', tx('Install native mods. They may load on the next launch if enabled.'))}
    ${catalog?.source === 'local' ? `<section class="mod-tool mod-local-catalog">
      ${source(catalog)}<p>${tx('Interior placements · {0}', catalog.placements)}</p>
    </section>` : ''}
    ${tool || catalog?.source === 'generate' ? `<section class="mod-tool">
      ${gameDir ? `<p>${tx('Approved tools can access this game folder.')}<code dir="ltr">${text(gameDir)}</code></p>` : ''}
      ${tool ? source(tool) + consent('tool', tx('Run {0} offline with my full user permissions.', baseName(tool.path))) : ''}
      ${catalog?.source === 'generate' ? `<div class="mod-generator">
        ${source(catalog)}
        ${consent('generator', tx('Run {0} offline with my full user permissions.', baseName(catalog.path)))}
      </div>` : ''}
    </section>` : ''}
  </div><aside class="side-card mod-review">
    <h2>${tx('Components')}</h2>
    ${session.plan!.manifest.components.map(c => `<p><strong>${text(c.name)}</strong>
      ${c.features.map(f => `<br>${text(f.name)}${preview.reusedAssets?.includes(c.id + '/' + f.id)
        ? ` · ${tx('Reuse verified files')}` : ''}`).join('')}</p>`).join('')}
    ${trustLabel(preview.trust)}
    ${catalog?.source === 'generate' ? `<p>${tx('Estimated output')} · ${esc(formatBytes(session.plan!.estimatedOutputBytes))}</p>` : ''}
    <p>${preview.previousVersion || preview.replaced?.length
      ? tx('Settings, saves, modified files and files you added stay in place.')
      : tx('Identical files are reused. No files are overwritten. Launcher and mod settings stay unchanged.')}</p>
    ${session.error ? `<p role="alert" class="mod-caution">${text(session.error)}</p>` : ''}
    ${action}
  </aside>`
}

export function renderPackage(session: ModPackage, busy: boolean) {
  const { review, plan, sources, confirmation } = session
  const catalog = review?.catalog
  const initial = !session.packagePath && !session.manifestPath
  const browse = session.managed?.selections.length ? t('Check for updates') : t('Browse VIckiMOD')
  const localHint = tx('Choose a ZIP or vickimod-index.json, then choose vicki-mod.json from the same release.')
  // Only show the project emblem when the package identity has been verified.
  const packageName = session.trusted
    ? '<bdi class="package-mark">VIckiMOD</bdi>'
    : text(catalog?.id ?? '')
  const title = session.removal?.retained ? tx('Remove generated files')
    : session.removal?.plugins ? tx('Remove selected plugins')
    : session.removal ? (session.managed!.selections.length ? tx('Uninstall VIckiMOD?') : tx('Remove generated files'))
    : catalog ? `${packageName} · ${text(catalog.version)}` : session.remoteIndex ? esc(browse) : tx('Install mod')
  const hint = confirmation ? (confirmation.outcome ? tx('Installed') : tx('Review installation'))
    : initial ? tx('Browse VIckiMOD on GitHub or choose local files.')
    : !review ? (session.remoteIndex ? '' : localHint)
    : session.trusted ? tx('Select components to review dependencies.')
    : tx('Review and cache dependencies. No mod will be installed or run.')
  const disabled = busy || session.loading || session.discovering
  const filesView = review ? `<details class="mod-package-files"><summary>${text(review.indexSha256 ? indexFile : review.catalog.package.file)} · ${text(review.catalog.gameBuild)}</summary>
    <code dir="ltr">SHA-256 ${esc(review.indexSha256 ?? review.catalog.package.sha256)}</code>${session.remoteIndex ? '' : files(session, busy)}</details>`
    : session.remoteIndex ? '' : files(session, disabled)
  return `<div class="mods-page mod-package" id="mod-package">
    <div class="page-head">
      <div><h1 id="mod-pkg-title" tabindex="-1">${title}</h1>
      ${session.removal || !hint ? '' : `<p>${hint}</p>`}</div>
      ${button('back', t('Back'), !!session.batch)}
    </div>
    <div class="page-cols">${session.removal ? removal(session, busy) : confirmation ? installation(session, busy) : `<div class="page-main">
      ${initial ? management(session, disabled) + `<div class="mod-buttons mod-maintenance">
        ${button('browse', browse, disabled, 'primary', icons.refresh)}
      </div><p class="mod-note">${localHint}</p>` : ''}
      ${releaseInfo(session)}
      ${filesView}
      ${review ? `<h2>${tx('Components')}</h2>${filters(session, busy)}
        <div id="mod-plugin-list">${components(session, busy)}</div>` : ''}
      ${plan?.downloads.length && sources ? `<h2>${tx('Dependencies')}</h2>
        ${plan.downloads.map(d => dependency(session, d, busy)).join('')}` : ''}
    </div>${summary(session, busy)}`}</div></div>`
}
