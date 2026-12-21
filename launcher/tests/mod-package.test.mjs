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
        export const open = () => globalThis.picker()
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

const manifest = readFileSync(new URL('../../docs/examples/six-vehicles/vodka-mod.json', import.meta.url), 'utf8')
const catalog = JSON.parse(manifest)
Object.assign(catalog.components[0], { requires: [], features: [] })
const feature = catalog.components[1].features[0]
const plan = { manifest: catalog, downloads: feature.inputs, estimatedOutputBytes: feature.estimatedOutputBytes }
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
    assert.match(view, /tools\/six-logos\.exe/)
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
  const paths = ['package.zip', 'different/folder/vodka-mod.json', 'downloads/names.md']
  globalThis.picker = () => paths.shift()
  globalThis.backend = (name, args) => {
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

  openModPackage()
  await click('zip')
  assert.equal(calls.length, 0)
  await click('manifest')
  assert.deepEqual(calls[0], {
    name: 'review_mod_package', args: { packagePath: 'package.zip', manifestPath: 'different/folder/vodka-mod.json' },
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
  paths: ['mods/six_core.dll', 'mods/six_vehicles.asi', 'mods/six_mods/vehicle-assets/'],
  packageSha256: catalog.package.sha256, inputs: [logos.sha256, names.sha256], tool: { path, sha256 },
}

test('only approved Six Mods selections with all inputs ready can advance to installation', () => {
  const pkg = session()
  pkg.sources.cached = preview.inputs
  assert.doesNotMatch(renderPackage(pkg, false), /mod-pkg-preview/)
  pkg.review.trust = 'signed'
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
    assert.ok(html.includes(t('Run {0} offline with my full user permissions.', 'six-logos.exe')), lang)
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
  return { click, select, grant, installButton }
}

test('IPC binds two independent approvals to one preview, retries from scratch and refreshes only on success', async () => {
  let html, install, stale
  let cancellation = 'Mod installation canceled.'
  let refreshes = 0
  let withTool = true
  const calls = []
  const paths = { manifestPath: 'p/vodka-mod.json', packagePath: 'p/six.zip' }
  const files = [paths.manifestPath, paths.packagePath]
  const noTool = { ...preview, gameDir: null, tool: null, inputs: [], paths: preview.paths.slice(0, 2) }
  const { click, select, grant, installButton } = mountInstaller(view => { html = view }, async () => { refreshes++ })
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    calls.push(name)
    switch (name) {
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
  openModPackage()
  await click('manifest')
  await click('zip')
  await select(all)
  assert.equal(calls.at(-1), 'mod_dependency_status')
  await click('preview')
  await select(vehicles, false)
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

const combinedManifest = readFileSync(new URL('../../docs/examples/six-mods/vodka-mod.json', import.meta.url), 'utf8')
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
    assert.ok(picker.includes(t('Matches the reviewed Six Mods package')), lang)
    assert.deepEqual(generator.inputs, [])
    assert.ok(!picker.includes(script.path))
    assert.ok(picker.includes(script.linuxPath))
    assert.match(picker, /data-package-choice="interiors\/catalog"[^>]*checked disabled/)
    pkg.confirmation = { preview: { ...preview, catalog: { ...generated, path: script.linuxPath, sha256: script.linuxSha256 } } }
    const scan = renderPackage(pkg, false)
    assert.ok(scan.includes(t('Run {0} offline with my full user permissions.', 'six-catalog')), lang)
    assert.doesNotMatch(scan, /six-catalog\.exe|Mandy|python/i)
    assert.ok(scan.includes(script.linuxSha256))
    pkg.confirmation.stage = 'scanning'
    assert.ok(renderPackage(pkg, true).includes(t('Scanning game files…')), lang)
    pkg.confirmation = { preview: { ...preview, catalog: reused, tool: null, gameDir: null } }
    const local = renderPackage(pkg, false)
    assert.ok(local.includes(t('Interior placements · {0}', reused.placements)), lang)
    assert.ok(local.includes(reused.sha256))
    assert.match(local, /home\/&lt;mods&gt;\/interiors_catalog.json/)
    assert.doesNotMatch(local, /mod-consent-generator|mod-consent-tool|six-catalog/)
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
  const files = ['vodka-mod.json', 'six.zip', late.promise, 'first.json', reused.path, reused.path, replacement.promise]
  const calls = []
  const approval = { ...preview, catalog: reused, inputs: [], tool: null, gameDir: null }
  let firstPreview = true
  let mismatched = true
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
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
  openModPackage()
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
  assert.doesNotMatch(html, /first.json|six-catalog|mod-pkg-fetch/)
  await click('generate')
  assert.ok(!calls.at(-1).args.selections.includes(existing))
  assert.match(html, /six-catalog/)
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

test('mixed Interiors and Vehicles need separate native, generator and vehicle tool permissions', async () => {
  let html, install
  const { click, select, grant, installButton } = mountInstaller(view => { html = view }, async () => {})
  const files = ['vodka-mod.json', 'six.zip']
  const downloads = [...generator.inputs, logos, names]
  const approval = { ...preview, catalog: generated, inputs: downloads.map(d => d.sha256) }
  const result = Promise.withResolvers()
  globalThis.picker = () => files.shift()
  globalThis.backend = (name, args) => {
    assert.ok(!('catalogPath' in args))
    switch (name) {
      case 'review_mod_package': return { manifest: combinedManifest, catalog: combined, trust: 'pinned' }
      case 'plan_mod_install': return { manifest: combined, downloads, estimatedOutputBytes: 11000000 }
      case 'mod_dependency_status': return { cached: approval.inputs, manual: [] }
      case 'preview_mod_install': return approval
      case 'install_mod_package':
        install = args
        return result.promise
      default: assert.fail(name)
    }
  }
  openModPackage()
  await click('manifest')
  await click('zip')
  await select(all)
  await select('interiors')
  await click('preview')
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
  assert.equal(install.approvedGenerator, script.sha256)
  assert.equal(install.approvedTool, sha256)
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
})
