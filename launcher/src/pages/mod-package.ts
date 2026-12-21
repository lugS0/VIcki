import { Channel, invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { backendText } from '../backend-text'
import { t } from '../i18n'
import {
  ModPackage, progressContent, renderPackage,
  type InstallPreview, type InstallProgress, type InstallResult,
  type ModPlan, type ModProgress, type ModReview, type ModSources, type ModSummary,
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

export function openModPackage() {
  current = new ModPackage()
  redraw('mod-pkg-title')
}

export function renderModPackage(busy: boolean) {
  if (current) return renderPackage(current, busy)
}

async function review(session: ModPackage) {
  if (!session.manifestPath || !session.packagePath) { redraw(); return }
  const id = ++revision
  const valid = () => current === session && id === revision
  session.checking = true
  session.error = session.result = session.plan = session.sources = session.confirmation = undefined
  redraw()
  try {
    if (!session.review) {
      const { manifestPath, packagePath } = session
      const next = await invoke<ModReview>('review_mod_package', { manifestPath, packagePath })
      if (!valid()) return
      if (session.previousManifest !== next.manifest) {
        session.selections.clear()
        session.local.clear()
        session.catalogPath = ''
      }
      session.previousManifest = next.manifest
      session.review = next
      if (!session.trusted && session.catalogPath) session.setCatalog('')
    }
    if (!session.selections.size) { cancelStatus(); return }
    const args = { manifest: session.review.manifest, selections: [...session.selections] }
    const plan = await invoke<ModPlan>('plan_mod_install', args)
    if (!valid()) return
    let sources: ModSources = { cached: [], manual: [] }
    if (plan.downloads.length) {
      statusRequest = id
      sources = await invoke<ModSources>('mod_dependency_status', args)
    } else cancelStatus()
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
    session.checking = false
    redraw()
  }
  const id = revision
  const file = key.startsWith('file-') || key.startsWith('clear-')
  const digest = key.slice(key.indexOf('-') + 1)
  const path = key.startsWith('clear-') || key === 'generate' ? '' : await open({
    multiple: false,
    filters: file ? undefined : key === 'zip'
      ? [{ name: 'ZIP', extensions: ['zip'] }]
      : [{ name: catalog ? 'interiors_catalog.json' : 'vodka-mod.json', extensions: ['json'] }],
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
  session.review = session.plan = session.sources = session.confirmation = session.result = undefined
}

function releaseBatch(session: ModPackage, focus: string) {
  session.batch = session.progress = undefined
  session.canceling = false
  state.modsBusy = false
  state.runtimeAuto?.settled()
  if (state.tab === 'Mods') redraw(focus)
  else views.updateChrome()
}

async function prepare(session: ModPackage) {
  if (session.checking || !session.plan?.downloads.length || !session.sources || !session.review) return
  const { localFiles, approvedDownloads, missing } = session.transfer()
  if (missing) return
  const batch = Date.now()
  const onProgress = new Channel<ModProgress>(progress => {
    if (session.batch !== batch || progress.batch !== batch || session.canceling) return
    session.progress = progress
    const host = el('mod-pkg-progress')
    if (host) host.innerHTML = progressContent(session)
  })
  session.batch = batch
  session.error = session.result = undefined
  state.modsBusy = true
  redraw('mod-pkg-cancel')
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
  session.checking = true
  session.error = undefined
  redraw()
  try {
    const preview = await invoke<InstallPreview>('preview_mod_install', installArgs(session))
    if (session !== current || id !== revision) return
    if (preview.trust !== 'pinned' && preview.trust !== 'signed') {
      throw new Error(t('Only approved Six Mods packages can be installed.'))
    }
    const expected = session.plan!.manifest.components.some(c => c.id === 'interiors')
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

async function action(session: ModPackage, key: string, locked: () => boolean, refreshMods: () => Promise<void>) {
  if (key === 'cancel' && session.batch && !session.canceling && session.confirmation?.stage !== 'installing') {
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
    if (session.confirmation && !session.confirmation.outcome) {
      session.confirmation = undefined
      redraw('mod-pkg-preview')
      return
    }
    cancelStatus()
    current = undefined
    redraw('mods-install')
  } else if (!locked()) {
    if (session.confirmation) {
      if (key === 'install') await install(session, refreshMods)
    } else if (key === 'preview') await previewInstall(session)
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
  container.onchange = event => {
    const input = event.target as HTMLInputElement
    if (input.disabled || session !== current || locked()) return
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
    if (!key || button?.disabled || session !== current) return
    void action(session, key, locked, refreshMods).catch(error => {
      if (current !== session) return
      session.error = backendText(String(error))
      redraw()
    })
  }
}
