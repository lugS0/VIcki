import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { registerHooks } from 'node:module'
import test from 'node:test'
import { setImmediate as tick } from 'node:timers/promises'

registerHooks({
  resolve(specifier, context, next) {
    if (specifier === '@tauri-apps/api/core' || specifier === '@tauri-apps/plugin-dialog') {
      return { url: 'data:text/javascript,' + encodeURIComponent(`
        export const invoke = (name, args) => globalThis.backend(name, args)
        export const open = options => globalThis.picker(options)
        export class Channel { constructor(fn) { this.onmessage = fn } }
      `), shortCircuit: true }
    }
    return next(specifier.startsWith('.') && !specifier.endsWith('.ts') ? specifier + '.ts' : specifier, context)
  },
})
const { ModPackage, renderPackage, progressContent } = await import('../src/mod-package.ts')
const { openModPackage, renderModPackage, wireModPackage } = await import('../src/pages/mod-package.ts')
const { state } = await import('../src/state.ts')
const { connectViews } = await import('../src/views.ts')
const { LAUNCHER_LANGUAGES, setLanguage, t } = await import('../src/i18n.ts')

const manifest = readFileSync(new URL('../../docs/examples/vickimod-vehicles/vicki-mod.json', import.meta.url), 'utf8')
const catalog = JSON.parse(manifest)
Object.assign(catalog.components[0], { requires: [], features: [] })
const feature = catalog.components[1].features[0]
const plan = { platform: 'windows-x86_64', manifest: catalog, downloads: feature.inputs, estimatedOutputBytes: feature.estimatedOutputBytes }
const [logos, names] = feature.inputs
const vehicles = 'vehicles/real-car-logos'
const all = vehicles + '/names'

function session() {
  const pkg = new ModPackage()
  pkg.select(all, true)
  pkg.plan = structuredClone(plan)
  pkg.review = { manifest, catalog: pkg.plan.manifest, trust: 'unverified' }
  pkg.sources = { cached: [], manual: [] }
  return pkg
}

test('selection preserves explicit parents and removes descendants on opt out', () => {
  const pkg = session()
  assert.deepEqual([...pkg.selections], ['vehicles', vehicles, all])
  pkg.select(vehicles, false)
  assert.deepEqual([...pkg.selections], ['vehicles'])
  pkg.select(all, true)
  pkg.select('vehicles', false)
  assert.equal(pkg.selections.size, 0)
})

test('approve only selected uncached downloads and require a file for unsupported origins', () => {
  const pkg = session()
  assert.deepEqual(pkg.transfer(), {
    localFiles: {}, approvedDownloads: [logos.sha256, names.sha256], bytes: 318855680, missing: false,
  })
  pkg.sources = { cached: [logos.sha256], manual: [names.sha256] }
  assert.match(renderPackage(pkg, false), /id="mod-pkg-fetch"[^>]+disabled/)
  assert.deepEqual(pkg.transfer(), { localFiles: {}, approvedDownloads: [], bytes: 0, missing: true })
  pkg.local.set(names.sha256, 'names.md')
  pkg.local.set('unused', 'other.bin')
  assert.deepEqual(pkg.transfer(), {
    localFiles: { [names.sha256]: 'names.md' }, approvedDownloads: [], bytes: 0, missing: false,
  })
  assert.match(renderPackage(pkg, false), /Verify files/)
  pkg.plan.downloads = [logos]
  assert.deepEqual(pkg.transfer().localFiles, {})
})

test('the review escapes untrusted text, lists the actual sources and translates all actions', async () => {
  const pkg = session()
  const components = pkg.review.catalog.components
  components[1].name = '<script>unsafe & name</script>'
  pkg.plan.downloads[0].url = 'https://site.example/ZIP?1&2'
  pkg.local.set(names.sha256, 'dir/<svg onload="x">.txt')
  pkg.error = '<iframe>'
  globalThis.document = { documentElement: {} }
  for (const [lang] of LAUNCHER_LANGUAGES.slice(1)) {
    await setLanguage(lang, null)
    const view = renderPackage(pkg, false)
    assert.ok(view.includes(t('Download and verify')), lang)
    assert.ok(view.includes(t('Publisher unverified. Only use files you trust.')), lang)
    assert.match(view, /data-package-choice="core"[^>]*checked disabled/)
    assert.match(view, /data-package-choice="vehicles\/real-car-logos\/names"[^>]*checked/)
    assert.ok(view.includes(names.url))
    assert.ok(view.includes(logos.sha256))
    assert.match(view, /tools\/vickimod-logos\.exe/)
    assert.match(view, /windows-x86_64/)
    assert.doesNotMatch(view, /linux-x86_64/)
    assert.match(view, /https:\/\/site\.example\/ZIP\?1&amp;2/)
    assert.doesNotMatch(view, /<script>|<iframe>|<svg onload|href=/)
    assert.match(renderPackage(pkg, true), /id="mod-pkg-fetch"[^>]+disabled/)
  }
  await setLanguage('en', null)
  pkg.progress = { stage: 'import', sha256: names.sha256, bytes: 10, total: 20, index: 2, count: 2 }
  assert.match(progressContent(pkg), /<progress[^>]*value="10" max="20"/)
  assert.doesNotMatch(progressContent(pkg), /<svg onload/)
})

test('IPC review does not transfer on selection, ignores stale status and supports cancel and retry', async () => {
  let pane
  let html = ''
  let stale
  let transfer
  let manifestOnDisk = manifest
  let cached = []
  const progress = {}
  const calls = []
  globalThis.document = {
    getElementById: id => id === 'mod-package' ? pane : id === 'mod-pkg-progress' ? progress : null,
  }
  state.tab = 'Mods'
  connectViews({ renderPane() {
    pane = {}
    html = renderModPackage(state.modsBusy)
    wireModPackage(() => state.modsBusy, async () => assert.fail('Unexpected mod refresh'))
  } })
  const paths = ['package.zip', 'different/folder/vicki-mod.json', 'downloads/names.md']
  globalThis.picker = () => paths.shift()
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return null
    calls.push({ name, args })
    switch (name) {
      case 'review_mod_package':
        return { manifest: manifestOnDisk, catalog }
      case 'plan_mod_install':
        return plan
      case 'mod_dependency_status':
        if (!stale) return new Promise(resolve => { stale = resolve })
        return { cached, manual: [] }
      case 'cancel_mod_review':
        return Promise.resolve()
      case 'prepare_mod_dependencies':
        return new Promise((resolve, reject) => { transfer = { args, resolve, reject } })
      case 'cancel_mod_dependencies':
        transfer.reject('Mod dependency transfer canceled.')
        return
      default:
        assert.fail('Unexpected command ' + name)
    }
  }
  const click = async key => {
    pane.onclick({ target: { closest: () => ({ dataset: { packageAction: key } }) } })
    await tick()
  }
  const check = async (key, checked = true) => {
    pane.onchange({ target: { dataset: { packageChoice: key }, checked } })
    await tick()
  }

  await openModPackage()
  await click('zip')
  assert.equal(calls.length, 0)
  await click('manifest')
  assert.deepEqual(calls[0], {
    name: 'review_mod_package', args: { packagePath: 'package.zip', manifestPath: 'different/folder/vicki-mod.json' },
  })
  await check(vehicles)
  await check(all)
  stale({ cached: [], manual: [logos.sha256] })
  await tick()
  await click('file-' + names.sha256)
  assert.match(html, /Download and verify/)
  assert.doesNotMatch(html, /Local file required/)
  assert.ok(!transfer)
  await click('fetch')
  const { args } = transfer
  assert.deepEqual(args.approvedDownloads, [logos.sha256])
  assert.deepEqual(args.localFiles, { [names.sha256]: 'downloads/names.md' })
  assert.deepEqual(args.selections, ['vehicles', vehicles, all])
  assert.equal(args.manifest, manifest)
  assert.equal(state.modsBusy, true)
  args.onProgress.onmessage({ batch: args.batch, sha256: logos.sha256, stage: 'download', index: 1, count: 2, bytes: 6, total: 12 })
  assert.match(progress.innerHTML, /Downloading/)
  await click('cancel')
  assert.equal(calls.find(c => c.name === 'cancel_mod_dependencies').args.batch, args.batch)
  assert.equal(state.modsBusy, false)
  assert.match(html, /Operation canceled/)
  assert.doesNotMatch(html, /mod-pkg-fetch/)
  cached = [logos.sha256]
  await click('retry')
  assert.deepEqual(calls.slice(-3).map(c => c.name), ['review_mod_package', 'plan_mod_install', 'mod_dependency_status'])
  assert.match(html, /Cached/)
  assert.match(html, /Verify files/)
  await click('fetch')
  assert.deepEqual(transfer.args.approvedDownloads, [])
  assert.deepEqual(transfer.args.localFiles, { [names.sha256]: 'downloads/names.md' })
  cached = []
  transfer.reject('Cache missing')
  await tick()
  await click('retry')
  assert.match(html, /Download and verify/)
  assert.equal(calls.at(-1).name, 'mod_dependency_status')
  await click('fetch')
  transfer.reject('Manifest changed')
  manifestOnDisk += '\n'
  await tick()
  await click('retry')
  assert.equal(calls.at(-1).name, 'review_mod_package')
  assert.doesNotMatch(html, /mod-pkg-fetch|checked|downloads\/names.md/)
  await check(all)
  await click('fetch')
  assert.equal(transfer.args.manifest, manifestOnDisk)
  assert.deepEqual(transfer.args.localFiles, {})
  assert.deepEqual(transfer.args.approvedDownloads, [logos.sha256, names.sha256])
  transfer.resolve({ verified: 2, imported: 0, downloaded: 2, reused: 0 })
  await tick()
  assert.match(html, /Files cached. No mods were activated./)
  assert.equal(state.modsBusy, false)
  stale = undefined
  await check(all)
  await check('vehicles', false)
  assert.equal(calls.at(-1).name, 'cancel_mod_review')
  stale({ cached: [], manual: [] })
  await tick()
  assert.doesNotMatch(html, /mod-pkg-fetch/)
  stale = undefined
  await check(all)
  await click('back')
  assert.equal(calls.at(-1).name, 'cancel_mod_review')
  stale({ cached: [], manual: [] })
  await tick()
  assert.equal(html, undefined)
})

