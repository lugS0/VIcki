import { icons } from './controls'
import { t } from './i18n'
import { baseName, formatBytes, formatDuration, tx } from './render'
import { esc } from './ui'

// Only use the backend's parsed catalog and resolved plan for display. The
// original manifest is kept unchanged for revalidation on every request.
type Source = { sha256: string; url: string; bytes: number }
type Input = Source & { id: string; version: string; optional: boolean }
type Feature = {
  id: string; name: string; optional: boolean; inputs: Input[]
  prepare: { type: string; path?: string; linuxPath?: string; platform?: string }[]
}
type Component = { id: string; name: string; requires: string[]; features: Feature[] }
type Catalog = {
  id: string; version: string; gameBuild: string; components: Component[]
  package: { file: string; sha256: string }
}
type InstallTrust = 'pinned' | 'signed'
export type ModReview = { manifest: string; catalog: Catalog; trust: InstallTrust | 'unverified' }
export type ModPlan = { platform: string; manifest: Catalog; downloads: Source[]; estimatedOutputBytes: number }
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
  packageSha256: string; inputs: string[]; tool: { path: string; sha256: string } | null
  catalog?: CatalogPreview | null
}
export type InstallProgress = { batch: number; stage: 'checking' | 'preparing' | 'scanning' | 'validating' | 'installing' }
export type InstallResult = { installed: number; reused: number }
type Confirmation = {
  preview: InstallPreview; native: boolean; tool: boolean; generator: boolean
  stage?: InstallProgress['stage']; scanStarted?: number; outcome?: InstallResult
}

const existingCatalog = 'interiors/catalog/existing'

export class ModPackage {
  manifestPath = ''
  packagePath = ''
  catalogPath = ''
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
  confirmation?: Confirmation
  error?: string

  get trusted() {
    return this.review?.catalog.id === 'six-mods' &&
      (this.review.trust === 'signed' || this.review.trust === 'pinned')
  }

  get ready() {
    const { sources, plan } = this
    return this.trusted && !this.batch && !this.checking && !!sources && !!plan &&
      plan.manifest.components.length > 0 &&
      plan.manifest.components.every(c => ['core', 'vehicles', 'interiors'].includes(c.id)) &&
      this.selections.has(existingCatalog) === !!this.catalogPath &&
      plan.downloads.every(d => sources.cached.includes(d.sha256) && !this.local.has(d.sha256))
  }

  get approved() {
    const c = this.confirmation
    return this.ready && !!c && !c.outcome && c.native && (!c.preview.tool || c.tool) &&
      (c.preview.catalog?.source !== 'generate' || c.generator)
  }

  setCatalog(path: string) {
    this.catalogPath = path
    this.select(existingCatalog, !!path)
  }

