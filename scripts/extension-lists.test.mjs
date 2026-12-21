import assert from 'node:assert/strict'
import test from 'node:test'
import { combine, upsert } from './add-extension.mjs'
import { changes, problems } from './publish-extension-lists.mjs'

const sha = (digit) => digit.repeat(64)
const native = (slug, version = '1.0.0', artifacts = {}) => ({
  schemaVersion: 3,
  id: `com.tezbar.native.${slug}`,
  slug,
  name: slug,
  version,
  artifacts,
})
const release = (target, digit) => ({
  ...native('example', '1.0.0', {
    [target]: { sha256: sha(digit), executable: 'bin/example', executableSha256: sha('f') },
  }),
  files: { [target]: sha('e') },
})
const assets = [
  { digest: `sha256:${sha('1')}`, url: 'https://github.com/a/b/releases/download/v1/mac.zip' },
  { digest: `sha256:${sha('2')}`, url: 'https://github.com/a/b/releases/download/v1/win.zip' },
]

test('a release becomes one entry with a verified download for each platform', () => {
  const mac = release('aarch64-apple-darwin', '1')
  const windows = release('x86_64-pc-windows-msvc', '2')
  const entry = combine([mac, windows], assets)
  assert.equal(entry.artifacts['aarch64-apple-darwin'].url, assets[0].url)
  assert.equal(entry.artifacts['x86_64-pc-windows-msvc'].url, assets[1].url)
  assert.equal(entry.artifacts['x86_64-pc-windows-msvc'].sha256, sha('2'))
  assert.deepEqual(entry.files, {})
  assert.deepEqual(problems({ loved: [], native: [entry] }), [])

  assert.throws(() => combine([release('aarch64-apple-darwin', '3')], assets), /checksum/)
  assert.throws(() => combine([mac, { ...windows, version: '2.0.0' }], assets), /disagree/)
  assert.throws(() => combine([], assets), /no schema-3/)
})

test('adding an entry leaves the text of the others alone', () => {
  const raw = '[\r\n  {"id": "x", "version": "1.0.0", "text": "a } \\" {"}\r\n]\r\n'
  const added = upsert(raw, native('example'))
  assert.ok(added.startsWith(raw.slice(0, raw.indexOf('\r\n]'))))
  assert.ok(added.endsWith('\r\n]\r\n') && !/[^\r]\n/.test(added))
  assert.deepEqual(JSON.parse(added).map((v) => v.id), ['x', 'com.tezbar.native.example'])

  const updated = JSON.parse(upsert(added, native('example', '1.1.0')))
  assert.deepEqual(updated.map((v) => v.version), ['1.0.0', '1.1.0'])
  assert.throws(() => upsert(added, native('example', '0.9.0')), /newer/)
})

test('unusable lists are reported before they are signed', () => {
  const bad = native('bad', '1.0.0', { t: { sha256: 'x', executableSha256: sha('1') } })
  const http = native('http', '1.0.0', {
    t: { sha256: sha('1'), executableSha256: sha('1'), url: 'http://github.com/a.zip' },
  })
  const found = problems({
    loved: [{ id: 'a' }, { id: 'a' }, {}],
    native: [{ ...native('slug'), id: 'com.tezbar.native.other' }, native('v', 'latest'), bad, http],
  })
  assert.equal(found.length, 6, found.join('\n'))
})

test('publishing from an old checkout is recognized as a loss', () => {
  const before = { loved: [{ id: 'kept' }, { id: 'gone' }], native: [native('one', '2.0.0')] }
  const after = { loved: [{ id: 'kept' }, { id: 'new' }], native: [native('one', '1.0.0')] }
  const result = changes(before, after)
  assert.deepEqual(result.added, ['new'])
  assert.equal(result.lost.length, 2)
  assert.deepEqual(changes(after, after), { added: [], updated: [], lost: [] })
  assert.equal(changes(undefined, after).added.length, 3)
})