const [{ path, sha256 }] = feature.prepare
const preview = {
  trust: 'pinned', runtime: 'C:/Games/<example>', gameDir: 'D:/My & your game',
  paths: ['mods/vickimod_core.dll', 'mods/vickimod_vehicles.asi', 'mods/vickimod/vehicle-assets/'],
  packageSha256: catalog.package.sha256, inputs: [logos.sha256, names.sha256], tool: { path, sha256 },
}

test('only approved VIckiMOD selections with all inputs ready can advance to installation', () => {
  const pkg = session()
  pkg.sources.cached = preview.inputs
  assert.doesNotMatch(renderPackage(pkg, false), /mod-pkg-preview|package-mark/)
  pkg.review.trust = 'signed'
  assert.match(renderPackage(pkg, false), /package-mark">VIckiMOD<\/bdi> ·/)
  assert.match(renderPackage(pkg, false), /Signed by lugS0/)
  assert.match(renderPackage(pkg, false), /mod-pkg-preview/)
  assert.match(renderPackage(pkg, false), /Verify files/)
  pkg.local.set(names.sha256, 'other.md')
  assert.doesNotMatch(renderPackage(pkg, false), /mod-pkg-preview/)
  pkg.local.clear()
  pkg.sources.cached = [logos.sha256]
  assert.equal(pkg.ready, false)
  pkg.plan.downloads = []
  assert.equal(pkg.ready, true)
  pkg.plan.manifest.components[1].id = 'unsupported'
  assert.equal(pkg.ready, false)
})

test('review localizes the approvals, escapes paths and identifies the exact tool', async () => {
  const pkg = session()
  pkg.review.trust = 'pinned'
  pkg.confirmation = { preview, native: false, tool: false }
  globalThis.document = { documentElement: {} }
  for (const [lang] of LAUNCHER_LANGUAGES) {
    await setLanguage(lang, null)
    const html = renderPackage(pkg, false)
    assert.ok(html.includes(t('Review installation')), lang)
    assert.ok(html.includes(t('Run {0} offline with my full user permissions.', 'vickimod-logos.exe')), lang)
    assert.ok(html.includes(sha256))
    assert.match(html, /C:\/Games\/&lt;example&gt;/)
    assert.match(html, /My &amp; your game/)
    for (const path of preview.paths) assert.ok(html.includes(path))
    assert.doesNotMatch(html, /<example>|mod-pkg-fetch/)
  }
  await setLanguage('en', null)
})

function mountInstaller(render, refreshMods) {
  let pane
  const installButton = {}
  globalThis.document = { getElementById: id => id === 'mod-package' ? pane : id === 'mod-pkg-install' ? installButton : null }
  state.tab = 'Mods'
  connectViews({ renderPane() {
    pane = {}
    render(renderModPackage(state.modsBusy))
    wireModPackage(() => state.modsBusy, refreshMods)
  } })
  const click = async packageAction => {
    pane.onclick({ target: { closest: () => ({ dataset: { packageAction } }) } })
    await tick()
  }
  const change = async (dataset, checked = true) => {
    pane.onchange({ target: { dataset, checked } })
    await tick()
  }
  const grant = packageConsent => change({ packageConsent })
  const select = (packageChoice, value) => change({ packageChoice }, value)
  return { click, select, grant, installButton, change }
}

test('IPC binds two independent approvals to one preview, retries from scratch and refreshes only on success', async () => {
  let html, install, stale
  let cancellation = 'Mod installation canceled.'
  let refreshes = 0
  let withTool = true
  const calls = []
  const paths = { manifestPath: 'p/vicki-mod.json', packagePath: 'p/vickimod.zip' }
  const files = [paths.manifestPath, paths.packagePath]
  const noTool = { ...preview, gameDir: null, tool: null, inputs: [], paths: preview.paths.slice(0, 2) }
  const { click, select, grant, installButton } = mountInstaller(view => { html = view }, async () => { refreshes++ })
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    calls.push(name)
    switch (name) {
      case 'managed_mod_status': return null
      case 'cancel_mod_review': return Promise.resolve()
      case 'review_mod_package': return { manifest, catalog, trust: 'pinned' }
      case 'plan_mod_install': {
        withTool = args.selections.includes(vehicles)
        if (withTool) return plan
        const simple = structuredClone(plan)
        simple.manifest.components[1].features = []
        simple.downloads = []
        return simple
      }
      case 'mod_dependency_status': return { cached: preview.inputs, manual: [] }
      case 'preview_mod_install':
        assert.deepEqual(args, { ...paths, manifest, selections: withTool ? ['vehicles', vehicles, all] : ['vehicles'] })
        if (!stale) return new Promise(resolve => { stale = resolve })
        return withTool ? preview : noTool
      case 'install_mod_package':
        return new Promise((resolve, reject) => { install = { args, resolve, reject } })
      case 'cancel_mod_dependencies':
        assert.equal(args.batch, install.args.batch)
        install.reject(cancellation)
        return
      default: assert.fail('Unexpected IPC ' + name)
    }
  }
  await openModPackage()
  await click('manifest')
  await click('zip')
  await select(all)
  assert.equal(calls.at(-1), 'mod_dependency_status')
  await click('preview')
  await select(vehicles, false)
  assert.ok(calls.includes('cancel_mod_review'))
  stale(preview)
  await tick()
  assert.doesNotMatch(html, /mod-consent/)
  await select(all)
  await click('preview')
  assert.match(html, /mod-pkg-install"[^>]+disabled/)
  await grant('tool')
  await click('install')
  assert.equal(install, undefined)
  await click('back')
  await click('preview')
  assert.doesNotMatch(html, /checked/)
  await grant('native')
  assert.equal(installButton.disabled, true)
  await click('install')
  assert.equal(install, undefined)
  await grant('tool')
  assert.equal(install, undefined)
  assert.equal(installButton.disabled, false)
  await click('install')
  const { batch, onProgress, ...args } = install.args
  assert.deepEqual(args, {
    ...paths, manifest, selections: ['vehicles', vehicles, all], preview,
    approveNative: true, approvedTool: sha256,
  })
  assert.equal(state.modsBusy, true)
  onProgress.onmessage({ batch, stage: 'preparing' })
  assert.match(html, /Preparing…/)
  onProgress.onmessage({ batch: batch + 1, stage: 'installing' })
  assert.match(html, /mod-pkg-cancel/)
  await click('cancel')
  assert.match(html, /Operation canceled/)
  assert.equal(refreshes, 0)
  await click('retry')
  await click('preview')
  await grant('native')
  await grant('tool')
  await click('install')
  cancellation = 'Mod installation canceled. Rollback was incomplete. Check .mod-recovery-test.'
  await click('cancel')
  assert.match(html, /Rollback was incomplete.*\.mod-recovery-test/)
  assert.doesNotMatch(html, /Operation canceled/)
  assert.equal(refreshes, 0)
  await click('retry')
  assert.equal(calls.at(-1), 'mod_dependency_status')
  await click('preview')
  assert.doesNotMatch(html, /checked/)
  await click('back')
  await select(vehicles, false)
  await click('preview')
  assert.doesNotMatch(html, /mod-consent-tool|checked/)
  await grant('native')
  await click('install')
  assert.equal(install.args.approvedTool, null)
  assert.deepEqual(install.args.preview, noTool)
  install.args.onProgress.onmessage({ batch: install.args.batch, stage: 'installing' })
  assert.doesNotMatch(html, /mod-pkg-cancel/)
  await click('cancel')
  assert.equal(calls.at(-1), 'install_mod_package')
  install.resolve({ installed: 1, reused: 1 })
  await tick()
  assert.equal(state.modsBusy, false)
  assert.equal(refreshes, 1)
  assert.match(html, /New 1 · Reused 1/)
  assert.doesNotMatch(html, /mod-pkg-install|mod-consent/)
  await click('back')
  assert.equal(html, undefined)
})

const combinedManifest = readFileSync(new URL('../../docs/examples/vickimod/vicki-mod.json', import.meta.url), 'utf8')
const combined = JSON.parse(combinedManifest)
Object.assign(combined.components.find(c => c.id === 'core'), { requires: [], features: [] })
const interiors = combined.components.find(c => c.id === 'interiors')
const generator = interiors.features[0]
const script = generator.prepare[0]
const existing = 'interiors/catalog/existing'
const generated = {
  source: 'generate', path: script.path, sha256: script.sha256, placements: null,
}
const reused = {
  source: 'local', path: 'home/<mods>/interiors_catalog.json', sha256: 'a'.repeat(64), placements: 312,
}

test('the Interiors review follows host-specific inputs and localizes both catalog sources', async () => {
  const pkg = new ModPackage()
  pkg.review = { manifest: combinedManifest, catalog: combined, trust: 'pinned' }
  pkg.select('interiors', true)
  pkg.plan = {
    manifest: { ...combined, components: [interiors] },
    platform: 'linux-x86_64', downloads: generator.inputs,
    estimatedOutputBytes: generator.estimatedOutputBytes,
  }
  pkg.sources = { cached: [], manual: [] }
  globalThis.document = { documentElement: {} }
  for (const [lang] of LAUNCHER_LANGUAGES) {
    await setLanguage(lang, null)
    const picker = renderPackage(pkg, false)
    assert.ok(picker.includes(t('Reuse interiors_catalog.json')), lang)
    assert.ok(picker.includes(t('Matches the reviewed VIckiMOD package')), lang)
    assert.deepEqual(generator.inputs, [])
    assert.ok(!picker.includes(script.path))
    assert.ok(picker.includes(script.linuxPath))
    assert.match(picker, /data-package-choice="interiors\/catalog"[^>]*checked disabled/)
    pkg.confirmation = { preview: { ...preview, catalog: { ...generated, path: script.linuxPath, sha256: script.linuxSha256 } } }
    const scan = renderPackage(pkg, false)
    assert.ok(scan.includes(t('Run {0} offline with my full user permissions.', 'vickimod-catalog')), lang)
    assert.doesNotMatch(scan, /vickimod-catalog\.exe|Mandy|python/i)
    assert.ok(scan.includes(script.linuxSha256))
    pkg.confirmation.stage = 'scanning'
    assert.ok(renderPackage(pkg, true).includes(t('Scanning game files…')), lang)
    pkg.confirmation = { preview: { ...preview, catalog: reused, tool: null, gameDir: null } }
    const local = renderPackage(pkg, false)
    assert.ok(local.includes(t('Interior placements · {0}', reused.placements)), lang)
    assert.ok(local.includes(reused.sha256))
    assert.match(local, /home\/&lt;mods&gt;\/interiors_catalog.json/)
    assert.doesNotMatch(local, /mod-consent-generator|mod-consent-tool|vickimod-catalog/)
    pkg.confirmation = undefined
  }
  await setLanguage('en', null)
  pkg.setCatalog(reused.path)
  pkg.confirmation = { preview: { ...preview, catalog: reused }, native: true }
  pkg.select('interiors', false)
  assert.equal(pkg.catalogPath, '')
  assert.equal(pkg.confirmation, undefined)
  assert.equal(pkg.selections.size, 0)
})

test('catalog choices replan, stale pickers cannot restore a deselected path and only local installation receives it', async () => {
  let html
  const { click, select, grant } = mountInstaller(view => { html = view }, async () => {})
  const late = Promise.withResolvers()
  const previousPreview = Promise.withResolvers()
  const replacement = Promise.withResolvers()
  const files = ['vicki-mod.json', 'vickimod.zip', late.promise, 'first.json', reused.path, reused.path, replacement.promise]
  const calls = []
  const approval = { ...preview, catalog: reused, inputs: [], tool: null, gameDir: null }
  let firstPreview = true
  let mismatched = true
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return null
    if (name === 'cancel_mod_review') return Promise.resolve()
    calls.push({ name, args })
    switch (name) {
      case 'review_mod_package': return { manifest: combinedManifest, catalog: combined, trust: 'signed' }
      case 'plan_mod_install': {
        const component = structuredClone(interiors)
        if (args.selections.includes(existing)) Object.assign(component.features[0], { inputs: [], prepare: [] })
        return { manifest: { components: [component] }, downloads: component.features[0].inputs, estimatedOutputBytes: 10000000 }
      }
      case 'mod_dependency_status': return { cached: [], manual: [] }
      case 'preview_mod_install':
        if (firstPreview) {
          firstPreview = false
          return previousPreview.promise
        }
        return mismatched ? { ...approval, catalog: generated } : approval
      case 'install_mod_package': return { installed: 3, reused: 0 }
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('manifest')
  await click('zip')
  await select('interiors')
  assert.ok(html.includes(script.path))
  assert.doesNotMatch(html, /mod-pkg-fetch/)
  await click('catalog')
  await select('interiors', false)
  await select('interiors')
  late.resolve('stale.json')
  await tick()
  assert.doesNotMatch(html, /stale.json/)
  await click('catalog')
  assert.deepEqual(calls.at(-1).args.selections, ['interiors', 'interiors/catalog', existing])
  assert.match(html, /first.json/)
  await click('catalog')
  assert.doesNotMatch(html, /first.json|vickimod-catalog|mod-pkg-fetch/)
  await click('generate')
  assert.ok(!calls.at(-1).args.selections.includes(existing))
  assert.match(html, /vickimod-catalog/)
  await click('catalog')
  await click('preview')
  await click('catalog')
  previousPreview.resolve(approval)
  await tick()
  assert.doesNotMatch(html, /mod-consent/)
  replacement.resolve(reused.path)
  await tick()
  await click('preview')
  assert.match(html, /Could not confirm the catalog source/)
  assert.doesNotMatch(html, /mod-consent/)
  mismatched = false
  await click('retry')
  await click('preview')
  assert.match(html, /Interior placements · 312/)
  assert.doesNotMatch(html, /mod-consent-generator|mod-consent-tool/)
  await grant('native')
  await click('install')
  const last = calls.at(-1)
  assert.equal(last.name, 'install_mod_package')
  assert.deepEqual(last.args.preview, approval)
  assert.equal(last.args.approvedTool, null)
  assert.ok(!('approvedGenerator' in last.args))
  for (const { name, args } of calls) {
    if (name === 'preview_mod_install' || name === 'install_mod_package') assert.equal(args.catalogPath, reused.path)
    else assert.ok(!('catalogPath' in args))
  }
  await click('back')
})

async function mixedInstall(platform) {
  let html, install
  const { click, select, grant, installButton } = mountInstaller(view => { html = view }, async () => {})
  const files = ['vicki-mod.json', 'vickimod.zip']
  const downloads = [...generator.inputs, logos, names]
  const resolved = structuredClone(combined)
  const importer = resolved.components.find(c => c.id === 'vehicles').features[0].prepare[0]
  const linux = platform === 'linux-x86_64'
  const tool = linux ? { path: importer.linuxPath, sha256: importer.linuxSha256 }
    : { path: importer.path, sha256: importer.sha256 }
  Object.assign(importer, tool, { platform })
  delete importer.linuxPath
  delete importer.linuxSha256
  const catalog = linux ? { ...generated, path: script.linuxPath, sha256: script.linuxSha256 } : generated
  const approval = { ...preview, tool, catalog, inputs: downloads.map(d => d.sha256) }
  const result = Promise.withResolvers()
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return null
    assert.ok(!('catalogPath' in args))
    switch (name) {
      case 'review_mod_package': return { manifest: combinedManifest, catalog: combined, trust: 'pinned' }
      case 'plan_mod_install': return { manifest: resolved, platform, downloads, estimatedOutputBytes: 11000000 }
      case 'mod_dependency_status': return { cached: approval.inputs, manual: [] }
      case 'preview_mod_install': return approval
      case 'install_mod_package':
        install = args
        return result.promise
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('manifest')
  await click('zip')
  assert.match(html, /windows-x86_64 \/ linux-x86_64/)
  await select(all)
  await select('interiors')
  assert.ok(html.includes(platform))
  assert.ok(html.includes(tool.path))
  assert.doesNotMatch(html, linux ? /windows-x86_64|vickimod-logos\.exe/ : /linux-x86_64/)
  for (const mismatch of ['path', 'sha256', 'platform']) {
    approval.tool = { ...tool }
    if (mismatch === 'path') approval.tool.path += '.other'
    if (mismatch === 'sha256') approval.tool.sha256 = 'f'.repeat(64)
    if (mismatch === 'platform') importer.platform = linux ? 'windows-x86_64' : 'linux-x86_64'
    await click('preview')
    assert.match(html, /Review your selection again/)
    assert.doesNotMatch(html, /mod-consent|mod-pkg-install/)
    importer.platform = platform
    await click('retry')
  }
  approval.tool = tool
  await click('preview')
  assert.ok(html.includes(t('Run {0} offline with my full user permissions.', linux ? 'vickimod-logos' : 'vickimod-logos.exe')))
  assert.ok(html.includes(tool.sha256))
  if (linux) assert.doesNotMatch(html, /vickimod-logos\.exe|vickimod-catalog\.exe/)
  await grant('native')
  await grant('tool')
  assert.equal(installButton.disabled, true)
  await click('install')
  assert.equal(install, undefined)
  await grant('generator')
  await click('back')
  await click('preview')
  assert.doesNotMatch(html, /checked/)
  await grant('native')
  await grant('generator')
  assert.equal(installButton.disabled, true)
  await grant('tool')
  assert.equal(installButton.disabled, false)
  await click('install')
  assert.deepEqual(install.selections, ['vehicles', vehicles, all, 'interiors'])
  assert.equal(install.approvedGenerator, catalog.sha256)
  assert.equal(install.approvedTool, tool.sha256)
  assert.equal(install.approveNative, true)
  install.onProgress.onmessage({ batch: install.batch, stage: 'scanning' })
  assert.match(html, /Scanning game files…/)
  assert.match(html, /Elapsed · .*role="timer">00:00/)
  assert.match(html, /mod-pkg-cancel/)
  install.onProgress.onmessage({ batch: install.batch, stage: 'validating' })
  assert.doesNotMatch(html, /mod-scan-elapsed/)
  result.resolve({ installed: 5, reused: 2 })
  await tick()
  assert.match(html, /New 5 · Reused 2/)
  await click('back')
}

for (const platform of ['windows-x86_64', 'linux-x86_64']) {
  test(`mixed installation binds separate native, generator and importer permissions on ${platform}`, () => mixedInstall(platform))
}

const managed = {
  version: '0.0.9', runtime: 'C:/<runtime>', receiptSha256: '3'.repeat(64),
  owned: 13, generated: 1, generatedPlugins: ['interiors'], sharedCore: true,
  selections: ['core', 'interiors', 'interiors/catalog', 'vehicles', vehicles, all],
  missing: ['mods/vickimod_interiors.asi'], disabled: ['mods/vickimod_vehicles.asi.off'], modified: [],
}
const reusedAssets = ['interiors/catalog', vehicles]
const managedManifest = structuredClone(combined)
for (const c of managedManifest.components) {
  for (const f of c.features) Object.assign(f, { inputs: [], prepare: [] })
}
const managedPlan = { platform: 'linux-x86_64', manifest: managedManifest, downloads: [], estimatedOutputBytes: 0, reusedAssets }
const managedPreview = {
  ...preview, tool: null, catalog: null, gameDir: null, inputs: [], reusedAssets,
  stateSha256: 'a'.repeat(64),
  previousVersion: managed.version, repaired: managed.missing, replaced: ['mods/vickimod_core.dll'], disabled: managed.disabled,
}

const indexSha256 = 'd'.repeat(64)
const gps = { id: 'gps', name: 'VIckiMOD GPS', requires: ['core'], features: [] }
const split = { ...combined, components: [...combined.components, gps] }
const splitReview = { manifest: JSON.stringify(split), catalog: split, trust: 'signed', indexSha256 }
const sameRelease = { ...managed, missing: [], packageSha256: indexSha256, version: split.version }

const remoteRelease = {
  manifestPath: 'cache/vicki-mod.json', packagePath: 'cache/vickimod-index.json', review: splitReview,
  notes: '', update: null,
}
const currentUpdate = {
  installedVersion: sameRelease.version, receiptSha256: sameRelease.receiptSha256, state: 'current',
  packages: { core: 'unchanged', interiors: 'unchanged', vehicles: 'unchanged' },
}
const coreZip = { id: 'core', file: 'vickimod-core-win64.zip', bytes: 2048, cached: true, sha256: 'b'.repeat(64) }
const gpsZip = { id: 'gps', file: 'vickimod-gps-win64.zip', bytes: 1024, cached: false, sha256: 'c'.repeat(64) }
const gpsMiss = { packages: [coreZip, gpsZip], downloadBytes: gpsZip.bytes }
const gpsHit = { packages: [coreZip, { ...gpsZip, cached: true }], downloadBytes: 0 }

test('catalog filters hide rows without losing choices, approval scope or escaped labels', () => {
  const pkg = new ModPackage()
  pkg.review = structuredClone(splitReview)
  pkg.review.catalog.components.find(c => c.id === 'gps').name = '<img onerror="x">\u202eGPS'
  pkg.managed = sameRelease
  pkg.update = { ...currentUpdate, state: 'update', packages: { ...currentUpdate.packages, vehicles: 'changed' } }
  pkg.select('gps', true)
  pkg.packages = gpsMiss
  pkg.filter = 'changed'
  let html = renderPackage(pkg, false)
  assert.match(html, /option value="changed" selected/)
  assert.match(html, /mod-choice-vehicles/)
  assert.doesNotMatch(html, /mod-choice-gps|mod-choice-interiors|mod-choice-core|<img|\p{Bidi_Control}/u)
  assert.match(html, /Selected plugins · 2/)
  assert.match(html, /Hidden by filters · <bdi>VIckiMOD Core<\/bdi> · <bdi>&lt;img onerror=&quot;x&quot;&gt;GPS/)
  assert.match(html, /ZIPs cached · 1<br>ZIPs to download · 1/)
  pkg.filter = 'available'
  html = renderPackage(pkg, false)
  assert.match(html, /data-package-choice="gps"[^>]*checked/)
  assert.doesNotMatch(html, /mod-choice-vehicles|mod-choice-core/)
  pkg.filter = 'installed'
  html = renderPackage(pkg, false)
  assert.match(html, /mod-choice-interiors/)
  assert.doesNotMatch(html, /mod-choice-gps/)
  pkg.query = '"><svg onload="x">'
  html = renderPackage(pkg, false)
  assert.match(html, /No matching plugins\./)
  assert.doesNotMatch(html, /<svg onload/)
  assert.deepEqual([...pkg.selections], ['gps'])
})

test('typing, keyboard selection and clearing filters leave controls mounted and issue no IPC', async () => {
  let rendered = 0, approved
  const { click, select } = mountInstaller(() => { rendered++ }, async () => assert.fail())
  const get = document.getElementById
  const search = { value: '', focus() { this.focused = true } }, filter = { value: 'all' }, list = {}, summary = {}
  const controls = { 'mod-search': search, 'mod-filter': filter, 'mod-plugin-list': list, 'mod-selection': summary }
  document.getElementById = id => controls[id] ?? get(id)
  const calls = []
  globalThis.backend = (name, args) => {
    calls.push(name)
    switch (name) {
      case 'managed_mod_status': return sameRelease
      case 'discover_vickimod': return { ...remoteRelease, update: currentUpdate }
      case 'plan_vickimod_packages': return gpsMiss
      case 'download_vickimod_packages': approved = args; throw new Error('test transfer')
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('browse')
  await select('gps')
  const old = rendered
  search.value = '  gPs '
  search.oninput()
  assert.match(list.innerHTML, /mod-choice-gps/)
  assert.doesNotMatch(list.innerHTML, /mod-choice-core/)
  filter.value = 'installed'
  filter.onchange()
  assert.match(list.innerHTML, /No matching plugins/)
  assert.match(summary.innerHTML, /Hidden by filters .*VIckiMOD Core.*VIckiMOD GPS/)
  await click('reset-filter')
  assert.equal(search.focused, true)
  assert.equal(search.value, '')
  assert.equal(filter.value, 'all')
  assert.match(list.innerHTML, /data-package-choice="gps"[^>]*checked/)
  assert.doesNotMatch(summary.innerHTML, /Hidden by filters/)
  assert.equal(rendered, old)
  search.value = 'interiors'
  search.oninput()
  assert.deepEqual(calls, ['managed_mod_status', 'discover_vickimod', 'plan_vickimod_packages'])
  await click('packages')
  assert.deepEqual(approved.selections, ['gps'])
  assert.deepEqual(approved.approvedDownloads, [gpsZip.sha256])
  await click('back')
  await click('back')
})

test('release discovery requires a click and rejects unsigned, mismatched and late responses', async () => {
  let html, next, canceled = 0, requests = 0
  const { click } = mountInstaller(view => { html = view }, async () => assert.fail())
  globalThis.backend = name => {
    switch (name) {
      case 'managed_mod_status': return null
      case 'discover_vickimod': requests++; return next
      case 'cancel_mod_review': canceled++; return Promise.resolve()
      default: assert.fail(name)
    }
  }
  await openModPackage()
  assert.equal(requests, 0)
  assert.match(html, /Browse VIckiMOD/)
  next = null
  await click('browse')
  assert.match(html, /No compatible VIckiMOD release is available/)
  assert.match(html, /mod-pkg-zip/)
  for (next of [
    { ...remoteRelease, review: { ...splitReview, trust: 'pinned' } },
    { ...remoteRelease, manifestPath: 'different/vicki-mod.json' },
    { ...remoteRelease, update: currentUpdate },
  ]) {
    await click('browse')
    assert.match(html, /role="alert"/)
    assert.doesNotMatch(html, /mod-choice-gps/)
  }
  const late = Promise.withResolvers()
  next = late.promise
  await click('browse')
  assert.match(html, /Checking for VIckiMOD releases/)
  await click('cancel')
  late.resolve(remoteRelease)
  await tick()
  assert.equal(canceled, 1)
  assert.match(html, /mod-pkg-zip/)
  assert.doesNotMatch(html, /mod-choice-gps/)
  await click('back')
})

test('release browser approves only missing ZIPs then rechecks the signed catalog and waits for native approval', async () => {
  let html, request, installed, cached = false
  const calls = []
  const { click, select, grant } = mountInstaller(view => { html = view }, async () => {})
  const preview = { ...managedPreview, trust: 'signed', packageSha256: indexSha256, previousVersion: sameRelease.version,
    receiptSha256: sameRelease.receiptSha256, paths: ['mods/vickimod_core.dll', 'mods/vickimod_gps.asi'], repaired: [], replaced: [], reusedAssets: [] }
  let receiptSha256 = sameRelease.receiptSha256
  globalThis.backend = (name, args) => {
    calls.push(name)
    switch (name) {
      case 'managed_mod_status': return { ...sameRelease, receiptSha256 }
      case 'discover_vickimod': return { ...remoteRelease, update: { ...currentUpdate, receiptSha256 } }
      case 'plan_vickimod_packages':
        assert.deepEqual(args, { indexSha256, selections: ['gps'] })
        return cached ? gpsHit : gpsMiss
      case 'download_vickimod_packages': request = args; cached = true; return
      case 'review_mod_package': return splitReview
      case 'plan_managed_mod_install':
        return { ...managedPlan, manifest: { ...split, components: [split.components[0], gps] }, reusedAssets: [] }
      case 'preview_mod_install': return preview
      case 'install_mod_package': installed = args; return { installed: 1, reused: 10 }
      default: assert.fail(name)
    }
  }
  await openModPackage()
  assert.match(html, /Check for updates/)
  assert.deepEqual(calls, ['managed_mod_status'])
  await click('browse')
  assert.deepEqual(calls, ['managed_mod_status', 'discover_vickimod'])
  assert.match(html, /<strong>Current<\/strong>/)
  assert.match(html, /ZIP unchanged/)
  assert.match(html, /Signed by lugS0/)
  assert.doesNotMatch(html, /cache\/|mod-pkg-zip|mod-pkg-packages/)
  await select('gps')
  assert.deepEqual(calls.slice(2), ['plan_vickimod_packages'])
  assert.match(html, /data-package-choice="core"[^>]*checked disabled/)
  assert.match(html, /vickimod-core-win64.zip · 2 KiB · Cached/)
  assert.match(html, /vickimod-gps-win64.zip · 1 KiB/)
  assert.match(html, /New downloads<\/dt><dd>1 KiB/)
  assert.match(html, /mod-pkg-packages/)
  assert.doesNotMatch(html, /mod-pkg-fetch|mod-pkg-preview/)
  await click('packages')
  assert.deepEqual(request.approvedDownloads, [gpsZip.sha256])
  assert.equal(request.indexSha256, indexSha256)
  assert.deepEqual(request.selections, ['gps'])
  assert.deepEqual(calls.slice(3), ['download_vickimod_packages', 'review_mod_package', 'plan_vickimod_packages', 'plan_managed_mod_install'])
  assert.match(html, /mod-pkg-preview/)
  assert.doesNotMatch(html, /mod-pkg-packages|mod-consent-native/)
  preview.previousVersion = '2.0.0-rc.1'
  await click('preview')
  assert.match(html, /download plan changed/)
  assert.doesNotMatch(html, /mod-consent-native|mod-pkg-install/)
  preview.previousVersion = sameRelease.version
  assert.equal(calls.at(-1), 'managed_mod_status')
  await click('browse')
  await select('gps')
  receiptSha256 = preview.receiptSha256 = '0'.repeat(64)
  await click('preview')
  assert.match(html, /download plan changed/)
  assert.doesNotMatch(html, /mod-consent-native|mod-pkg-install|mod-pkg-retry/)
  assert.equal(calls.at(-1), 'managed_mod_status')
  await click('browse')
  await select('gps')
  assert.equal(calls.filter(c => c === 'download_vickimod_packages').length, 1)
  await click('preview')
  await click('install')
  assert.equal(installed, undefined)
  await grant('native')
  await click('install')
  assert.deepEqual(installed.preview, preview)
  assert.equal(installed.packagePath, remoteRelease.packagePath)
  await click('back')
  assert.match(html, /mod-pkg-zip/)
  assert.equal(calls.filter(c => c === 'discover_vickimod').length, 3)
  await click('back')
})

test('upgrades keep installed features and request separate approval for external inputs after the ZIPs', async () => {
  let html, zipRequest, external, hit = false
  const { click } = mountInstaller(view => { html = view }, async () => assert.fail())
  const vehicleZip = { id: 'vehicles', file: 'vickimod-vehicles-win64.zip', bytes: 4096, sha256: 'e'.repeat(64) }
  const choices = ['core', 'vehicles', vehicles, all]
  const calls = []
  globalThis.backend = (name, args) => {
    calls.push(name)
    switch (name) {
      case 'managed_mod_status': return { ...managed, selections: choices, packageSha256: '7'.repeat(64) }
      case 'discover_vickimod': return { ...remoteRelease, update: {
        ...currentUpdate, installedVersion: managed.version, state: 'update', packages: { core: 'unknown', vehicles: 'changed' },
      } }
      case 'plan_vickimod_packages':
        assert.deepEqual(args.selections, choices)
        return { packages: [coreZip, { ...vehicleZip, cached: hit }], downloadBytes: hit ? 0 : vehicleZip.bytes }
      case 'download_vickimod_packages': zipRequest = args; hit = true; return
      case 'review_mod_package': return splitReview
      case 'plan_managed_mod_install': return plan
      case 'mod_dependency_status': return { cached: [logos.sha256], manual: [] }
      case 'prepare_mod_dependencies': external = args; return { verified: 2, reused: 1, downloaded: 1, imported: 0 }
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('browse')
  assert.deepEqual(calls, ['managed_mod_status', 'discover_vickimod', 'plan_vickimod_packages'])
  assert.match(html, /Update available/)
  assert.ok(html.includes('Installed v' + managed.version + ' · Available v' + split.version))
  assert.match(html, /ZIP changed/)
  assert.match(html, /ZIP comparison unavailable/)
  assert.match(html, /data-package-choice="vehicles\/real-car-logos\/names"[^>]*checked disabled/)
  assert.doesNotMatch(html, /mod-pkg-fetch|mod-pkg-preview/)
  await click('packages')
  assert.deepEqual(zipRequest.approvedDownloads, [vehicleZip.sha256])
  assert.equal(external, undefined)
  assert.match(html, /mod-pkg-fetch/)
  assert.doesNotMatch(html, /mod-pkg-packages|mod-pkg-preview/)
  await click('fetch')
  assert.deepEqual(external.approvedDownloads, [names.sha256])
  assert.equal(external.packagePath, remoteRelease.packagePath)
  assert.match(html, /mod-pkg-preview/)
  await click('back')
  await click('back')
})

test('a rebuild shows plain release notes and rejects mismatched receipts before planning any ZIPs', async () => {
  let html, update
  const plans = []
  const { click } = mountInstaller(view => { html = view }, async () => assert.fail())
  const installed = { ...sameRelease, packageSha256: 'f'.repeat(64), selections: ['core', 'gps'] }
  const rebuild = { ...currentUpdate, state: 'rebuild', packages: { core: 'unchanged', gps: 'changed' } }
  const notes = 'Fixes & additions\n</div><img src="x"><a href="https://example.org">Link</a>\u061c\u200e\u202e\u2066'
  globalThis.backend = (name, args) => {
    switch (name) {
      case 'managed_mod_status': return installed
      case 'discover_vickimod': return { ...remoteRelease, notes, update }
      case 'plan_vickimod_packages': plans.push(args); return gpsMiss
      default: assert.fail(name)
    }
  }
  await openModPackage()
  for (update of [
    null, { ...rebuild, receiptSha256: '9'.repeat(64) }, { ...rebuild, installedVersion: '1.2.3' },
    { ...rebuild, packages: { core: 'unknown' } }, { ...rebuild, state: 'update' }, { ...rebuild, state: 'current' },
  ]) {
    await click('browse')
    assert.match(html, /download plan changed/)
    assert.doesNotMatch(html, /Release notes|mod-choice-gps/)
  }
  assert.equal(plans.length, 0)
  update = rebuild
  await click('browse')
  assert.deepEqual(plans, [{ indexSha256, selections: ['core', 'gps'] }])
  assert.match(html, /New build of the same version/)
  assert.doesNotMatch(html, /Update available|<img|<a href|\p{Bidi_Control}/u)
  assert.match(html, /<details class="mod-changes"><summary>Release notes<\/summary>/)
  assert.match(html, /Fixes &amp; additions\n&lt;\/div&gt;&lt;img/)
  assert.match(html, /data-package-choice="gps"[^>]*checked disabled/)
  await click('back')
  await click('back')
})

test('a retained data receipt still requires an exact match before approving a new install', async () => {
  let html, receiptSha256 = null
  const { click, select } = mountInstaller(view => { html = view }, async () => assert.fail())
  const retained = { ...sameRelease, selections: [] }
  globalThis.backend = name => {
    switch (name) {
      case 'managed_mod_status': return retained
      case 'discover_vickimod': return remoteRelease
      case 'review_mod_package': return splitReview
      case 'plan_vickimod_packages': return gpsHit
      case 'plan_managed_mod_install': return {
        ...managedPlan, manifest: { ...split, components: [split.components[0], gps] }, reusedAssets: [],
      }
      case 'preview_mod_install': return {
        ...managedPreview, trust: 'signed', previousVersion: null, receiptSha256, packageSha256: indexSha256, reusedAssets: [],
      }
      default: assert.fail(name)
    }
  }
  await openModPackage()
  assert.match(html, /Browse VIckiMOD/)
  assert.doesNotMatch(html, /Check for updates/)
  await click('browse')
  assert.doesNotMatch(html, /Installed v|Update available|Release notes/)
  await select('gps')
  await click('preview')
  assert.match(html, /download plan changed/)
  assert.doesNotMatch(html, /mod-consent-native/)
  receiptSha256 = retained.receiptSha256
  await click('browse')
  await select('gps')
  await click('preview')
  assert.match(html, /mod-consent-native/)
  await click('back')
  await click('back')
  await click('back')
})

test('canceled and stale package plans cannot authorize another transfer or trust changed release metadata', async () => {
  let html, request, canceled, downloads = 0, currentReview = splitReview
  const { click, select } = mountInstaller(view => { html = view }, async () => assert.fail())
  const late = Promise.withResolvers(), transfer = Promise.withResolvers()
  let plan = late.promise
  globalThis.backend = (name, args) => {
    switch (name) {
      case 'managed_mod_status': return null
      case 'discover_vickimod': return remoteRelease
      case 'plan_vickimod_packages': return plan
      case 'cancel_mod_review': return Promise.resolve()
      case 'download_vickimod_packages': request = args; downloads++; return transfer.promise
      case 'cancel_mod_dependencies': canceled = args.batch; return
      case 'review_mod_package': return currentReview
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('browse')
  await select('vehicles')
  await select('vehicles', false)
  plan = gpsMiss
  await select('gps')
  late.reject('stale error')
  await tick()
  assert.doesNotMatch(html, /stale error/)
  await click('packages')
  request.onProgress.onmessage({ batch: request.batch, stage: 'download', index: 1, count: 1,
    bytes: 512, total: 1024, sha256: gpsZip.sha256 })
  assert.match(renderModPackage(true), /Downloading… · 1\/1/)
  await click('cancel')
  assert.equal(canceled, request.batch)
  transfer.resolve()
  await tick()
  assert.equal(state.modsBusy, false)
  assert.match(html, /mod-pkg-retry/)
  await click('retry')
  assert.match(html, /mod-pkg-packages/)
  assert.equal(downloads, 1)
  currentReview = { ...splitReview, indexSha256: '4'.repeat(64) }
  await click('packages')
  assert.match(html, /Review your selection again/)
  assert.doesNotMatch(html, /mod-pkg-packages|mod-pkg-preview/)
  await click('back')
  await click('back')
})

test('same-index additions preserve installed options when reselecting their plugin', () => {
  const pkg = new ModPackage()
  pkg.review = splitReview
  pkg.managed = sameRelease
  assert.equal(pkg.sameIndex, true)
  pkg.select('vehicles', true)
  assert.deepEqual([...pkg.selections], ['vehicles', vehicles, all])
  pkg.select(all, false)
  assert.ok(pkg.selections.has(all))
  pkg.select('vehicles', false)
  assert.equal(pkg.selections.size, 0)
  assert.doesNotMatch(renderPackage(pkg, false), /checked/)
  pkg.managed = { ...sameRelease, packageSha256: 'e'.repeat(64) }
  assert.equal(pkg.sameIndex, false)
  assert.ok(pkg.installed('vehicles'))
  pkg.review = { ...splitReview, trust: 'pinned' }
  assert.equal(pkg.trusted, false)
})

test('local index selection adds just GPS and binds approval to the signed index', async () => {
  let html, planned, installed, picked
  const { click, select, grant } = mountInstaller(view => { html = view }, async () => {})
  const files = ['p/vickimod-index.json', 'p/vicki-mod.json']
  globalThis.picker = options => { picked = options; return files.shift() }
  const approval = { ...managedPreview, trust: 'signed', packageSha256: indexSha256, reusedAssets: [],
    paths: ['mods/vickimod_core.dll', 'mods/vickimod_gps.asi'], replaced: [], repaired: [] }
  let next = { ...approval, packageSha256: '1'.repeat(64) }
  globalThis.backend = (name, args) => {
    switch (name) {
      case 'managed_mod_status': return sameRelease
      case 'review_mod_package': return splitReview
      case 'plan_managed_mod_install':
        planned = args
        return { ...managedPlan, manifest: { ...split, components: [split.components[0], gps] }, reusedAssets: [] }
      case 'preview_mod_install': return next
      case 'install_mod_package': installed = args; return { installed: 1, reused: 10 }
      default: assert.fail(name)
    }
  }
  await openModPackage()
  assert.match(html, /vickimod-index\.json/)
  await click('zip')
  assert.deepEqual(picked.filters[0].extensions, ['zip', 'json'])
  await click('manifest')
  assert.equal(planned, undefined)
  assert.doesNotMatch(html, /checked|vickimod-win64\.zip/)
  assert.ok(html.includes(indexSha256))
  await select('gps')
  assert.deepEqual(planned.selections, ['gps'])
  assert.match(html, /mod-pkg-preview/)
  for (const bad of [next, { ...approval, trust: 'pinned' }]) {
    next = bad
    await click('preview')
    assert.doesNotMatch(html, /mod-consent|mod-pkg-install/)
    assert.match(html, /mod-pkg-retry/)
    await click('retry')
  }
  next = approval
  await click('preview')
  assert.match(html, /mods\/vickimod_gps\.asi/)
  await grant('native')
  await click('install')
  assert.deepEqual(installed.selections, ['gps'])
  assert.equal(installed.packagePath, 'p/vickimod-index.json')
  assert.equal(installed.preview.packageSha256, indexSha256)
  await click('back')
})

test('managed status and uninstall confirmation list all split plugins', () => {
  const pkg = new ModPackage()
  pkg.managed = { ...managed, selections: [...managed.selections, 'activities', 'coop', 'districts', 'gps', 'properties', 'robberies', 'story'] }
  for (const removal of [undefined, { removeData: false }]) {
    pkg.removal = removal
    const html = renderPackage(pkg, false)
    for (const name of ['Core', 'Vehicles', 'Interiors', 'Activities', 'Co-op', 'Districts', 'GPS', 'Properties', 'Robberies', 'Story']) {
      assert.ok(html.includes('VIckiMOD ' + name), name)
    }
  }
})

test('every language shows the removal safeguards and reviewed update destinations', async () => {
  const pkg = new ModPackage()
  pkg.managed = managed
  globalThis.document = { documentElement: {} }
  try {
    for (const [lang] of LAUNCHER_LANGUAGES) {
      await setLanguage(lang, null)
      const initial = renderPackage(pkg, false)
      assert.ok(initial.includes(t('Update or repair')), lang)
      assert.ok(initial.includes(t('Repair restores missing files. Modified files stay unchanged.')), lang)
      pkg.removal = { removeData: false }
      const removal = renderPackage(pkg, true)
      assert.ok(removal.includes(t('Remove generated files')), lang)
      assert.ok(removal.includes(t('VIckiMOD Core stays installed because another mod uses it.')), lang)
      assert.match(removal, /id="mod-pkg-confirm-removal"[^>]*disabled/)
      assert.doesNotMatch(removal, /checked/)
      pkg.removal = undefined
      pkg.plan = managedPlan
      pkg.confirmation = { preview: managedPreview, native: false }
      const update = renderPackage(pkg, false)
      assert.ok(update.includes(t('Files to restore')), lang)
      assert.ok(update.includes(t('Files to replace')), lang)
      assert.ok(update.includes(t('Reuse verified files')), lang)
      pkg.confirmation = pkg.plan = undefined
    }
  } finally {
    await setLanguage('en', null)
  }
})

test('managed update and repair restore installed choices, skip verified assets and require a new native approval', async () => {
  let html, installed, planned, refreshes = 0
  const { click, select, grant } = mountInstaller(view => { html = view }, async () => { refreshes++ })
  const files = ['vicki-mod.json', 'vickimod.zip', reused.path]
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    switch (name) {
      case 'managed_mod_status': return managed
      case 'review_mod_package': return { manifest: combinedManifest, catalog: combined, trust: 'signed' }
      case 'plan_managed_mod_install':
        planned = args
        return args.selections.includes(existing) ? { ...managedPlan, reusedAssets: [vehicles] } : managedPlan
      case 'preview_mod_install':
        return args.catalogPath ? { ...managedPreview, reusedAssets: [vehicles], catalog: reused } : managedPreview
      case 'install_mod_package':
        installed = args
        return { installed: 2, reused: 11 }
      default: assert.fail('Unexpected IPC ' + name)
    }
  }
  await openModPackage()
  assert.match(html, /VIckiMOD · Installed v0.0.9/)
  assert.match(html, /VIckiMOD Core · VIckiMOD Vehicles · Real Car Logos · VIckiMOD Interiors/)
  assert.match(html, /C:\/&lt;runtime&gt;/)
  assert.match(html, /Missing · 1/)
  assert.match(html, /Installed but turned off · 1/)
  await click('manifest')
  await click('zip')
  assert.deepEqual(planned, {
    manifestPath: 'vicki-mod.json', packagePath: 'vickimod.zip', manifest: combinedManifest, selections: managed.selections,
  })
  assert.match(html, /data-package-choice="vehicles\/real-car-logos\/names"[^>]*checked disabled/)
  assert.match(html, /Reuse verified files/)
  assert.doesNotMatch(html, /mod-pkg-fetch|Tool requires approval|vickimod-catalog|vickimod-logos|windows-x86_64|linux-x86_64/)
  await select('vehicles', false)
  assert.deepEqual(planned.selections, managed.selections)
  await click('catalog')
  assert.deepEqual(planned.selections, [...managed.selections, existing])
  assert.ok(!('catalogPath' in planned))
  await click('preview')
  assert.match(html, /Interior placements · 312/)
  await click('back')
  await click('generate')
  await click('preview')
  assert.match(html, /Files to restore · 1/)
  assert.match(html, /Files to replace · 1/)
  assert.match(html, /vickimod_vehicles\.asi\.off/)
  assert.doesNotMatch(html, /mod-consent-tool|mod-consent-generator|Interior placements/)
  await click('install')
  assert.equal(installed, undefined)
  await grant('native')
  await click('install')
  assert.deepEqual(installed.preview, managedPreview)
  assert.equal(installed.approvedTool, null)
  assert.equal(installed.approvedGenerator, undefined)
  assert.equal(refreshes, 1)
  await click('back')
})

test('managed review never grants permission for a changed reuse plan, a missing generator or an unexpected tool', async () => {
  let html
  const { click } = mountInstaller(view => { html = view }, async () => assert.fail())
  const files = ['vickimod.zip', 'vicki-mod.json']
  globalThis.picker = () => files.shift()
  let next, nextPlan
  globalThis.backend = (name) => {
    switch (name) {
      case 'managed_mod_status': return managed
      case 'review_mod_package': return { manifest: combinedManifest, catalog: combined, trust: 'signed' }
      case 'plan_managed_mod_install': return nextPlan
      case 'preview_mod_install': return next
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('zip')
  for (const [action, plan, response] of [
    ['manifest', managedPlan, { ...managedPreview, reusedAssets: [vehicles], catalog: generated }],
    ['retry', managedPlan, { ...managedPreview, tool: preview.tool, gameDir: preview.gameDir }],
    ['retry', { ...managedPlan, reusedAssets: [vehicles] }, { ...managedPreview, reusedAssets: [vehicles] }],
  ]) {
    nextPlan = plan
    next = response
    await click(action)
    await click('preview')
    assert.match(html, /Review your selection again/)
    assert.doesNotMatch(html, /mod-consent|mod-pkg-install/)
  }
  await click('back')
})

test('shared generated data stays protected after removing the managed copy', () => {
  const session = new ModPackage()
  session.managed = { ...managed, selections: ['core'], generatedPlugins: [], sharedDataPlugins: ['interiors'] }
  assert.match(renderPackage(session, false), /Keeping generated data for VIckiMOD Interiors/)
  assert.doesNotMatch(renderPackage(session, false), /mod-pkg-remove-retained/)
  session.removal = { removeData: false }
  assert.doesNotMatch(renderPackage(session, false), /data-remove-generated/)
})

test('plugin removal scopes selection and generated file approval to whole installed plugins', async () => {
  let html, refreshes = 0
  const { click, change } = mountInstaller(view => { html = view }, async () => { refreshes++ })
  const initial = { ...managed, generated: 2, generatedPlugins: ['vehicles', 'interiors'],
    selections: [...managed.selections, 'gps'], sharedCore: false }
  const pending = Promise.withResolvers()
  const removals = []
  let status = initial
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return status
    assert.equal(name, 'remove_mod_plugins')
    removals.push(args)
    return pending.promise
  }
  await openModPackage()
  assert.match(html, /Remove selected plugins/)
  assert.match(html, /mod-pkg-uninstall/)
  await click('remove-plugins')
  assert.match(html, /VIckiMOD Core stays installed\./)
  assert.match(html, /modified files and files you added stay in place/)
  assert.doesNotMatch(html, /checked|data-remove-generated|mod-pkg-zip/)
  assert.deepEqual([...html.matchAll(/data-remove-plugin="([^"]+)"/g)].map(m => m[1]), ['vehicles', 'interiors', 'gps'])
  for (const id of ['core', vehicles, 'story']) await change({ removePlugin: id })
  assert.match(html, /mod-pkg-confirm-removal"[^>]*disabled/)
  await click('confirm-removal')
  assert.equal(removals.length, 0)
  await change({ removePlugin: 'gps' })
  assert.doesNotMatch(html, /data-remove-generated/)
  await change({ removePlugin: 'vehicles' })
  assert.match(html, /Remove generated files for VIckiMOD Vehicles/)
  await change({ removeGenerated: '' })
  assert.match(html, /id="mod-remove-generated" checked/)
  const old = document.getElementById('mod-package')
  await change({ removePlugin: 'interiors' })
  assert.match(html, /Remove generated files for VIckiMOD Vehicles · VIckiMOD Interiors/)
  assert.doesNotMatch(html, /id="mod-remove-generated" checked/)
  old.onclick({ target: { closest: () => ({ dataset: { packageAction: 'confirm-removal' } }) } })
  assert.equal(removals.length, 0)
  await change({ removeGenerated: '' })
  await change({ removePlugin: 'vehicles' }, false)
  assert.doesNotMatch(html, /id="mod-remove-generated" checked/)
  assert.match(html, /<strong>VIckiMOD GPS · VIckiMOD Interiors<\/strong>/)
  await change({ removeGenerated: '' })
  await click('confirm-removal')
  assert.equal(state.modsBusy, true)
  assert.match(html, /Removing…/)
  await click('back')
  await change({ removePlugin: 'vehicles' })
  await click('confirm-removal')
  assert.equal(removals.length, 1)
  const { batch, ...request } = removals[0]
  assert.ok(Number.isSafeInteger(batch) && batch > 0)
  assert.deepEqual(request, { plugins: ['gps', 'interiors'], preview: initial, removeData: true })
  status = { ...managed, selections: ['core', 'vehicles', vehicles, all], generatedPlugins: ['vehicles'] }
  pending.resolve({ removed: 3, kept: 11 })
  await tick()
  assert.equal(refreshes, 1)
  assert.equal(state.modsBusy, false)
  assert.match(html, /Removed 3 · Kept 11/)
  await click('remove-plugins')
  assert.doesNotMatch(html, /checked|data-remove-plugin="gps"|data-remove-plugin="interiors"/)
  await click('back')
  await click('back')
})

test('plugin removal discards stale approvals, defaults to keeping data and never removes Core', async () => {
  let html, attempts = 0
  const { click, change } = mountInstaller(view => { html = view }, async () => {})
  let status = managed
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return status
    assert.equal(name, 'remove_mod_plugins')
    assert.deepEqual(args.plugins, ['interiors'])
    assert.equal(args.preview, status)
    if (++attempts === 1) {
      assert.equal(args.removeData, true)
      status = { ...managed, receiptSha256: '7'.repeat(64) }
      throw new Error('Receipt changed')
    }
    assert.equal(args.removeData, false)
    status = { ...managed, selections: ['core'] }
    return { removed: 1, kept: 11 }
  }
  await openModPackage()
  await click('remove-plugins')
  await change({ removePlugin: 'vehicles' })
  assert.doesNotMatch(html, /data-remove-generated/)
  await click('back')
  await click('remove-plugins')
  await change({ removePlugin: 'interiors' })
  await change({ removeGenerated: '' })
  await click('confirm-removal')
  assert.match(html, /Receipt changed/)
  await click('confirm-removal')
  assert.equal(attempts, 1)
  await click('remove-plugins')
  assert.doesNotMatch(html, /checked/)
  await change({ removePlugin: 'interiors' })
  await click('confirm-removal')
  assert.equal(attempts, 2)
  assert.doesNotMatch(html, /mod-pkg-remove-plugins/)
  assert.match(html, /mod-pkg-uninstall/)
  await click('back')
})

test('cleaning retained data excludes installed plugins and needs a separate confirmation', async () => {
  let html, request
  const { click, change } = mountInstaller(view => { html = view }, async () => {})
  const initial = { ...managed, selections: ['core', 'vehicles', vehicles], generatedPlugins: ['interiors', 'vehicles'] }
  let status = initial
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return status
    assert.equal(name, 'remove_retained_mod_data')
    request = args
    status = { ...initial, generatedPlugins: ['vehicles'] }
    return { removed: 1, kept: 20 }
  }
  await openModPackage()
  assert.match(html, /Remove generated files for VIckiMOD Interiors/)
  await click('remove-retained')
  assert.doesNotMatch(html, /data-remove-plugin|data-remove-generated|Remove generated files for VIckiMOD Vehicles/)
  assert.match(html, /<strong>Remove generated files for VIckiMOD Interiors<\/strong>/)
  await click('back')
  await click('confirm-removal')
  assert.equal(request, undefined)
  await click('remove-retained')
  await change({ removePlugin: 'vehicles' })
  await click('confirm-removal')
  const { batch, ...rest } = request
  assert.ok(batch > 0)
  assert.deepEqual(rest, { preview: initial, plugins: ['interiors'] })
  assert.doesNotMatch(html, /mod-pkg-remove-retained/)
  assert.match(html, /mod-pkg-remove-plugins/)
  await click('back')
})

test('uninstall requires a fresh review, keeps generated data by default and removes it only on opt in', async () => {
  let html, refreshes = 0
  const { click, change } = mountInstaller(view => { html = view }, async () => { refreshes++ })
  const full = { ...managed, modified: ['mods/<custom>.dll'] }
  const retained = { ...managed, selections: [], sharedCore: false, owned: 1, receiptSha256: '4'.repeat(64) }
  let status = full
  const removals = []
  globalThis.picker = () => assert.fail('No ZIP required')
  globalThis.backend = (name, args) => {
    if (name === 'managed_mod_status') return status
    assert.equal(name, 'uninstall_mod_package')
    const { batch, ...removal } = args
    assert.ok(Number.isSafeInteger(batch) && batch > 0)
    removals.push(removal)
    status = args.removeData ? null : retained
    return { removed: 2, kept: 11 }
  }
  await openModPackage()
  assert.match(html, /Modified files · 1/)
  assert.match(html, /mods\/&lt;custom&gt;\.dll/)
  await click('confirm-removal')
  assert.equal(removals.length, 0)
  await click('uninstall')
  assert.match(html, /Uninstall VIckiMOD\?/)
  assert.match(html, /VIckiMOD Core stays installed/)
  assert.doesNotMatch(html, /mod-pkg-zip|checked/)
  await change({ removeGenerated: '' })
  assert.match(html, /id="mod-remove-generated" checked/)
  await click('back')
  await click('uninstall')
  assert.doesNotMatch(html, /checked/)
  await click('confirm-removal')
  assert.deepEqual(removals, [{ preview: full, removeData: false }])
  assert.match(html, /Removed 2 · Kept 11/)
  assert.match(html, /VIckiMOD · Generated files/)
  assert.doesNotMatch(html, /mod-pkg-remove-plugins|mod-pkg-remove-retained/)
  await click('uninstall')
  assert.match(html, /mod-pkg-confirm-removal"[^>]+disabled/)
  await click('confirm-removal')
  assert.equal(removals.length, 1)
  await change({ removeGenerated: '' })
  await click('confirm-removal')
  assert.deepEqual(removals[1], { preview: retained, removeData: true })
  assert.doesNotMatch(html, /mod-pkg-uninstall/)
  assert.equal(refreshes, 2)
  assert.equal(state.modsBusy, false)
  await click('back')
})

test('leaving during a status check and stale receipt errors cannot reapply a removal approval', async () => {
  let html, attempts = 0, canceled = 0
  const { click, change } = mountInstaller(view => { html = view }, async () => {})
  const stale = Promise.withResolvers()
  let status = stale.promise
  globalThis.backend = (name) => {
    if (name === 'managed_mod_status') return status
    if (name === 'cancel_mod_review') {
      ++canceled
      return Promise.resolve()
    }
    assert.equal(name, 'uninstall_mod_package')
    attempts++
    status = { ...managed, version: '1.0.0' }
    throw new Error('Receipt changed')
  }
  const opening = openModPackage()
  await click('back')
  assert.equal(canceled, 1)
  status = managed
  await openModPackage()
  stale.resolve(null)
  await opening
  await click('uninstall')
  await change({ removeGenerated: '' })
  await click('confirm-removal')
  assert.match(html, /Receipt changed/)
  assert.match(html, /Installed v1\.0\.0/)
  await click('confirm-removal')
  assert.equal(attempts, 1)
  await click('uninstall')
  assert.doesNotMatch(html, /checked/)
  await click('back')
  await click('back')
})

test('Back cancels verification of retained vehicle assets and ignores late results', async () => {
  let html, canceled = 0
  const { click, select } = mountInstaller(view => { html = view }, async () => assert.fail())
  const files = ['vickimod.zip', 'vicki-mod.json']
  const late = Promise.withResolvers()
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    switch (name) {
      case 'managed_mod_status': return { ...managed, selections: [] }
      case 'review_mod_package': return { manifest: combinedManifest, catalog: combined, trust: 'pinned' }
      case 'plan_managed_mod_install':
        assert.deepEqual(args.selections, ['vehicles', vehicles, all])
        return late.promise
      case 'cancel_mod_review':
        ++canceled
        return Promise.resolve()
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('zip')
  await click('manifest')
  assert.doesNotMatch(html, /checked/)
  await select(all)
  assert.match(html, /Checking…/)
  await click('back')
  assert.equal(canceled, 1)
  late.resolve(managedPlan)
  await tick()
  assert.equal(html, undefined)
})

test('unverified packages never inherit installed selections or reuse privileges', async () => {
  let html
  const { click, select } = mountInstaller(view => { html = view }, async () => assert.fail())
  const files = ['vickimod.zip', 'vicki-mod.json']
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    switch (name) {
      case 'managed_mod_status': return managed
      case 'review_mod_package': return { manifest, catalog, trust: 'unverified' }
      case 'plan_mod_install':
        assert.deepEqual(args.selections, ['vehicles', vehicles])
        return plan
      case 'mod_dependency_status': return { cached: [], manual: [] }
      default: assert.fail(name)
    }
  }
  await openModPackage()
  await click('zip')
  await click('manifest')
  assert.doesNotMatch(html, /checked|mod-pkg-uninstall/)
  await select(vehicles)
  assert.match(html, /Download and verify/)
  assert.doesNotMatch(html, /Reuse verified files|mod-pkg-preview/)
  await click('back')
})
