import assert from 'node:assert/strict'
import { registerHooks } from 'node:module'
import test from 'node:test'

registerHooks({
  resolve(specifier, context, next) {
    return next(/^(\.\/locales\/|\.\/(controls|ui|i18n|mod-options)$)/.test(specifier) ? specifier + '.ts' : specifier, context)
  },
})

const { renderModOptions, countModified, isOptionDisabled } = await import('../src/mod-options.ts')

function sampleState() {
  return {
    nativeModsOff: false,
    dataDirReady: true,
    warnings: ['<bad>warning</bad>'],
    mods: [
      {
        modName: 'vickimod_story.asi',
        modPath: 'mods/vickimod_story.asi',
        namespace: 'plugin-vickimod_story.asi',
        source: 'embedded',
        saved: {
          enabled: false,
          mode: 'protect',
          tags: ['a'],
        },
        schema: {
          schema: 1,
          title: 'Story <Mod>',
          description: 'Desc & more',
          notice: 'Notice <script>',
          noticeLevel: 'warn',
          options: [
            { key: 'enabled', type: 'toggle', label: 'Enabled', default: true },
            {
              key: 'mode', type: 'select', label: 'Mode', group: 'Standing', default: 'off',
              choices: [
                { value: 'off', label: 'Off' },
                { value: 'protect', label: 'Protect', description: 'Keeps progress' },
                { value: 'maximum', label: 'Max' },
              ],
            },
            {
              key: 'spacing', type: 'number', label: 'Spacing', group: 'Chevrons', default: 12,
              min: 5, max: 50, step: 1, integer: true, unit: 'm',
              dependsOn: { key: 'enabled', equals: true },
            },
            {
              key: 'tags', type: 'multiselect', label: 'Tags', default: [],
              choices: Array.from({ length: 10 }, (_, i) => ({ value: `t${i}`, label: `Tag ${i}` })),
            },
            { key: 'note', type: 'text', label: 'Note', default: '', maxLength: 32, placeholder: 'Optional' },
          ],
        },
      },
    ],
  }
}

test('renders all five option types, escapes untrusted text, and applies dependsOn', () => {
  const st = sampleState()
  const entry = st.mods[0]
  assert.equal(countModified(entry), 3)
  assert.equal(isOptionDisabled(entry, entry.schema.options[2], false), true)
  entry.saved.enabled = true
  assert.equal(isOptionDisabled(entry, entry.schema.options[2], false), false)

  const html = renderModOptions(st, false, false, {})
  assert.doesNotMatch(html, /<script>|<Mod>|<bad>/)
  assert.match(html, /Story &lt;Mod&gt;/)
  assert.match(html, /Notice &lt;script&gt;/)
  assert.match(html, /Desc &amp; more/)
  assert.match(html, /data-mod-opt-toggle=/)
  assert.match(html, /data-mod-opt-select=/)
  assert.match(html, /data-mod-opt-range=/)
  assert.match(html, /data-mod-opt-number=/)
  assert.match(html, /data-mod-opt-multi=/)
  assert.match(html, /data-mod-opt-filter=/)
  assert.match(html, /data-mod-opt-text=/)
  assert.match(html, /Keeps progress/)
  assert.match(html, /1 selected/)
  assert.match(html, /2 customized/)
})

test('handles native mods off, missing data dir, and empty active list', () => {
  const empty = { nativeModsOff: false, dataDirReady: true, mods: [], warnings: [] }
  assert.match(renderModOptions(empty, true, false), /Native mods are currently turned off\./)
  assert.match(renderModOptions({ ...empty, dataDirReady: false }, false, false), /Choose the data folder/)
  assert.match(renderModOptions(empty, false, false), /No active mods provide configurable options\./)
})
