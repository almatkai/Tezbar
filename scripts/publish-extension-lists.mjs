// Publishes Tezbar's extension lists to every installed app, without an app release.
//
//   node scripts/publish-extension-lists.mjs             check and show what would change
//   node scripts/publish-extension-lists.mjs --publish   sign and publish
//
// The app downloads catalog/extensions.json from `main`, and accepts it only when it is
// signed with the updater key and newer than the copy it has (own_catalog.rs).
import { execFileSync } from 'node:child_process'
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { homedir, tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { compareVersions, REPOSITORY } from './lib/release-policy.mjs'
import { verifyUpdaterSignature } from './verify-updater-signature.mjs'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const PUBLISHED_PATH = 'catalog/extensions.json'
const BRANCH = 'main'
const lists = join(root, 'crates/tezbar-core/src/extensions')

const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'))

/** Problems that would make apps reject the list, or offer something uninstallable. */
export function problems({ loved, native }) {
  const found = []
  for (const [name, items] of [['loved', loved], ['native', native]]) {
    const ids = new Set()
    for (const item of items) {
      if (typeof item.id !== 'string' || !item.id) found.push(`A ${name} entry has no id`)
      else if (ids.has(item.id)) found.push(`Duplicate ${name} entry ${item.id}`)
      ids.add(item.id)
    }
  }
  for (const item of native) {
    if (item.id !== `com.tezbar.native.${item.slug}`) found.push(`${item.id}: id and slug disagree`)
    if (!/^\d+\.\d+\.\d+/.test(item.version ?? '')) found.push(`${item.id}: invalid version`)
    for (const [target, pin] of Object.entries(item.artifacts ?? {})) {
      const digests = [pin.sha256, pin.executableSha256].every((v) => /^[0-9a-f]{64}$/.test(v ?? ''))
      // A missing URL is a local-import-only package; a present one must be downloadable.
      if (!digests || (pin.url !== undefined && !/^https:\/\/[^@/]+\//.test(pin.url)))
        found.push(`${item.id}: invalid ${target} artifact`)
    }
  }
  return found
}

/** What people would see change, compared with the list published now. */
export function changes(previous, next) {
  const added = []
  const updated = []
  const lost = []
  for (const name of ['loved', 'native']) {
    const before = new Map((previous?.[name] ?? []).map((item) => [item.id, item]))
    const after = new Map(next[name].map((item) => [item.id, item]))
    for (const [id, item] of after) {
      const old = before.get(id)
      if (!old) added.push(id)
      else if (JSON.stringify(old) !== JSON.stringify(item))
        updated.push(old.version === item.version ? id : `${id} ${old.version} -> ${item.version}`)
      // compareVersions knows only the app's own version forms, not every valid one such as 2.0.0-dev.1.
      if (old && name === 'native' && item.version !== old.version && compareVersions(item.version, old.version) < 0)
        lost.push(`${id} would go back from ${old.version} to ${item.version}`)
    }
    for (const id of before.keys()) if (!after.has(id)) lost.push(`${id} would disappear`)
  }
  return { added, updated, lost }
}

function gh(args, options = {}) {
  return execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024, ...options })
}

function published() {
  const directory = JSON.parse(gh(['api', `repos/${REPOSITORY}/git/trees/${BRANCH}?recursive=1`]))
  const entry = directory.tree.find((item) => item.path === PUBLISHED_PATH)
  if (!entry) {
    if (directory.truncated) throw new Error(`Cannot tell whether ${PUBLISHED_PATH} exists`)
    return { sha: undefined, value: undefined }
  }
  const blob = JSON.parse(gh(['api', `repos/${REPOSITORY}/git/blobs/${entry.sha}`]))
  const envelope = JSON.parse(Buffer.from(blob.content, 'base64').toString('utf8'))
  return { sha: entry.sha, value: JSON.parse(envelope.document) }
}

/** Sign with the updater key and check the result against the key inside the app. */
function sign(document, directory) {
  const file = join(directory, 'extensions.json')
  writeFileSync(file, document)
  const env = { ...process.env }
  if (!env.TAURI_SIGNING_PRIVATE_KEY) {
    const key = join(homedir(), '.tauri', 'tezbar.key')
    if (!existsSync(key)) throw new Error(`Publishing needs the updater signing key at ${key}`)
    env.TAURI_SIGNING_PRIVATE_KEY = readFileSync(key, 'utf8')
  }
  env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD ??= ''
  const signer = join(root, 'node_modules/@tauri-apps/cli/tauri.js')
  execFileSync(process.execPath, [signer, 'signer', 'sign', file], {
    env,
    stdio: ['ignore', 'ignore', 'inherit'],
  })
  const signature = readFileSync(`${file}.sig`, 'utf8').trim()
  const { pubkey } = readJson(join(root, 'packaging/legacy-app-policy.json')).plugins.updater
  verifyUpdaterSignature(Buffer.from(document), signature, pubkey)
  return signature
}

function main(argv) {
  const known = ['--publish', '--allow-removals']
  const unknown = argv.find((arg) => !known.includes(arg))
  if (unknown) throw new Error(`Unknown argument ${unknown}. Use ${known.join(', ')}`)

  const next = {
    loved: readJson(join(lists, 'loved_extensions.json')),
    native: readJson(join(lists, 'v2_catalog.json')),
  }
  const invalid = problems(next)
  if (invalid.length) throw new Error(`The lists cannot be published:\n${invalid.join('\n')}`)

  const current = published()
  const { added, updated, lost } = changes(current.value, next)
  console.log(
    current.value
      ? `Published now: ${new Date(current.value.issuedAt).toISOString()}`
      : 'Nothing is published yet.'
  )
  for (const [label, ids] of [['Added', added], ['Updated', updated], ['LOST', lost]]) {
    console.log(`${label}: ${ids.length}`)
    if (current.value) for (const id of ids) console.log(`  ${id}`)
  }
  if (current.value && !added.length && !updated.length && !lost.length) {
    console.log('No changes to publish.')
    return
  }
  // The usual cause is an old checkout, whose lists lack what was published since.
  if (lost.length && !argv.includes('--allow-removals'))
    throw new Error('Refusing to publish a list that loses entries. Update this checkout, or pass --allow-removals.')
  if (!argv.includes('--publish')) {
    console.log('Check only. Add --publish to sign and publish.')
    return
  }

  const directory = mkdtempSync(join(tmpdir(), 'tezbar-lists-'))
  try {
    const document = JSON.stringify({ schema: 1, issuedAt: Date.now(), ...next })
    const signature = sign(document, directory)
    const body = join(directory, 'request.json')
    writeFileSync(
      body,
      JSON.stringify({
        message: 'chore(catalog): publish extension lists [skip ci]',
        branch: BRANCH,
        sha: current.sha,
        content: Buffer.from(JSON.stringify({ document, signature })).toString('base64'),
      })
    )
    const result = JSON.parse(
      gh(['api', '-X', 'PUT', `repos/${REPOSITORY}/contents/${PUBLISHED_PATH}`, '--input', body])
    )
    console.log(`Published in ${result.commit.html_url}`)
    console.log('Apps see it within about 5 minutes of opening the Store, or within the hour.')
  } finally {
    rmSync(directory, { recursive: true, force: true })
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2))
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}
