import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import test from 'node:test'
import ts from 'typescript'

function loadTsModule(relPath, deps) {
  const source = readFileSync(new URL(relPath, import.meta.url), 'utf8')
  const js = ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText
  const mod = { exports: {} }
  const req = id => {
    if (id in deps) return deps[id]
    throw new Error(`Unexpected import: ${id}`)
  }
  new Function('exports', 'require', 'module', js)(mod.exports, req, mod)
  return mod.exports
}

test('tauri.conf.json connect-src allows same-origin fetch in packaged WebView2', () => {
  const conf = JSON.parse(readFileSync(new URL('../src-tauri/tauri.conf.json', import.meta.url), 'utf8'))
  const csp = conf.app?.security?.csp ?? ''
  const directives = Object.fromEntries(
    csp.split(';').map(part => part.trim()).filter(Boolean).map(part => {
      const [name, ...values] = part.split(/\s+/)
      return [name, values]
    }),
  )
  assert.ok(directives['connect-src']?.includes("'self'"), `connect-src missing 'self': ${csp}`)
  assert.ok(directives['connect-src']?.includes('http://tauri.localhost'), `connect-src missing http://tauri.localhost: ${csp}`)
})

test('shipped keymap-vodka-pc.xml matches launcher vodka preset output', () => {
  const engine = loadTsModule('../src/pages/native-keymap-engine.ts', {})
  const catalog = JSON.parse(readFileSync(new URL('../public/keymap-catalog.json', import.meta.url), 'utf8'))
  const shipped = readFileSync(new URL('../public/keymap-vodka-pc.xml', import.meta.url), 'utf8')
  const generated = engine.renderUserXml(catalog, engine.applyKeymapPreset(catalog, 'vodka'))
  assert.equal(shipped.replaceAll('\r\n', '\n'), generated.replaceAll('\r\n', '\n'))
})

test('native keymap stays active on catalog fetch failure, allows mode toggle, and recovers on Retry', async () => {
  const catalog = JSON.parse(readFileSync(new URL('../public/keymap-catalog.json', import.meta.url), 'utf8'))
  const shipped = readFileSync(new URL('../public/keymap-vodka-pc.xml', import.meta.url), 'utf8')
  const engine = loadTsModule('../src/pages/native-keymap-engine.ts', {})

  const state = {
    config: { paths: { larpExe: 'D:\\vodka\\vodka.exe', dataDir: 'D:\\vodka\\data' } },
    tab: 'Settings',
    settingsTab: 'keybinds',
    savingCount: 0,
    bindingsState: undefined,
  }
  const invokeCalls = []
  let redraws = 0
  let failFetch = true

  globalThis.window = globalThis
  globalThis.fetch = async () => {
    if (failFetch) throw new TypeError('Failed to fetch')
    return { ok: true, status: 200, json: async () => catalog }
  }

  const nk = loadTsModule('../src/pages/native-keymap.ts', {
    '@tauri-apps/api/core': {
      invoke: async (cmd, args) => {
        invokeCalls.push([cmd, args])
        return {
          path: 'D:\\vodka\\keymappings.xml',
          digest: 'abc',
          xml: shipped,
          exists: true,
          nativeKbm: true,
          flightMouse: false,
          backups: [],
        }
      },
    },
    '../controls': {
      autoCenterOptions: [],
      icons: { chevron: '<svg/>', close: '<svg/>', refresh: '<svg/>' },
    },
    '../feedback': { flashSaved() {}, setNotice() {}, updateSyncPill() {} },
    '../render': { el: () => null, replaceContent() {} },
    '../state': { state },
    '../ui': {
      esc: s => String(s).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;'),
      renderChoices: () => '',
    },
    '../views': { views: { drawSettingsTabContent() { redraws++ } } },
    './native-keymap-engine': engine,
    './native-keymap.css': {},
  })

  await nk.refreshNativeKeymap(false)
  assert.equal(nk.isNativeKeymapActive(), true)
  const errHtml = nk.renderNativeKeymapTab()
  assert.match(errHtml, /Failed to fetch/)
  assert.match(errHtml, /data-nk-action="reload"/)

  assert.equal(nk.handleNativeKeymapChange({ dataset: { nkToggle: 'nativeKbm' }, checked: false }), true)
  await new Promise(resolve => setImmediate(resolve))
  assert.ok(invokeCalls.some(([cmd, args]) => cmd === 'save_native_kbm_options' && args.nativeKbm === false))

  failFetch = false
  assert.equal(nk.handleNativeKeymapClick({ dataset: { nkAction: 'reload' } }), true)
  await new Promise(resolve => setImmediate(resolve))
  await new Promise(resolve => setImmediate(resolve))
  assert.equal(nk.isNativeKeymapActive(), true)
  const okHtml = nk.renderNativeKeymapTab()
  assert.match(okHtml, /On Foot — Movement &amp; Stance/)
  assert.match(okHtml, /<details class="card adv-disclosure" data-nk-disclosure="grouped-all">/)
  assert.match(okHtml, /<details class="card adv-disclosure" data-nk-disclosure="full-actions">/)
  assert.match(okHtml, /<details class="card adv-disclosure" data-nk-disclosure="visual-kb">/)
  assert.equal(nk.handleNativeKeymapToggle({ dataset: { nkDisclosure: 'full-actions' }, open: true }), true)
  const reopenedHtml = nk.renderNativeKeymapTab()
  assert.match(reopenedHtml, /<details class="card adv-disclosure" data-nk-disclosure="full-actions" open>/)
  assert.ok(redraws >= 2)
})
