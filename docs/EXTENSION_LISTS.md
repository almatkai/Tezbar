# Adding extensions to Tezbar's list

The Tezbar tab of the Store shows `loved_extensions.json` (curated extensions) and
`v2_catalog.json` (native Rust packages with pinned checksums). Both ship inside the app
and are extended by a signed copy at `catalog/extensions.json` on `main`, so a new
extension reaches everyone without an app release.

## Add or update a native extension

1. Publish a public GitHub release with each platform's package ZIP and its trusted
   manifest (`*.json`).
2. Pin it: `node scripts/add-extension.mjs owner/repository [tag]`
3. See what would change: `node scripts/publish-extension-lists.mjs`
4. Commit the changed list, then `node scripts/publish-extension-lists.mjs --publish`

For a JavaScript extension, edit `loved_extensions.json` instead of step 2.

Publishing needs `gh` with write access, installed `node_modules`, and the updater key at
`~/.tauri/tezbar.key` (or `TAURI_SIGNING_PRIVATE_KEY`). It writes one commit to `main` and
runs no build. It refuses a list that would lose published entries or lower a version,
which normally means the checkout is old.

## What apps do with it

- They look for a new list when the Store opens (at most every 5 minutes) and hourly in
  the background. An open Store reloads by itself.
- **A newer pinned version is installed automatically** for people who have the extension,
  the same way as pins that arrive with an app update.
- Only a list signed with the updater key, and newer than the current one, is accepted.
  The last good list is cached and works offline.
- Entries needing a newer Tezbar (`minHostVersion`) are ignored until the app is updated.
- Entries built into an app version stay visible in it. Publishing can add and update them,
  but removing one takes an app release.
- Apps older than this feature keep showing their built-in list.

To test a list from another location, set `TEZBAR_EXTENSION_LISTS_URL`; the signature is
still required.