  select(key: string, checked: boolean) {
    this.confirmation = undefined
    if (checked) {
      const parts = key.split('/')
      for (let i = 1; i <= parts.length; i++) this.selections.add(parts.slice(0, i).join('/'))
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

function catalogPicker(path: string, busy: boolean) {
  return `<div class="mod-catalog">
    ${path ? `<code dir="ltr">${text(path)}</code>` : ''}
    <div class="mod-buttons">
      ${button('catalog', path ? t('Change') : t('Reuse interiors_catalog.json'), busy, 'sm', icons.folder,
        path ? 'interiors_catalog.json' : '')}
      ${path ? button('generate', t('Generate instead'), busy, 'sm ghost') : ''}
    </div>
  </div>`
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
      if (session.trusted && key === 'interiors/catalog') {
        const note = session.catalogPath ? t('Reuse a local catalog without scanning.')
          : t('Generate offline from game files.')
        return `<div class="mod-options">${choice(key, f.name, note, selected)}
          ${enabled ? catalogPicker(session.catalogPath, busy) : ''}</div>`
      }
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
  const tools = plan?.manifest.components.flatMap(c => c.features.flatMap(f =>
    f.prepare.filter(s => s.path && (s.type === 'package-tool' || s.type === 'interior-catalog'))))
  let action = ''
  if (session.batch) {
    action = `<div id="mod-pkg-progress" role="status">${progressContent(session)}</div>`
      + button('cancel', t('Cancel'), session.canceling)
  } else if (checking) action = `<p role="status">${tx('Checking…')}</p>`
  else if (result) {
    action = `<p role="status" class="mod-verified">${icons.check}${tx('{0}/{1} Verified', result.verified, plan!.downloads.length)}</p>
      <p>${tx('Files cached. No mods were activated.')}</p>`
  } else if (plan?.downloads.length && session.sources && !session.ready) {
    action = button('fetch', bytes ? t('Download and verify') : t('Verify files'), busy || missing, 'primary', bytes ? icons.download : icons.shieldCheck)
    if (missing) action += `<p class="mod-caution">${tx('Local file required')}</p>`
  } else if (error) action = button('retry', t('Retry'), busy, '', icons.refresh)
  else if (plan && !plan.downloads.length) action = `<p>${tx('No dependencies required.')}</p>`
  else if (session.ready) action = `<p class="mod-verified">${icons.check}${tx('Verified')}</p>`
  else if (review && !session.trusted) action = `<p>${tx('Select components to review dependencies.')}</p>`
  if (session.ready) {
    action += button('preview', t('Review installation'), busy, 'primary')
    if (!result && plan?.downloads.length) action += button('fetch', t('Verify files'), busy, 'sm ghost', icons.shieldCheck)
  }

  return `<aside class="side-card mod-review">
    <h2>${tx('Review')}</h2>
    ${review ? `<p class="mod-verified">${icons.shieldCheck}${tx('SHA-256 Verified')}</p>` : ''}
    ${session.trusted ? trustLabel(review!.trust) : `<p>${tx('Publisher unverified. Only use files you trust.')}</p>`}
    ${plan && session.sources ? `<dl>
      <div><dt>${tx('New downloads')}</dt><dd>${esc(formatBytes(bytes))}</dd></div>
      <div><dt>${tx('Estimated output')}</dt><dd>${esc(formatBytes(plan.estimatedOutputBytes))}</dd></div>
      </dl>` : ''}
    ${tools?.map(tool => `<p class="mod-caution">${tx('Tool requires approval')}<br>${text(plan?.platform === 'linux-x86_64' && tool.linuxPath ? tool.linuxPath : tool.path!)}</p>`).join('') ?? ''}
    ${busy && !session.batch ? `<p role="status">${tx('Stop the current operation before changing mods.')}</p>` : ''}
    ${error ? `<p role="alert" class="mod-caution">${text(error)}</p>` : ''}
    ${action}
  </aside>`
}

function trustLabel(trust: ModReview['trust']) {
  if (trust !== 'signed' && trust !== 'pinned') return ''
  return `<p class="mod-verified">${icons.shieldCheck}${trust === 'signed'
    ? tx('Signed by lugS0') : tx('Matches the reviewed Six Mods package')}</p>`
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
    action += button('install', t('Install'), busy || !session.approved, 'primary')
  }
  return `<div class="page-main mod-install">
    <h2>${tx('Destinations')} · ${preview.paths.length}</h2>
    <code dir="ltr">${text(preview.runtime)}</code>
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
      ${c.features.map(f => `<br>${text(f.name)}`).join('')}</p>`).join('')}
    ${trustLabel(preview.trust)}
    ${catalog?.source === 'generate' ? `<p>${tx('Estimated output')} · ${esc(formatBytes(session.plan!.estimatedOutputBytes))}</p>` : ''}
    <p>${tx('Identical files are reused. No files are overwritten. Launcher and mod settings stay unchanged.')}</p>
    ${session.error ? `<p role="alert" class="mod-caution">${text(session.error)}</p>` : ''}
    ${action}
  </aside>`
}

export function renderPackage(session: ModPackage, busy: boolean) {
  const { review, plan, sources, confirmation } = session
  const catalog = review?.catalog
  const title = catalog ? `${text(catalog.id)} · ${text(catalog.version)}` : tx('Install mod')
  const hint = confirmation ? (confirmation.outcome ? tx('Installed') : tx('Review installation'))
    : !review ? tx('Only approved Six Mods packages can be installed.')
    : session.trusted ? tx('Select components to review dependencies.')
    : tx('Review and cache dependencies. No mod will be installed or run.')
  const filesView = review ? `<details class="mod-package-files"><summary>${text(review.catalog.package.file)} · ${text(review.catalog.gameBuild)}</summary>
    <code dir="ltr">SHA-256 ${esc(review.catalog.package.sha256)}</code>${files(session, busy)}</details>`
    : `<p class="mod-note">${tx('Choose the mod ZIP and its vodka-mod.json manifest.')}</p>${files(session, busy)}`
  return `<div class="mods-page mod-package" id="mod-package">
    <div class="page-head">
      <div><h1 id="mod-pkg-title" tabindex="-1">${title}</h1>
      <p>${hint}</p></div>
      ${button('back', t('Back'), !!session.batch)}
    </div>
    <div class="page-cols">${confirmation ? installation(session, busy) : `<div class="page-main">
      ${filesView}
      ${review ? `<h2>${tx('Components')}</h2>${components(session, busy)}` : ''}
      ${plan?.downloads.length && sources ? `<h2>${tx('Dependencies')}</h2>
        ${plan.downloads.map(d => dependency(session, d, busy)).join('')}` : ''}
    </div>${summary(session, busy)}`}</div></div>`
}
