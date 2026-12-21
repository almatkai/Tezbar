// Adds a native extension's public GitHub release to Tezbar's list, or updates its pin.
//
//   node scripts/add-extension.mjs owner/repository [tag]
//
// The release must hold, for each platform, the package ZIP and the trusted manifest that
// pins it (a schema-3 *.json, as `--extensions-v3-import` takes). Afterwards publish the
// list with scripts/publish-extension-lists.mjs.
import { execFileSync } from 'node:child_process'
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { isDeepStrictEqual } from 'node:util'
import { compareVersions } from './lib/release-policy.mjs'

const root = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const catalogPath = join(root, 'crates/tezbar-core/src/extensions/v2_catalog.json')
const TARGETS = ['aarch64-apple-darwin', 'x86_64-pc-windows-msvc']

const policy = ({ artifacts: _artifacts, files: _files, ...rest }) => rest

/** One list entry from the release's per-platform trusted manifests. */
export function combine(manifests, assets) {
  if (!manifests.length) throw new Error('The release has no schema-3 trusted manifest')
  const artifacts = {}
  for (const manifest of manifests) {
    if (!isDeepStrictEqual(policy(manifest), policy(manifests[0])))
      throw new Error('The release manifests for different platforms disagree')
    for (const [target, pin] of Object.entries(manifest.artifacts ?? {})) {
      const asset = assets.find((item) => item.digest === `sha256:${pin.sha256}`)
      if (!asset) throw new Error(`No release file matches the ${target} checksum`)
      artifacts[target] = { ...pin, url: asset.url }
    }
  }
  const entry = { ...policy(manifests[0]), artifacts, files: {} }
  if (entry.id !== `com.tezbar.native.${entry.slug}`) throw new Error('Extension id and slug disagree')
  return entry
}

/** Start and end of every top-level object, so the other entries keep their exact text. */
function entries(raw) {
  const spans = []
  let depth = 0
  let start = 0
  let quoted = false
  for (let i = 0; i < raw.length; i++) {
    const c = raw[i]
    if (quoted) {
      if (c === '\\') i++
      else if (c === '"') quoted = false
    } else if (c === '"') quoted = true
    else if (c === '{' && depth++ === 0) start = i
    else if (c === '}' && --depth === 0) spans.push([start, i + 1])
  }
  return spans
}

/** `raw` with `entry` added or replaced. */
export function upsert(raw, entry) {
  const newline = raw.includes('\r\n') ? '\r\n' : '\n'
  const text = JSON.stringify(entry, null, 2).replace(/\n/g, `${newline}  `)
  const spans = entries(raw)
  const found = spans.find(([start, end]) => JSON.parse(raw.slice(start, end)).id === entry.id)
  let result
  if (found) {
    const old = JSON.parse(raw.slice(...found))
    if (compareVersions(entry.version, old.version) < 0)
      throw new Error(`The list already has the newer ${old.version}`)
    result = raw.slice(0, found[0]) + text + raw.slice(found[1])
  } else {
    const end = spans.at(-1)[1]
    result = `${raw.slice(0, end)},${newline}  ${text}${raw.slice(end)}`
  }
  JSON.parse(result)
  return result
}

function main([repository, tag]) {
  if (!/^[\w.-]+\/[\w.-]+$/.test(repository ?? ''))
    throw new Error('Usage: node scripts/add-extension.mjs owner/repository [tag]')
  const gh = (args) => execFileSync('gh', args, { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  if (JSON.parse(gh(['api', `repos/${repository}`])).private)
    throw new Error(`${repository} is private, so people could not install from it`)
  const release = JSON.parse(
    gh(['release', 'view', ...(tag ? [tag] : []), '-R', repository, '--json', 'tagName,assets'])
  )
  const manifests = release.assets
    .filter((asset) => asset.name.endsWith('.json'))
    .map((asset) =>
      JSON.parse(gh(['release', 'download', release.tagName, '-R', repository, '-p', asset.name, '-O', '-']))
    )
    .filter((value) => value.schemaVersion === 3 && value.artifacts)
  const entry = combine(manifests, release.assets)
  writeFileSync(catalogPath, upsert(readFileSync(catalogPath, 'utf8'), entry))
  console.log(`${entry.name} ${entry.version} (${entry.id}) is in the list.`)
  for (const target of TARGETS)
    if (!entry.artifacts[target]) console.log(`Not installable on ${target}: the release has no package for it.`)
  console.log('Next: node scripts/publish-extension-lists.mjs')
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  try {
    main(process.argv.slice(2))
  } catch (error) {
    console.error(error.message)
    process.exitCode = 1
  }
}
