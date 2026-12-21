import { Channel, invoke } from '@tauri-apps/api/core'
import { open } from '@tauri-apps/plugin-dialog'
import { backendText } from '../backend-text'
import { t } from '../i18n'
import {
  ModPackage, progressContent, renderPackage,
  type ModPlan, type ModProgress, type ModReview, type ModSources, type ModSummary,
} from '../mod-package'
import { el } from '../render'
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
  session.error = session.result = session.plan = session.sources = undefined
  redraw()
  try {
    if (!session.review) {
      const { manifestPath, packagePath } = session
      const next = await invoke<ModReview>('review_mod_package', { manifestPath, packagePath })
      if (!valid()) return
      if (session.previousManifest !== next.manifest) {
        session.selections.clear()
        session.local.clear()
      }
      session.previousManifest = next.manifest
      session.review = next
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
  const file = key.startsWith('file-') || key.startsWith('clear-')
  const digest = key.slice(key.indexOf('-') + 1)
  const path = key.startsWith('clear-') ? '' : await open({
    multiple: false,
    filters: file ? undefined : key === 'zip'
      ? [{ name: 'ZIP', extensions: ['zip'] }]
      : [{ name: 'vodka-mod.json', extensions: ['json'] }],
  })
  if (typeof path !== 'string' || current !== session || session.batch) return
  if (file) {
    if (!session.plan?.downloads.some(source => source.sha256 === digest)) return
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
    const { manifestPath, packagePath } = session
    session.result = await invoke<ModSummary>('prepare_mod_dependencies', {
      manifestPath, packagePath, manifest: session.review.manifest,
      selections: [...session.selections], localFiles, approvedDownloads, batch, onProgress,
    })
    session.sources.cached = session.plan.downloads.map(d => d.sha256)
    session.local.clear()
  } catch (error) {
    session.error = session.canceling ? t('Operation canceled') : backendText(String(error))
    // A file may have changed or been cached since review. Retry only reviews
    // the original paths and refreshes cache status. A transfer needs a new click.
    session.review = session.plan = session.sources = undefined
  } finally {
    session.batch = session.progress = undefined
    session.canceling = false
    state.modsBusy = false
    state.runtimeAuto?.settled()
    if (state.tab === 'Mods') redraw(session.result ? 'mod-pkg-back' : 'mod-pkg-retry')
    else views.updateChrome()
  }
}

async function action(session: ModPackage, key: string, locked: () => boolean) {
  if (key === 'cancel' && session.batch && !session.canceling) {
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
    cancelStatus()
    current = undefined
    redraw('mods-install')
  } else if (!locked()) {
    if (key === 'fetch') await prepare(session)
    else if (key === 'retry') await review(session)
    else await choose(session, key)
  }
}

export function wireModPackage(locked: () => boolean) {
  const container = el('mod-package')
  const session = current
  if (!container || !session) return
  container.onchange = event => {
    const input = event.target as HTMLInputElement
    const key = input.dataset.packageChoice
    if (!key || input.disabled || session !== current || locked()) return
    session.select(key, input.checked)
    void review(session)
  }
  container.onclick = event => {
    const button = (event.target as Element).closest<HTMLButtonElement>('[data-package-action]')
    const key = button?.dataset.packageAction
    if (!key || button?.disabled || session !== current) return
    void action(session, key, locked).catch(error => {
      if (current !== session) return
      session.error = backendText(String(error))
      redraw()
    })
  }
}
