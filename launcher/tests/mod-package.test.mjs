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
  pkg.review = { manifest, catalog: pkg.plan.manifest }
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
    wireModPackage(() => state.modsBusy)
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
        transfer.reject('cancelled')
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
