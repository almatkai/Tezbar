// The one definition of the extension worker bundle, shared by the backend build and the release gate.
import { build } from 'esbuild'
import { readFile } from 'node:fs/promises'
import path from 'node:path'

const WORKER = 'dist-backend/extension-worker.js'

/**
 * @param {string} root
 * @returns {import('esbuild').BuildOptions}
 */
export function extensionWorkerBuild(root) {
  return {
    absWorkingDir: root,
    entryPoints: { 'extension-worker': path.join(root, 'src/main/extensionWorker/main.ts') },
    bundle: true,
    platform: 'node',
    target: 'node22',
    outdir: path.join(root, 'dist-backend'),
    entryNames: '[name]',
    alias: {
      '@tezbar/desktop-runtime': path.join(root, 'src/main/extensionWorker/desktop.ts'),
      'better-sqlite3': path.join(root, 'src/main/better-sqlite3-shim.ts'),
    },
    external: ['esbuild', 'fsevents', 'bun:sqlite'],
    sourcemap: true,
    minify: false,
    format: 'cjs',
  }
}

const unix = (/** @type {string} */ text) => text.replaceAll('\r\n', '\n')

/**
 * A stage or checkout can keep a worker built from older sources: refuse it. Writes nothing.
 * @param {string} root the source tree
 * @param {string} stage the directory whose dist-backend is about to ship
 */
export async function assertCurrentExtensionWorker(root, stage) {
  const result = await build({
    ...extensionWorkerBuild(root),
    write: false,
    logLevel: 'silent',
  })
  const current = result.outputFiles?.find((file) => file.path.endsWith('.js'))
  if (!current) throw new Error('The extension worker did not build')
  const staged = await readFile(path.join(stage, WORKER), 'utf8')
  if (unix(staged) !== unix(current.text))
    throw new Error(
      `${path.join(stage, WORKER)} was not built from these sources. Run pnpm build:backend, commit it and copy it into the stage`
    )
}
