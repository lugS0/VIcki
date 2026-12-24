import { Channel, invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { backendText } from '../backend-text'
import { t } from '../i18n'
import {
  ModPackage, components, indexFile, progressContent, renderPackage, selectionSummary,
  type InstallPreview, type InstallProgress, type InstallResult,
  type ManagedStatus, type RemovalResult,
  type ModPlan, type ModProgress, type ModReview, type ModSources, type ModSummary, type VickiModPackages, type VickiModUpdate,
} from '../mod-package'
import { el, formatDuration } from '../render'
import { state } from '../state'
import { views } from '../views'

// Retain the review when changing tabs. Back explicitly discards all selections.
let current: ModPackage | undefined
let revision = 0
let statusRequest: number | undefined

function cancelStatus() {
  if (statusRequest === undefined) return
  statusRequest = undefined
  // The revision guard still discards late replies if cancellation fails.
  void invoke('cancel_mod_review').catch(() => {})
}

function redraw(focus?: string) {
  if (state.tab !== 'Mods') return
  views.renderPane()
  if (focus) el(focus)?.focus()
}

async function loadManaged(session: ModPackage) {
  const id = ++revision
  statusRequest = id
  session.loading = true
  session.managed = session.statusError = undefined
  redraw('mod-pkg-title')
  try {
    const status = await invoke<ManagedStatus | null>('managed_mod_status')
    if (id === revision && current === session) session.managed = status ?? undefined
  } catch (error) {
    if (id === revision && current === session) session.statusError = backendText(String(error))
  } finally {
    if (statusRequest === id) statusRequest = undefined
    session.loading = false
    if (id === revision && current === session) redraw()
  }
}

export function openModPackage() {
  current = new ModPackage()
  return loadManaged(current)
}

export function renderModPackage(busy: boolean) {
  if (current) return renderPackage(current, busy)
}

type Release = { manifestPath: string; packagePath: string; review: ModReview; notes: string; update: VickiModUpdate | null }

// Discard the old selections and approvals. Refresh local state only, leaving
// the next GitHub check to an explicit click.
function installationChanged() {
  current = new ModPackage()
  current.error = t('The VIckiMOD download plan changed. Review the packages again.')
  return loadManaged(current)
}

// Compare the active installation shown before discovery with the receipt
// the backend used. A generated-data-only receipt is not an active install.
function matchesInstallation(managed: ManagedStatus | undefined, update: VickiModUpdate | null, review: ModReview) {
  if (!managed?.selections.length) return update === null
  if (!update || update.receiptSha256 !== managed.receiptSha256 || update.installedVersion !== managed.version) return false
  const ids = managed.selections.filter(key => !key.includes('/'))
  if (!update.packages || Object.keys(update.packages).length !== ids.length ||
    !ids.every(id => ['changed', 'unchanged', 'unknown'].includes(update.packages[id]) &&
      review.catalog.components.some(c => c.id === id))) return false
  if (managed.version !== review.catalog.version) return update.state === 'update'
  const sameBuild = managed.packageSha256 === review.indexSha256 || managed.packageSha256 === review.catalog.package.sha256
  return update.state === (sameBuild ? 'current' : 'rebuild')
}

// Only this button initiates release discovery. Selection, retry and review
// use the already authenticated metadata for this exact release.
async function browse(session: ModPackage) {
  if (session.packagePath || session.manifestPath || session.discovering) return
  const id = ++revision
  statusRequest = id
  session.discovering = true
  session.error = undefined
  redraw('mod-pkg-cancel')
  try {
    const release = await invoke<Release | null>('discover_vickimod')
    if (session !== current || id !== revision) return
    if (!release) {
      session.error = t('No compatible VIckiMOD release is available.')
      return
    }
    const { manifestPath, packagePath, review: next } = release
    const dir = packagePath.slice(0, -indexFile.length)
    if (!/[\\/]$/.test(dir) || packagePath !== dir + indexFile || manifestPath !== dir + 'vicki-mod.json' ||
      next.catalog.id !== 'vickimod' || next.trust !== 'signed' || !next.indexSha256 || !/^[a-f0-9]{64}$/.test(next.indexSha256)) {
      throw new Error(t('Only approved VIckiMOD packages can be installed.'))
    }
    if (!matchesInstallation(session.managed, release.update, next) || typeof release.notes !== 'string') {
      return installationChanged()
    }
    session.packagePath = packagePath
    session.manifestPath = manifestPath
    session.remoteIndex = next.indexSha256
    session.notes = release.notes
    session.update = release.update
    session.discovering = false
    statusRequest = undefined
    await review(session, next)
  } catch (error) {
    if (session === current && id === revision) session.error = backendText(String(error))
  } finally {
    if (statusRequest === id) statusRequest = undefined
    if (session === current && id === revision) {
      session.discovering = false
      redraw('mod-pkg-browse')
    }
  }
}

function packageSelections(session: ModPackage) {
  return { indexSha256: session.remoteIndex, selections: [...session.selections] }
}

function checkedPackages(session: ModPackage, plan: VickiModPackages) {
  const selected = new Set(['core', ...[...session.selections].map(s => s.split('/')[0])])
  let bytes = 0
  for (const pkg of plan.packages) {
    if (!selected.delete(pkg.id) || pkg.file !== `vickimod-${pkg.id}-win64.zip` || !/^[a-f0-9]{64}$/.test(pkg.sha256) ||
      !Number.isSafeInteger(pkg.bytes) || pkg.bytes <= 0 || typeof pkg.cached !== 'boolean') return false
    if (!pkg.cached) bytes += pkg.bytes
  }
  return !selected.size && bytes === plan.downloadBytes
}

async function review(session: ModPackage, discovered?: ModReview) {
  if (!session.manifestPath || !session.packagePath) { redraw(); return }
  if (session.checking && (session.remoteIndex || session.plan)) cancelStatus()
  const id = ++revision
  const valid = () => current === session && id === revision
  session.checking = true
  session.error = session.result = session.plan = session.sources = session.confirmation = session.packages = undefined
  redraw()
  try {
    if (!session.review) {
      const { manifestPath, packagePath } = session
      const next = discovered ?? await invoke<ModReview>('review_mod_package', { manifestPath, packagePath })
      if (!valid()) return
      if (session.remoteIndex && (next.indexSha256 !== session.remoteIndex || next.trust !== 'signed' ||
        next.catalog.id !== 'vickimod' || !matchesInstallation(session.managed, session.update, next) ||
        (session.previousManifest && session.previousManifest !== next.manifest))) {
        throw new Error(t('The required tools or files changed. Review your selection again.'))
      }
      if (session.previousManifest !== next.manifest || session.previousIndex !== next.indexSha256) {
        session.selections.clear()
        session.local.clear()
        session.catalogPath = ''
      }
      session.previousManifest = next.manifest
      session.previousIndex = next.indexSha256
      session.review = next
      if (session.trusted && session.managed && !session.sameIndex) {
        for (const choice of session.managed.selections) session.select(choice, true)
      }
      if (!session.trusted && session.catalogPath) session.setCatalog('')
    }
    if (!session.selections.size) { cancelStatus(); return }
    if (session.remoteIndex) {
      statusRequest = id
      const packages = await invoke<VickiModPackages>('plan_vickimod_packages', packageSelections(session))
      if (!valid()) return
      if (!checkedPackages(session, packages)) {
        throw new Error(t('The required tools or files changed. Review your selection again.'))
      }
      session.packages = packages
      if (packages.downloadBytes) return
    }
    const args = { manifest: session.review.manifest, selections: [...session.selections] }
    const managed = session.trusted && session.managed
    if (managed) statusRequest = id
    const plan = managed
      ? await invoke<ModPlan>('plan_managed_mod_install', packageArgs(session))
      : await invoke<ModPlan>('plan_mod_install', args)
    if (!valid()) return
    let sources: ModSources = { cached: [], manual: [] }
    if (plan.downloads.length) {
      statusRequest = id
      sources = await invoke<ModSources>('mod_dependency_status', args)
    } else if (statusRequest !== id) cancelStatus()
    if (!valid()) return
    session.plan = plan
    session.sources = sources
  } catch (error) {
    if (valid()) {
      if (statusRequest !== id) cancelStatus()
      session.error = backendText(String(error))
    }
  } finally {
    if (statusRequest === id) statusRequest = undefined
    if (valid()) {
      session.checking = false
      redraw()
    }
  }
}

async function choose(session: ModPackage, key: string) {
  const catalog = key === 'catalog' || key === 'generate'
  if (catalog && (!session.trusted || !session.selections.has('interiors'))) return
  // Invalidate a pending install preview before the dialog opens. A result
  // for the old file must not become an approval page behind the dialog.
  if (session.checking && session.plan) {
    ++revision
    cancelStatus()
    session.checking = false
    redraw()
  }
  const id = revision
  const file = key.startsWith('file-') || key.startsWith('clear-')
  const digest = key.slice(key.indexOf('-') + 1)
  const path = key.startsWith('clear-') || key === 'generate' ? '' : await open({
    multiple: false,
    filters: file ? undefined : key === 'zip'
      ? [{ name: `ZIP / ${indexFile}`, extensions: ['zip', 'json'] }]
      : [{ name: catalog ? 'interiors_catalog.json' : 'vicki-mod.json', extensions: ['json'] }],
  })
  if (typeof path !== 'string' || id !== revision || current !== session || session.batch || session.confirmation) return
  if (catalog) {
    session.setCatalog(path)
    await review(session)
    return
  }
  if (file) {
    if (!session.plan?.downloads.some(source => source.sha256 === digest)) return
    ++revision
    session.checking = false
    if (path) session.local.set(digest, path)
    else session.local.delete(digest)
    session.error = session.result = undefined
    redraw()
    return
  }
  cancelStatus()
  current = new ModPackage()
  current.managed = session.managed
  current.statusError = session.statusError
  current.manifestPath = key === 'manifest' ? path : session.manifestPath
  current.packagePath = key === 'zip' ? path : session.packagePath
  await review(current)
}

// Always redo the package and cache checks after an interrupted operation.
// A retry cannot download, grant permission or resume an installation.
function invalidate(session: ModPackage, error: unknown) {
  // Cancel can cross the first commit progress event. Preserve any rollback
  // warning and recovery path when the operation failed during publication.
  const message = String(error)
  const canceled = message === 'Mod installation canceled.' || message === 'Mod dependency transfer canceled.'
  session.error = session.canceling && canceled ? t('Operation canceled') : backendText(message)
  session.review = session.plan = session.sources = session.confirmation = session.result = session.packages = undefined
}

function releaseBatch(session: ModPackage, focus: string) {
  session.batch = session.progress = undefined
  session.canceling = false
  state.modsBusy = false
  state.runtimeAuto?.settled()
  if (state.tab === 'Mods') redraw(focus)
  else views.updateChrome()
}

function startTransfer(session: ModPackage) {
  const batch = Date.now()
  const onProgress = new Channel<ModProgress>(progress => {
    if (session !== current || session.batch !== batch || progress.batch !== batch || session.canceling) return
    session.progress = progress
    const host = el('mod-pkg-progress')
    if (host) host.innerHTML = progressContent(session)
  })
  session.batch = batch
  session.error = session.result = undefined
  state.modsBusy = true
  redraw('mod-pkg-cancel')
  return { batch, onProgress }
}

async function downloadPackages(session: ModPackage) {
  if (session.checking || !session.remoteIndex || !session.trusted || !session.packages?.downloadBytes) return
  const approvedDownloads = session.packages.packages.filter(p => !p.cached).map(p => p.sha256)
  const { batch, onProgress } = startTransfer(session)
  try {
    await invoke('download_vickimod_packages', { ...packageSelections(session), approvedDownloads, batch, onProgress })
    if (session.canceling) {
      invalidate(session, 'Mod dependency transfer canceled.')
      return
    }
  } catch (error) {
    invalidate(session, error)
    return
  } finally {
    releaseBatch(session, session.error ? 'mod-pkg-retry' : 'mod-pkg-title')
  }
  // Reopen both signatures and recompute the cache inventory. A new miss
  // requires a fresh download approval, even after a successful transfer.
  if (session !== current) return
  session.review = undefined
  await review(session)
}

async function prepare(session: ModPackage) {
  if (session.checking || !session.plan?.downloads.length || !session.sources || !session.review) return
  const { localFiles, approvedDownloads, missing } = session.transfer()
  if (missing) return
  const { batch, onProgress } = startTransfer(session)
  try {
    session.result = await invoke<ModSummary>('prepare_mod_dependencies', {
      ...packageArgs(session), localFiles, approvedDownloads, batch, onProgress,
    })
    session.sources.cached = session.plan.downloads.map(d => d.sha256)
    session.local.clear()
  } catch (error) {
    invalidate(session, error)
  } finally {
    releaseBatch(session, !session.result ? 'mod-pkg-retry' : session.trusted ? 'mod-pkg-preview' : 'mod-pkg-back')
  }
}

function packageArgs(session: ModPackage) {
  const { manifestPath, packagePath } = session
  return { manifestPath, packagePath, manifest: session.review!.manifest, selections: [...session.selections] }
}

// Only the two installation commands can access a user-selected catalog.
function installArgs(session: ModPackage) {
  const { catalogPath } = session
  return { ...packageArgs(session), ...(catalogPath ? { catalogPath } : {}) }
}

async function previewInstall(session: ModPackage) {
  if (!session.ready) return
  const id = ++revision
  statusRequest = id
  session.checking = true
  session.error = undefined
  redraw()
  try {
    const preview = await invoke<InstallPreview>('preview_mod_install', installArgs(session))
    if (session !== current || id !== revision) return
    const index = session.review!.indexSha256
    if (session.remoteIndex && (preview.previousVersion !== (session.update?.installedVersion ?? null) ||
      preview.receiptSha256 !== (session.managed?.receiptSha256 ?? null))) {
      return installationChanged()
    }
    if (index ? preview.trust !== 'signed' || preview.packageSha256 !== index
      : preview.trust !== 'pinned' && preview.trust !== 'signed') {
      throw new Error(t('Only approved VIckiMOD packages can be installed.'))
    }
    const plan = session.plan!
    const reused = plan.reusedAssets ?? []
    const actual = preview.reusedAssets ?? []
    const logos = plan.manifest.components.find(c => c.id === 'vehicles')?.features.find(f => f.id === 'real-car-logos')
    const importer = logos?.prepare.find(step => step.type === 'package-tool')
    const toolMatches = logos && !reused.includes('vehicles/real-car-logos')
      ? preview.gameDir && preview.tool && importer?.path && importer.sha256 && importer.platform === plan.platform &&
        importer.path === preview.tool.path && importer.sha256 === preview.tool.sha256
      : !preview.tool
    if (!toolMatches || reused.length !== actual.length || reused.some(key => !actual.includes(key)) ||
      (session.catalogPath && reused.includes('interiors/catalog'))) {
      throw new Error(t('The required tools or files changed. Review your selection again.'))
    }
    const expected = plan.manifest.components.some(c => c.id === 'interiors') && !reused.includes('interiors/catalog')
      ? (session.catalogPath ? 'local' : 'generate') : undefined
    const { catalog } = preview
    if (catalog?.source !== expected || (catalog?.source === 'generate' && (!catalog.path || !preview.gameDir))
      || (catalog?.source === 'local' && catalog.placements == null)) {
      throw new Error(t('Could not confirm the catalog source. Review your selection again.'))
    }
    session.confirmation = { preview, native: false, tool: false, generator: false }
  } catch (error) {
    if (session === current && id === revision) invalidate(session, error)
  } finally {
    if (statusRequest === id) statusRequest = undefined
    if (session === current && id === revision) {
      session.checking = false
      redraw(session.confirmation ? 'mod-pkg-title' : 'mod-pkg-retry')
    }
  }
}

async function install(session: ModPackage, refreshMods: () => Promise<void>) {
  const consent = session.confirmation
  if (!consent || !session.approved) return
  const batch = Date.now()
  let clock: ReturnType<typeof setInterval> | undefined
  const onProgress = new Channel<InstallProgress>(event => {
    if (session.batch !== batch || event.batch !== batch || consent.stage === 'installing') return
    if (consent.stage === event.stage) return
    clearInterval(clock)
    if (event.stage === 'scanning') {
      const start = performance.now()
      consent.scanStarted = start
      clock = setInterval(() => {
        const timer = el('mod-scan-elapsed')
        if (timer) timer.textContent = formatDuration(performance.now() - start)
      }, 1000)
    }
    consent.stage = event.stage
    redraw()
  })
  session.batch = batch
  session.error = undefined
  consent.stage = 'checking'
  state.modsBusy = true
  redraw('mod-pkg-cancel')
  try {
    consent.outcome = await invoke<InstallResult>('install_mod_package', {
      ...installArgs(session), preview: consent.preview, approveNative: consent.native,
      ...(consent.generator ? { approvedGenerator: consent.preview.catalog!.sha256 } : {}),
      approvedTool: consent.tool ? consent.preview.tool!.sha256 : null, batch, onProgress,
    })
  } catch (error) {
    invalidate(session, error)
  } finally {
    clearInterval(clock)
    releaseBatch(session, consent.outcome ? 'mod-pkg-back' : 'mod-pkg-retry')
  }
  if (consent.outcome) await refreshMods()
}

async function uninstall(session: ModPackage, refreshMods: () => Promise<void>) {
  const { managed: preview, removal } = session
  if (!preview || !removal || (!preview.selections.length && !removal.removeData)) return
  const { plugins, removeData, retained } = removal
  if (retained && !session.retainedDataPlugins.length) return
  if (plugins && (!plugins.length || !plugins.every(id => session.removablePlugins.includes(id)))) return
  if (removeData && !session.canRemoveData) return
  session.batch = Date.now()
  session.error = session.removed = undefined
  state.modsBusy = true
  redraw('mod-pkg-title')
  try {
    const args = { preview, removeData, batch: session.batch }
    session.removed = retained
      ? await invoke<RemovalResult>('remove_retained_mod_data', { preview, plugins: session.retainedDataPlugins, batch: session.batch })
      : plugins ? await invoke<RemovalResult>('remove_mod_plugins', { ...args, plugins })
      : await invoke<RemovalResult>('uninstall_mod_package', args)
  } catch (error) {
    session.error = backendText(String(error))
  } finally {
    // Never keep a removal approval across a stale receipt or a failed transaction.
    session.removal = undefined
    session.managed = undefined
    session.loading = true
    releaseBatch(session, 'mod-pkg-title')
  }
  await Promise.all([loadManaged(session), refreshMods()])
}

async function action(session: ModPackage, key: string, locked: () => boolean, refreshMods: () => Promise<void>) {
  if (key === 'cancel' && !session.batch && (session.discovering || (session.remoteIndex && session.checking))) {
    ++revision
    cancelStatus()
    session.discovering = session.checking = false
    invalidate(session, t('Operation canceled'))
    redraw(session.remoteIndex ? 'mod-pkg-retry' : 'mod-pkg-browse')
  } else if (key === 'cancel' && !session.removal && session.batch && !session.canceling && session.confirmation?.stage !== 'installing') {
    const batch = session.batch
    session.canceling = true
    redraw()
    try { await invoke('cancel_mod_dependencies', { batch }) }
    catch (error) {
      if (session.batch !== batch) return
      session.canceling = false
      session.error = backendText(String(error))
      redraw()
    }
  } else if (key === 'back' && !session.batch) {
    if (session.removal) {
      const focus = session.removal.retained ? 'mod-pkg-remove-retained'
        : session.removal.plugins ? 'mod-pkg-remove-plugins' : 'mod-pkg-uninstall'
      session.removal = undefined
      redraw(focus)
      return
    }
    if (session.confirmation && !session.confirmation.outcome) {
      session.confirmation = undefined
      redraw('mod-pkg-preview')
      return
    }
    cancelStatus()
    if (session.remoteIndex || session.discovering) {
      await openModPackage()
      return
    }
    current = undefined
    redraw('mods-install')
  } else if (!locked() && !session.loading && !session.batch && !session.discovering) {
    if (session.removal) {
      if (key === 'confirm-removal') await uninstall(session, refreshMods)
    } else if (session.confirmation) {
      if (key === 'install') await install(session, refreshMods)
    } else if (key === 'refresh' && !session.packagePath && !session.manifestPath) {
      session.error = undefined
      await loadManaged(session)
    } else if (['uninstall', 'remove-plugins', 'remove-retained'].includes(key) && session.managed && !session.packagePath && !session.manifestPath) {
      if (key === 'remove-plugins' && !session.removablePlugins.length ||
        key === 'remove-retained' && !session.retainedDataPlugins.length) return
      ++revision
      session.removal = { removeData: false }
      if (key === 'remove-plugins') session.removal.plugins = []
      if (key === 'remove-retained') session.removal.retained = true
      redraw('mod-pkg-title')
    } else if (key === 'browse') await browse(session)
    else if (key === 'packages') await downloadPackages(session)
    else if (key === 'preview') await previewInstall(session)
    else if (key === 'fetch') await prepare(session)
    else if (key === 'retry') await review(session)
    else if (['manifest', 'zip', 'catalog', 'generate'].includes(key) || key.startsWith('file-') || key.startsWith('clear-')) {
      await choose(session, key)
    }
  }
}

export function wireModPackage(locked: () => boolean, refreshMods: () => Promise<void>) {
  const container = el('mod-package')
  const session = current
  if (!container || !session) return
  // Bind removal actions to the exact selection rendered with the button.
  const removal = session.removal
  // Filtering never replans or changes a selection. Leave the native controls
  // mounted so typing, IME composition and keyboard navigation keep focus.
  const search = el<HTMLInputElement>('mod-search')
  const filter = el<HTMLSelectElement>('mod-filter')
  const updateList = () => {
    if (session !== current || !session.review || session.confirmation || locked() || session.batch) return
    session.query = search?.value ?? ''
    const value = filter?.value
    session.filter = value === 'installed' || value === 'available' || value === 'changed' ? value : 'all'
    const list = el('mod-plugin-list')
    const summary = el('mod-selection')
    if (list) list.innerHTML = components(session, false)
    if (summary) summary.innerHTML = selectionSummary(session)
  }
  if (search) search.oninput = updateList
  if (filter) filter.onchange = updateList
  container.onchange = event => {
    const input = event.target as HTMLInputElement
    if (input.disabled || session !== current || removal !== session.removal || locked() || session.batch) return
    if (removal) {
      const id = input.dataset.removePlugin
      if (id && removal.plugins && session.removablePlugins.includes(id)) {
        if (removal.plugins.includes(id) === input.checked) return
        const plugins = input.checked ? [...removal.plugins, id] : removal.plugins.filter(key => key !== id)
        session.removal = { plugins, removeData: false }
        redraw('mod-remove-' + id)
      } else if (input.dataset.removeGenerated !== undefined && session.canRemoveData) {
        session.removal = { ...removal, removeData: input.checked }
        redraw('mod-remove-generated')
      }
      return
    }
    const { packageChoice, packageConsent } = input.dataset
    const consent = session.confirmation
    if (consent && !consent.outcome && (packageConsent === 'native' ||
      (packageConsent === 'tool' && consent.preview.tool) ||
      (packageConsent === 'generator' && consent.preview.catalog?.source === 'generate'))) {
      consent[packageConsent] = input.checked
      // Keep keyboard focus and the user's scroll position in the file list.
      const button = el<HTMLButtonElement>('mod-pkg-install')
      if (button) button.disabled = !session.approved
    } else if (!consent && packageChoice) {
      session.select(packageChoice, input.checked)
      void review(session)
    }
  }
  container.onclick = event => {
    const button = (event.target as Element).closest<HTMLButtonElement>('[data-package-action]')
    const key = button?.dataset.packageAction
    if (!key || button?.disabled || session !== current || removal !== session.removal) return
    if (key === 'reset-filter' && search && !locked()) {
      search.value = ''
      if (filter) filter.value = 'all'
      updateList()
      search.focus()
      return
    }
    void action(session, key, locked, refreshMods).catch(error => {
      if (current !== session) return
      session.error = backendText(String(error))
      redraw()
    })
  }
}
